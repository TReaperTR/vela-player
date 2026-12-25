//! Altyazı sistemi: SRT / WebVTT / ASS ayrıştırma, gömülü ve dış altyazılar,
//! OpenSubtitles (Stremio aynası + resmi API) araması ve indirme.

use crate::core::filename::parse_media_file_name;
use crate::core::languages::{detect_language_tokens, language_label, normalize_language_code};
use crate::core::models::*;
use crate::core::store::Store;
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use uuid::Uuid;

pub const MAX_SUBTITLE_BYTES: usize = 12 * 1024 * 1024;
const STREMIO_BASE: &str = "https://opensubtitles-v3.strem.io";
const OPENSUBTITLES_BASE: &str = "https://api.opensubtitles.com/api/v1";

#[derive(Clone, Debug, PartialEq, Default)]
pub struct SubtitleCue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct LoadedSubtitle {
    pub track_key: String,
    pub label: String,
    pub language: String,
    pub format: String,
    pub source: String,
    pub cues: Vec<SubtitleCue>,
}

// ---------- Kodlama ve biçim algılama ----------

pub fn decode_subtitle_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).trim_start_matches('\u{feff}').to_string();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return decode_utf16(&bytes[2..], true);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return decode_utf16(&bytes[2..], false);
    }
    // BOM'suz UTF-16 sezgisi
    let sample = &bytes[..bytes.len().min(400)];
    let zero_even = sample.iter().step_by(2).filter(|b| **b == 0).count();
    let zero_odd = sample.iter().skip(1).step_by(2).filter(|b| **b == 0).count();
    if sample.len() >= 20 && zero_odd > sample.len() / 8 {
        return decode_utf16(bytes, true);
    }
    if sample.len() >= 20 && zero_even > sample.len() / 8 {
        return decode_utf16(bytes, false);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.trim_start_matches('\u{feff}').replace('\0', "");
    }
    let (decoded, _, _) = encoding_rs::WINDOWS_1254.decode(bytes);
    decoded.replace('\0', "")
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        units.push(if little_endian { u16::from_le_bytes([pair[0], pair[1]]) } else { u16::from_be_bytes([pair[0], pair[1]]) });
    }
    String::from_utf16_lossy(&units).trim_start_matches('\u{feff}').replace('\0', "")
}

pub fn detect_format(content: &str, file_name: &str) -> String {
    let lower = file_name.to_lowercase();
    if lower.ends_with(".vtt") {
        return "vtt".into();
    }
    if lower.ends_with(".ass") || lower.ends_with(".ssa") {
        return "ass".into();
    }
    let head: String = content.chars().take(4000).collect();
    if head.trim_start().starts_with("WEBVTT") {
        return "vtt".into();
    }
    if head.contains("[Script Info]") || head.contains("[Events]") || content.lines().any(|l| l.trim_start().starts_with("Dialogue:")) {
        return "ass".into();
    }
    "srt".into()
}

pub fn looks_like_subtitle(content: &str) -> bool {
    let sample: String = content.chars().take(20000).collect();
    let trimmed = sample.trim_start().to_lowercase();
    if trimmed.starts_with("<!doctype") || trimmed.starts_with("<html") {
        return false;
    }
    content.contains("-->") || content.contains("[Events]") || content.lines().any(|l| l.trim_start().starts_with("Dialogue:"))
}

// ---------- Ayrıştırıcılar ----------

fn parse_timestamp(raw: &str) -> Option<i64> {
    let cleaned = raw.trim().replace(',', ".");
    let parts: Vec<&str> = cleaned.split(':').collect();
    let (h, m, s_part) = match parts.as_slice() {
        [h, m, s] => (*h, *m, *s),
        [m, s] => ("0", *m, *s),
        _ => return None,
    };
    let hours: i64 = h.trim().parse().ok()?;
    let minutes: i64 = m.trim().parse().ok()?;
    let (sec_str, ms_str) = match s_part.split_once('.') {
        Some((a, b)) => (a, b),
        None => (s_part, "0"),
    };
    let seconds: i64 = sec_str.trim().parse().ok()?;
    let millis = match ms_str.chars().take(3).collect::<String>().as_str() {
        "" => 0,
        one if one.len() == 1 => one.parse::<i64>().ok()? * 100,
        two if two.len() == 2 => two.parse::<i64>().ok()? * 10,
        three => three.parse::<i64>().ok()?,
    };
    Some(((hours * 60 + minutes) * 60 + seconds) * 1000 + millis)
}

fn parse_timing_line(line: &str) -> Option<(i64, i64)> {
    let (left, right) = line.split_once("-->")?;
    let start = parse_timestamp(left)?;
    let end_raw = right.trim().split_whitespace().next()?;
    let end = parse_timestamp(end_raw)?;
    Some((start, end))
}

fn decode_entities(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
}

/// Biçimlendirme etiketlerini temizler; satır sonlarını korur.
pub fn clean_cue_text(raw: &str) -> String {
    let mut text = raw.replace("\r\n", "\n").replace('\r', "\n");
    // ASS override blokları
    while let (Some(a), Some(b)) = (text.find('{'), text.find('}')) {
        if b > a {
            text.replace_range(a..=b, "");
        } else {
            break;
        }
    }
    let lower = text.to_lowercase();
    if lower.contains("<br") || lower.contains("</p") || lower.contains("<p") {
        let re = regex::Regex::new(r"(?i)<br\s*/?>|</p>|<p[^>]*>").unwrap();
        text = re.replace_all(&text, "\n").to_string();
    }
    let tag_re = regex::Regex::new(r"<[^>]+>").unwrap();
    text = tag_re.replace_all(&text, "").to_string();
    text = decode_entities(&text);
    let lines: Vec<String> = text
        .split('\n')
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    lines.join("\n").trim().to_string()
}

fn parse_timed_blocks(content: &str, is_vtt: bool) -> Vec<SubtitleCue> {
    let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
    if is_vtt {
        // WEBVTT başlığı ve NOTE/STYLE bloklarını ayıkla.
        let mut filtered = String::new();
        let mut in_block_comment = false;
        for line in normalized.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("NOTE") && (trimmed.len() == 4 || trimmed.as_bytes().get(4).map(|b| b.is_ascii_whitespace()).unwrap_or(false)) {
                in_block_comment = true;
                continue;
            }
            if in_block_comment {
                if line.trim().is_empty() {
                    in_block_comment = false;
                }
                continue;
            }
            if trimmed.starts_with("STYLE") || trimmed.starts_with("REGION") {
                in_block_comment = true;
                continue;
            }
            filtered.push_str(line);
            filtered.push('\n');
        }
        return parse_block_list(&filtered);
    }
    parse_block_list(&normalized)
}

fn parse_block_list(content: &str) -> Vec<SubtitleCue> {
    let mut cues: Vec<SubtitleCue> = Vec::new();
    let mut block: Vec<&str> = Vec::new();
    let flush = |block: &mut Vec<&str>, cues: &mut Vec<SubtitleCue>| {
        if block.is_empty() {
            return;
        }
        if let Some(timing_index) = block.iter().position(|line| line.contains("-->")) {
            if let Some((start, end)) = parse_timing_line(block[timing_index]) {
                let text = clean_cue_text(&block[timing_index + 1..].join("\n"));
                if !text.is_empty() && end > start {
                    cues.push(SubtitleCue { start_ms: start, end_ms: end, text });
                }
            }
        }
        block.clear();
    };
    for line in content.lines() {
        if line.trim().is_empty() {
            flush(&mut block, &mut cues);
        } else {
            block.push(line);
        }
    }
    flush(&mut block, &mut cues);
    cues.sort_by_key(|c| c.start_ms);
    cues
}

fn parse_ass(content: &str) -> Vec<SubtitleCue> {
    let mut cues: Vec<SubtitleCue> = Vec::new();
    let mut in_events = false;
    let mut columns: Vec<String> = Vec::new();
    for raw_line in content.replace("\r\n", "\n").replace('\r', "\n").lines() {
        let line = raw_line.trim_start_matches('\u{feff}').trim();
        if line.starts_with('[') {
            in_events = line.eq_ignore_ascii_case("[Events]");
            continue;
        }
        if !in_events {
            continue;
        }
        if let Some(rest) = line.strip_prefix("Format:") {
            columns = rest.split(',').map(|c| c.trim().to_lowercase()).collect();
            continue;
        }
        if let Some(rest) = line.strip_prefix("Dialogue:") {
            let parts: Vec<&str> = rest.splitn(columns.len().max(10), ',').collect();
            let find = |name: &str| columns.iter().position(|c| c == name).unwrap_or(0);
            let start_idx = if columns.is_empty() { 1 } else { find("start") };
            let end_idx = if columns.is_empty() { 2 } else { find("end") };
            let text_idx = if columns.is_empty() { 9 } else { find("text") };
            let (Some(start_raw), Some(end_raw), Some(text_raw)) = (parts.get(start_idx), parts.get(end_idx), parts.get(text_idx)) else { continue };
            let Some(start) = parse_ass_time(start_raw) else { continue };
            let Some(end) = parse_ass_time(end_raw) else { continue };
            let text = clean_cue_text(&text_raw.replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " "));
            if !text.is_empty() && end > start {
                cues.push(SubtitleCue { start_ms: start, end_ms: end, text });
            }
        }
    }
    cues.sort_by_key(|c| c.start_ms);
    cues
}

fn parse_ass_time(raw: &str) -> Option<i64> {
    let parts: Vec<&str> = raw.trim().split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: i64 = parts[0].trim().parse().ok()?;
    let m: i64 = parts[1].trim().parse().ok()?;
    let sec_part = parts[2].trim();
    let (sec, frac) = sec_part.split_once('.').unwrap_or((sec_part, "0"));
    let seconds: i64 = sec.parse().ok()?;
    let centis = match frac.chars().take(2).collect::<String>().as_str() {
        "" => 0,
        one if one.len() == 1 => one.parse::<i64>().ok()? * 100,
        two => two.parse::<i64>().ok()?,
    };
    Some(((h * 60 + m) * 60 + seconds) * 1000 + centis * 10)
}

/// İçeriği algılayıp uygun ayrıştırıcıyla cue listesine çevirir.
pub fn parse_subtitles(content: &str, file_name: &str) -> (String, Vec<SubtitleCue>) {
    let format = detect_format(content, file_name);
    let cues = match format.as_str() {
        "ass" => parse_ass(content),
        "vtt" => parse_timed_blocks(content, true),
        _ => parse_timed_blocks(content, false),
    };
    (format, cues)
}

/// Gecikme uygulanmış (delay_ms: + geç, − erken) aktif altyazıyı bulur.
pub fn active_cue_at(cues: &[SubtitleCue], media_time_ms: i64, delay_ms: i64) -> Option<&SubtitleCue> {
    let t = media_time_ms - delay_ms;
    if cues.is_empty() {
        return None;
    }
    let end = cues.partition_point(|c| c.start_ms <= t);
    // Başlamış tüm adaylara bak: 12'den fazla kısa cue'nun altında kalan uzun
    // bir cue (şarkı, tabela, ekran yazısı) da doğru bulunur.
    let mut index = end;
    while index > 0 {
        index -= 1;
        if cues[index].end_ms > t {
            return Some(&cues[index]);
        }
    }
    None
}

// ---------- Dış (sidecar) altyazılar ----------

fn hex_encode(text: &str) -> String {
    text.as_bytes().iter().map(|b| format!("{b:02x}")).collect()
}
fn hex_decode(hex: &str) -> Option<String> {
    if hex.len() % 2 != 0 {
        return None;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    let chars: Vec<char> = hex.chars().collect();
    for pair in chars.chunks(2) {
        let hi = pair[0].to_digit(16)?;
        let lo = pair[1].to_digit(16)?;
        bytes.push((hi * 16 + lo) as u8);
    }
    String::from_utf8(bytes).ok()
}

fn stem_of(file_name: &str) -> &str {
    match file_name.rfind('.') {
        Some(i) if i > 0 => &file_name[..i],
        _ => file_name,
    }
}

pub fn discover_sidecars(media_file: &MediaFile) -> Vec<SidecarSubtitleInfo> {
    let mut results = Vec::new();
    let Ok(entries) = fs::read_dir(&media_file.folder_path) else { return results };
    let base_lower = stem_of(&media_file.file_name).to_lowercase();
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .collect();
    names.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
    for file_name in names {
        let lower = file_name.to_lowercase();
        let ext = match lower.rsplit('.').next().unwrap_or("") {
            "srt" => "srt",
            "vtt" => "vtt",
            "ass" => "ass",
            "ssa" => "ass",
            _ => continue,
        };
        if file_name == media_file.file_name {
            continue;
        }
        let stem_lower = stem_of(&file_name).to_lowercase();
        let suffix = if stem_lower == base_lower {
            String::new()
        } else if let Some(rest) = stem_lower.strip_prefix(&format!("{base_lower}.")) {
            rest.to_string()
        } else if let Some(rest) = stem_lower.strip_prefix(&format!("{base_lower} - ")) {
            rest.to_string()
        } else if let Some(rest) = stem_lower.strip_prefix(&format!("{base_lower}_")) {
            rest.to_string()
        } else if let Some(rest) = stem_lower.strip_prefix(&format!("{base_lower} ")) {
            rest.to_string()
        } else {
            continue;
        };
        let tokens: Vec<&str> = suffix.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).collect();
        let (language, forced, sdh) = detect_language_tokens(&tokens);
        results.push(SidecarSubtitleInfo {
            id: hex_encode(&file_name),
            file_name,
            language,
            format: ext.to_string(),
            forced,
            sdh,
        });
    }
    results
}

fn sidecar_path(media_file: &MediaFile, sidecar_id: &str) -> Result<(PathBuf, String), String> {
    let file_name = hex_decode(sidecar_id).ok_or_else(|| "Altyazı bağlantısı geçersiz.".to_string())?;
    if file_name.is_empty() || Path::new(&file_name).file_name().and_then(|n| n.to_str()) != Some(file_name.as_str()) {
        return Err("Altyazı bağlantısı geçersiz.".into());
    }
    let ext = file_name.to_lowercase().rsplit('.').next().unwrap_or("").to_string();
    if !matches!(ext.as_str(), "srt" | "vtt" | "ass" | "ssa") {
        return Err("Bu altyazı biçimi desteklenmiyor.".into());
    }
    let base = stem_of(&media_file.file_name).to_lowercase();
    let stem = stem_of(&file_name).to_lowercase();
    let matches_base = stem == base
        || stem.starts_with(&format!("{base}."))
        || stem.starts_with(&format!("{base} - "))
        || stem.starts_with(&format!("{base}_"))
        || stem.starts_with(&format!("{base} "));
    if !matches_base {
        return Err("Bu dosya seçili yapıma ait değil.".into());
    }
    Ok((Path::new(&media_file.folder_path).join(&file_name), file_name))
}

pub fn load_sidecar(media_file: &MediaFile, sidecar_id: &str) -> Result<LoadedSubtitle, String> {
    let (path, file_name) = sidecar_path(media_file, sidecar_id)?;
    let bytes = fs::read(&path).map_err(|_| "Altyazı dosyası okunamadı.".to_string())?;
    if bytes.len() > MAX_SUBTITLE_BYTES {
        return Err("Altyazı dosyası çok büyük.".into());
    }
    let content = decode_subtitle_bytes(&bytes);
    let base = stem_of(&media_file.file_name).to_lowercase();
    let stem = stem_of(&file_name).to_lowercase();
    let suffix = stem.strip_prefix(&base).unwrap_or("");
    let tokens: Vec<&str> = suffix.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).collect();
    let (lang, forced, sdh) = detect_language_tokens(&tokens);
    let (format, cues) = parse_subtitles(&content, &file_name);
    Ok(LoadedSubtitle {
        track_key: format!("sidecar:{sidecar_id}"),
        label: format!(
            "{}{}{} · {}",
            language_label(&lang),
            if forced { " (zorunlu)" } else { "" },
            if sdh { " · SDH" } else { "" },
            file_name
        ),
        language: lang,
        format,
        source: "sidecar".into(),
        cues,
    })
}

// ---------- Gömülü ve kurulu altyazılar ----------

pub fn embedded_infos(media_file: &MediaFile) -> Vec<EmbeddedSubtitleInfo> {
    media_file
        .probe
        .as_ref()
        .map(|p| {
            p.subtitles
                .iter()
                .map(|track| EmbeddedSubtitleInfo {
                    id: format!("embedded:{}", track.stream_index),
                    stream_index: track.stream_index,
                    language: track.language.clone(),
                    language_label: language_label(&track.language),
                    title: track.title.clone(),
                    codec: track.codec.clone(),
                    supported: track.supported,
                    reason: track.reason.clone(),
                    default: track.default,
                    forced: track.forced,
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn list_subtitles(store: &Store, media_file: &MediaFile) -> SubtitleListing {
    SubtitleListing {
        embedded: embedded_infos(media_file),
        sidecars: discover_sidecars(media_file),
        installed: store.data.installed_subtitles.get(&media_file.id).cloned().unwrap_or_default(),
    }
}

pub fn load_embedded_subtitle(store: &Store, data_dir: &Path, ffmpeg_path: &str, media_file: &MediaFile, stream_index: u32) -> Result<LoadedSubtitle, String> {
    let probe = media_file.probe.as_ref().ok_or_else(|| "Medya bilgisi bulunamadı.".to_string())?;
    let track = probe.subtitles.iter().find(|t| t.stream_index == stream_index).ok_or_else(|| "Altyazı izi bulunamadı.".to_string())?;
    if !track.supported {
        return Err(track.reason.clone().unwrap_or_else(|| "Bu gömülü altyazı kullanılamıyor.".into()));
    }
    let cache_dir = data_dir.join("cache").join("subtitles");
    // Önbellek adı kaynak dosyanın boyutu ve değişim zamanıyla damgalanır; aynı
    // yoldaki video değişirse eski altyazı gösterilmez.
    let stamp = fs::metadata(&media_file.file_path)
        .ok()
        .map(|meta| {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs().saturating_mul(1_000_000_000).saturating_add(duration.subsec_nanos() as u64))
                .unwrap_or(0);
            format!("{}-{}", meta.len(), mtime)
        })
        .unwrap_or_else(|| format!("{}-0", media_file.size_bytes));
    let cache_path = cache_dir.join(format!("{}-s{}-{}.srt", media_file.id, stream_index, stamp));
    let content = match fs::read(&cache_path).ok().map(|b| decode_subtitle_bytes(&b)).filter(|c| !c.trim().is_empty()) {
        Some(cached) => cached,
        None => {
            let output = Command::new(ffmpeg_path)
                .args(["-v", "error", "-i", &media_file.file_path, "-map", &format!("0:{stream_index}"), "-c:s", "srt", "-f", "srt", "pipe:1"])
                .output()
                .map_err(|e| format!("Altyazı aracı başlatılamadı: {e}"))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(stderr.trim().lines().last().unwrap_or("Gömülü altyazı çıkarılamadı.").to_string());
            }
            let content = decode_subtitle_bytes(&output.stdout);
            if content.trim().is_empty() {
                return Err("Bu altyazı izi boş görünüyor.".into());
            }
            let _ = fs::create_dir_all(&cache_dir);
            let _ = fs::write(&cache_path, &content);
            // Aynı izin eski damgalı önbellekleri temizle; disk zamanla şişmesin.
            let prefix = format!("{}-s{}-", media_file.id, stream_index);
            let keep = cache_path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            if let Ok(entries) = fs::read_dir(&cache_dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with(&prefix) && name != keep {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
            content
        }
    };
    let (format, cues) = parse_subtitles(&content, "embedded.srt");
    let base = language_label(&track.language);
    let extra_title = track
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case(&base) && normalize_language_code(t) != track.language);
    let label = format!(
        "{}{} · Gömülü",
        base,
        extra_title.map(|t| format!(" · {t}")).unwrap_or_default()
    );
    let _ = store;
    Ok(LoadedSubtitle {
        track_key: format!("embedded:{stream_index}"),
        label,
        language: track.language.clone(),
        format,
        source: "embedded".into(),
        cues,
    })
}

fn installed_dir(data_dir: &Path, media_id: &str) -> PathBuf {
    let safe: String = media_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
    data_dir.join("subtitles").join(safe)
}

pub fn load_installed_subtitle(store: &Store, data_dir: &Path, installed_id: &str) -> Result<LoadedSubtitle, String> {
    let entry = store
        .data
        .installed_subtitles
        .values()
        .flatten()
        .find(|s| s.id == installed_id)
        .ok_or_else(|| "Altyazı bulunamadı.".to_string())?;
    let path = installed_dir(data_dir, &entry.media_id).join(format!("{}.{}", entry.id, entry.format));
    let bytes = fs::read(&path).map_err(|_| "Altyazı dosyası diskte bulunamadı.".to_string())?;
    let content = decode_subtitle_bytes(&bytes);
    let (format, cues) = parse_subtitles(&content, &path.to_string_lossy());
    Ok(LoadedSubtitle {
        track_key: format!("installed:{}", entry.id),
        label: entry.label.clone(),
        language: entry.language.clone(),
        format,
        source: "installed".into(),
        cues,
    })
}

pub fn persist_installed_subtitle(
    store: &mut Store,
    data_dir: &Path,
    media_file: &MediaFile,
    label: &str,
    language: &str,
    content: &str,
    source: &str,
    provider: Option<&str>,
    release_name: Option<&str>,
) -> Result<LoadedSubtitle, String> {
    let format = detect_format(content, "").to_string();
    let id = format!("sub_{}", Uuid::new_v4().simple());
    let entry = InstalledSubtitle {
        id: id.clone(),
        media_id: media_file.id.clone(),
        label: label.to_string(),
        language: normalize_language_code(language),
        format: format.clone(),
        source: source.to_string(),
        provider: provider.map(str::to_string),
        release_name: release_name.map(str::to_string),
        added_at: unix_now(),
    };
    let dir = installed_dir(data_dir, &media_file.id);
    fs::create_dir_all(&dir).map_err(|e| format!("Altyazı klasörü oluşturulamadı: {e}"))?;
    fs::write(dir.join(format!("{id}.{format}")), content).map_err(|e| format!("Altyazı kaydedilemedi: {e}"))?;
    store.data.installed_subtitles.entry(media_file.id.clone()).or_default().push(entry.clone());
    store.save();
    let (format, cues) = parse_subtitles(content, &format!("x.{format}"));
    Ok(LoadedSubtitle {
        track_key: format!("installed:{id}"),
        label: entry.label,
        language: entry.language,
        format,
        source: "installed".into(),
        cues,
    })
}

pub struct ImportedSubtitleFile {
    pub content: String,
    pub language: String,
    pub label: String,
    pub file_name: String,
}

/// Seçilen altyazı dosyasını okur, kodunu çözer ve dilini kestirir; diske yazmaz.
/// Böylece ağır dosya işi arayüz iş parçacığını meşgul etmeden yapılabilir.
pub fn read_imported_subtitle_file(source_path: &Path) -> Result<ImportedSubtitleFile, String> {
    let bytes = fs::read(source_path).map_err(|e| format!("Altyazı dosyası okunamadı: {e}"))?;
    if bytes.len() > MAX_SUBTITLE_BYTES {
        return Err("Altyazı dosyası çok büyük.".into());
    }
    let content = decode_subtitle_bytes(&bytes);
    if content.trim().is_empty() {
        return Err("Seçilen altyazı dosyası boş.".into());
    }
    let file_name = source_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("altyazi.srt")
        .to_string();
    let tokens: Vec<&str> = stem_of(&file_name)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    let (language, _, _) = detect_language_tokens(&tokens);
    let label = format!("{} · {}", language_label(&language), file_name);
    Ok(ImportedSubtitleFile { content, language, label, file_name })
}

pub fn import_subtitle_file(
    store: &mut Store,
    data_dir: &Path,
    media_file: &MediaFile,
    source_path: &Path,
) -> Result<LoadedSubtitle, String> {
    let file = read_imported_subtitle_file(source_path)?;
    persist_installed_subtitle(
        store,
        data_dir,
        media_file,
        &file.label,
        &file.language,
        &file.content,
        "file",
        Some("local"),
        Some(&file.file_name),
    )
}

pub fn delete_installed_subtitle(store: &mut Store, data_dir: &Path, installed_id: &str) -> bool {
    for (media_id, list) in store.data.installed_subtitles.iter_mut() {
        if let Some(pos) = list.iter().position(|s| s.id == installed_id) {
            let entry = list.remove(pos);
            let media = media_id.clone();
            store.save();
            let path = installed_dir(data_dir, &media).join(format!("{}.{}", entry.id, entry.format));
            let _ = fs::remove_file(path);
            return true;
        }
    }
    false
}

// ---------- İnternet kaynakları ----------

fn agent() -> ureq::Agent {
    crate::core::http::agent(18)
}

fn url_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

enum HttpOutcome {
    Ok(Value),
    Status(u16),
    Transport(String),
}

fn http_json_once(method: &str, url: &str, headers: &[(&str, &str)], body: Option<&Value>) -> HttpOutcome {
    let ag = agent();
    let mut request = ag.request(method, url);
    for (key, value) in headers {
        request = request.set(key, value);
    }
    let result = match body {
        Some(json_body) => request.send_json(json_body.clone()),
        None => request.call(),
    };
    match result {
        Ok(response) => match response.into_json::<Value>() {
            Ok(value) => HttpOutcome::Ok(value),
            Err(error) => HttpOutcome::Transport(format!("Yanıt okunamadı: {error}")),
        },
        Err(ureq::Error::Status(code, _)) => HttpOutcome::Status(code),
        Err(ureq::Error::Transport(error)) => HttpOutcome::Transport(error.to_string()),
    }
}

/// Geçici ağ kopmalarına karşı aynı isteği birkaç kez dener.
fn http_json(method: &str, url: &str, headers: &[(&str, &str)], body: Option<&Value>) -> HttpOutcome {
    let mut last = HttpOutcome::Transport("istek yapılamadı".into());
    for attempt in 0..3 {
        match http_json_once(method, url, headers, body) {
            HttpOutcome::Transport(error) if attempt < 2 => {
                last = HttpOutcome::Transport(error);
                std::thread::sleep(Duration::from_millis(250));
            }
            other => return other,
        }
    }
    last
}

fn http_bytes_once(url: &str) -> Result<Vec<u8>, String> {
    let mut current = url.to_string();
    for _hop in 0..4 {
        let response = match crate::core::http::agent_no_redirect(22).get(&current).call() {
            Ok(response) => response,
            // HTTP durum hataları (403/404 vb.) tekrar denenmez; yalnız aktarım hataları denenir.
            Err(ureq::Error::Status(code, _)) => return Err(format!("Altyazı sunucusu isteği reddetti ({code}).")),
            Err(ureq::Error::Transport(error)) => return Err(format!("Altyazı indirilemedi: {error}")),
        };
        let status = response.status();
        if (300..400).contains(&status) {
            let location = response
                .header("location")
                .ok_or_else(|| "Altyazı yönlendirmesi hedef adres belirtmiyor.".to_string())?;
            current = resolve_redirect_url(&current, location)?;
            continue;
        }
        if !(200..300).contains(&status) {
            return Err(format!("Altyazı sunucusu beklenmeyen yanıt verdi ({status})."));
        }
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take((MAX_SUBTITLE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Altyazı indirilemedi: {e}"))?;
        if bytes.len() > MAX_SUBTITLE_BYTES {
            return Err("Altyazı dosyası çok büyük.".into());
        }
        return Ok(bytes);
    }
    Err("Altyazı adresi çok fazla yönlendirme yaptı.".into())
}

fn http_bytes(url: &str) -> Result<Vec<u8>, String> {
    let mut last = Err("Altyazı indirilemedi.".to_string());
    for attempt in 0..3 {
        match http_bytes_once(url) {
            Ok(bytes) => return Ok(bytes),
            Err(error) if attempt < 2 && error.contains("indirilemedi") => {
                last = Err(error);
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(error) => return Err(error),
        }
    }
    last
}

/// HTTPS + gömülü kullanıcı adı/parola yok + standart dışı port yok.
fn clean_https_url(raw: &str) -> Option<url::Url> {
    let url = url::Url::parse(raw.trim()).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    if let Some(port) = url.port() {
        if port != 443 {
            return None;
        }
    }
    Some(url)
}

fn is_allowed_stremio_url(raw: &str) -> bool {
    let Some(url) = clean_https_url(raw) else { return false };
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (host == "strem.io" || host.ends_with(".strem.io")) && url.path().contains("/download/")
}

fn is_private_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || octets[0] == 0
                || (octets[0] == 100 && (octets[1] & 0xc0) == 64) // 100.64.0.0/10
                || (octets[0] == 192 && octets[1] == 0 && (octets[2] == 0 || octets[2] == 2))
                || (octets[0] == 198 && (octets[1] == 18 || octets[1] == 19))
                || (octets[0] == 203 && octets[1] == 0 && octets[2] == 113)
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (first & 0xfe00) == 0xfc00 // benzersiz yerel (ULA)
                || (first & 0xffc0) == 0xfe80 // bağlantı-yerel
                || v6.to_ipv4_mapped().map(|v4| is_private_ip(IpAddr::V4(v4))).unwrap_or(false)
        }
    }
}

/// İndirme bağlantısı yalnızca açık HTTPS adresi olabilir; özel ağ, geri döngü
/// ve kimlik bilgisi içeren adresler reddedilir.
fn is_safe_https_url(raw: &str) -> bool {
    use std::net::IpAddr;
    let Some(url) = clean_https_url(raw) else { return false };
    match url.host() {
        Some(url::Host::Ipv4(v4)) => !is_private_ip(IpAddr::V4(v4)),
        Some(url::Host::Ipv6(v6)) => !is_private_ip(IpAddr::V6(v6)),
        Some(url::Host::Domain(domain)) => {
            let host = domain.trim_end_matches('.').to_ascii_lowercase();
            if host.is_empty()
                || host == "localhost"
                || host.ends_with(".localhost")
                || host.ends_with(".local")
                || host.ends_with(".internal")
                || !host.contains('.')
            {
                return false;
            }
            host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        }
        None => false,
    }
}

/// Yönlendirme adresini mevcut adrese göre çözer ve yalnız güvenli HTTPS
/// hedeflerine izin verir. Her yönlendirme adımı bu kapıdan geçer.
fn resolve_redirect_url(current: &str, location: &str) -> Result<String, String> {
    let base = url::Url::parse(current).map_err(|_| "Altyazı adresi geçersiz.".to_string())?;
    let next = base.join(location).map_err(|_| "Altyazı yönlendirmesi geçersiz.".to_string())?;
    if !is_safe_https_url(next.as_str()) {
        return Err("Altyazı yönlendirmesi güvenli bulunmadı.".into());
    }
    Ok(next.to_string())
}

fn priority_index(language: &str, priority: &[String]) -> usize {
    let normalized = normalize_language_code(language);
    priority.iter().position(|p| p == &normalized).unwrap_or(priority.len())
}

pub fn search_stremio_subtitles(media_file: &MediaFile, matched: Option<&MetadataMatch>, languages: Option<&[String]>, include_all: bool, preferred: &[String]) -> Result<Vec<SubtitleCandidate>, String> {
    let Some(m) = matched else { return Ok(Vec::new()) };
    if m.provider != "cinemeta" || !m.id.starts_with("tt") {
        return Ok(Vec::new());
    }
    let path = if m.media_type == "series" {
        match (media_file.kind.clone(), media_file.season, media_file.episode) {
            (MediaKind::Episode, Some(s), Some(e)) => format!("series/{}:{s}:{e}", m.id),
            _ => return Ok(Vec::new()),
        }
    } else {
        format!("movie/{}", m.id)
    };
    let url = format!("{STREMIO_BASE}/subtitles/{path}.json");
    let payload = match http_json("GET", &url, &[("Accept", "application/json")], None) {
        HttpOutcome::Ok(value) => value,
        HttpOutcome::Status(code) => return Err(format!("Stremio altyazı servisi yanıt vermedi ({code}).")),
        HttpOutcome::Transport(error) => return Err(format!("Stremio altyazı servisine ulaşılamadı: {error}")),
    };
    let requested: Vec<String> = languages
        .filter(|l| !l.is_empty())
        .map(|l| l.iter().map(|c| normalize_language_code(c)).collect())
        .unwrap_or_else(|| vec!["tr".into(), "en".into()]);
    let mut candidates: Vec<SubtitleCandidate> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for entry in payload.get("subtitles").and_then(|s| s.as_array()).cloned().unwrap_or_default() {
        let url = entry.get("url").and_then(|v| v.as_str()).unwrap_or("");
        let id = entry.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if !is_allowed_stremio_url(url) || id.is_empty() {
            continue;
        }
        let language = normalize_language_code(entry.get("lang").and_then(|v| v.as_str()).unwrap_or("und"));
        if !include_all && !requested.contains(&language) {
            continue;
        }
        if !seen.insert(format!("{language}:{url}")) {
            continue;
        }
        let file_name = entry.get("subtitleFileName").and_then(|v| v.as_str()).unwrap_or("");
        let release = entry.get("movieReleaseName").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
        let raw_title = if !file_name.is_empty() { file_name } else if let Some(r) = release { r } else { "Altyazı" };
        let title = stem_of(raw_title).to_string();
        let hi = { let combined = format!("{raw_title} {}", release.unwrap_or("")); let lower = combined.to_lowercase(); lower.contains("(hi)") || lower.contains(".hi.") || lower.contains("sdh") || lower.contains("hearing") };
        let format_ext = raw_title.rsplit('.').next().map(str::to_lowercase).filter(|e| matches!(e.as_str(), "srt" | "vtt" | "ass" | "ssa"));
        candidates.push(SubtitleCandidate {
            id: format!("stremio:{id}"),
            provider: "stremio".into(),
            language: language.clone(),
            language_label: language_label(&language),
            title,
            release_name: release.map(str::to_string),
            downloads: None,
            rating: None,
            format: format_ext,
            url: Some(url.to_string()),
            file_id: None,
            hearing_impaired: hi,
            machine_translated: false,
        });
    }
    let mut order: Vec<String> = preferred.to_vec();
    for code in ["tr", "en"] {
        if !order.iter().any(|c| c == code) {
            order.push(code.into());
        }
    }
    candidates.sort_by(|a, b| {
        priority_index(&a.language, &order)
            .cmp(&priority_index(&b.language, &order))
            .then_with(|| a.hearing_impaired.cmp(&b.hearing_impaired))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    candidates.truncate(160);
    Ok(candidates)
}

fn search_opensubtitles_api(api_key: &str, media_file: &MediaFile, matched: Option<&MetadataMatch>, languages: &[String]) -> Result<Vec<SubtitleCandidate>, String> {
    let mut params: Vec<String> = Vec::new();
    params.push(format!("languages={}", url_encode(&languages.join(","))));
    params.push("order_by=download_count".into());
    params.push("order_direction=desc".into());
    let is_episode = media_file.kind == MediaKind::Episode;
    params.push(format!("type={}", if is_episode { "episode" } else { "movie" }));
    if is_episode {
        params.push(format!("season_number={}", media_file.season.unwrap_or(1)));
        params.push(format!("episode_number={}", media_file.episode.unwrap_or(1)));
    }
    let imdb_numeric = matched.and_then(|m| {
        if m.provider == "cinemeta" {
            m.id.strip_prefix("tt").filter(|rest| rest.chars().all(|c| c.is_ascii_digit()))
        } else {
            None
        }
    });
    match imdb_numeric {
        Some(num) => params.push(format!("{}={num}", if is_episode { "parent_imdb_id" } else { "imdb_id" })),
        None => {
            let parsed = parse_media_file_name(&media_file.file_name, None);
            let query = matched.map(|m| m.name.clone()).unwrap_or(parsed.title);
            params.push(format!("query={}", url_encode(&query)));
        }
    }
    let url = format!("{OPENSUBTITLES_BASE}/subtitles?{}", params.join("&"));
    let payload = match http_json("GET", &url, &[("Accept", "application/json"), ("Api-Key", api_key)], None) {
        HttpOutcome::Ok(value) => value,
        HttpOutcome::Status(401 | 403) => return Err("OpenSubtitles API anahtarı kabul edilmedi.".into()),
        HttpOutcome::Status(code) => return Err(format!("OpenSubtitles yanıt vermedi ({code}).")),
        HttpOutcome::Transport(error) => return Err(format!("OpenSubtitles'a ulaşılamadı: {error}")),
    };
    let mut candidates = Vec::new();
    for item in payload.get("data").and_then(|d| d.as_array()).cloned().unwrap_or_default() {
        let Some(attr) = item.get("attributes") else { continue };
        let Some(file) = attr.get("files").and_then(|f| f.as_array()).and_then(|f| f.first()) else { continue };
        let Some(file_id) = file.get("file_id").and_then(|v| v.as_i64()) else { continue };
        let file_name = file.get("file_name").and_then(|v| v.as_str()).unwrap_or("");
        let language = normalize_language_code(attr.get("language").and_then(|v| v.as_str()).unwrap_or("und"));
        let title = attr
            .get("release")
            .and_then(|v| v.as_str())
            .or_else(|| attr.get("movie_name").and_then(|v| v.as_str()))
            .map(str::to_string)
            .unwrap_or_else(|| stem_of(file_name).to_string());
        candidates.push(SubtitleCandidate {
            id: format!("opensubtitles:{file_id}"),
            provider: "opensubtitles".into(),
            language: language.clone(),
            language_label: language_label(&language),
            title,
            release_name: attr.get("release").and_then(|v| v.as_str()).map(str::to_string),
            downloads: attr.get("download_count").and_then(|v| v.as_u64()),
            rating: attr.get("ratings").and_then(|v| v.as_f64()),
            format: file_name.rsplit('.').next().map(str::to_lowercase).filter(|e| matches!(e.as_str(), "srt" | "vtt" | "ass" | "ssa")),
            url: None,
            file_id: Some(file_id),
            hearing_impaired: attr.get("hearing_impaired").and_then(|v| v.as_bool()).unwrap_or(false),
            machine_translated: attr.get("machine_translated").and_then(|v| v.as_bool()).unwrap_or(false),
        });
    }
    Ok(candidates)
}

pub fn search_subtitles(
    store: &Store,
    media_file: &MediaFile,
    matched: Option<&MetadataMatch>,
    languages: Option<&[String]>,
    include_all: bool,
) -> SubtitleSearchResponse {
    let settings = &store.data.settings;
    let mut response = SubtitleSearchResponse::default();
    let requested: Vec<String> = languages
        .filter(|l| !l.is_empty())
        .map(|l| l.to_vec())
        .unwrap_or_else(|| settings.preferred_subtitle_languages.clone());
    let has_imdb = matched.map(|m| m.provider == "cinemeta" && m.id.starts_with("tt")).unwrap_or(false);
    if has_imdb {
        match search_stremio_subtitles(media_file, matched, Some(&requested), include_all, &settings.preferred_subtitle_languages) {
            Ok(list) => {
                response.candidates.extend(list);
                response.providers.push("OpenSubtitles (Stremio)".into());
            }
            Err(error) => response.notices.push(error),
        }
    } else {
        response.notices.push("Yapım henüz eşleştirilmedi. Altyazı aramak için detay ekranından yapımı eşleştirin.".into());
    }
    let api_key = settings.effective_api_key();
    if !api_key.is_empty() {
        let mut api_languages = requested.clone();
        if include_all {
            api_languages = vec!["tr".into(), "en".into(), "de".into(), "fr".into(), "es".into(), "it".into(), "pt".into(), "ru".into(), "ar".into(), "ja".into(), "ko".into(), "zh".into()];
        }
        match search_opensubtitles_api(&api_key, media_file, matched, &api_languages) {
            Ok(list) => {
                response.candidates.extend(list);
                response.providers.push("OpenSubtitles".into());
            }
            Err(error) => response.notices.push(error),
        }
    }
    let mut seen = std::collections::HashSet::new();
    response.candidates.retain(|c| seen.insert(c.id.clone()));
    if !include_all {
        let allowed: Vec<String> = requested.iter().map(|l| normalize_language_code(l)).collect();
        response.candidates.retain(|c| allowed.contains(&c.language));
    }
    let mut order: Vec<String> = requested.clone();
    for code in ["tr", "en"] {
        if !order.iter().any(|c| c == code) {
            order.push(code.into());
        }
    }
    response.candidates.sort_by(|a, b| {
        priority_index(&a.language, &order)
            .cmp(&priority_index(&b.language, &order))
            .then_with(|| b.downloads.unwrap_or(0).cmp(&a.downloads.unwrap_or(0)))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    response.candidates.truncate(200);
    response
}

pub struct DownloadedSubtitle {
    pub content: String,
}

/// Altyazıyı ağdan indirir ve doğrular; kayıt defterine dokunmaz. Ağ işi arka
/// planda yapılır, kurulum canlı kayıt üzerinde arayüz iş parçacığında tamamlanır.
pub fn download_subtitle_content(api_key: &str, candidate: &SubtitleCandidate) -> Result<DownloadedSubtitle, String> {
    let bytes: Vec<u8> = if candidate.provider == "stremio" {
        let url = candidate.url.as_deref().unwrap_or("");
        if !is_allowed_stremio_url(url) {
            return Err("Altyazı adresi güvenli bulunmadı.".into());
        }
        http_bytes(url)?
    } else if candidate.provider == "opensubtitles" {
        let key = api_key.trim();
        if key.is_empty() {
            return Err("OpenSubtitles API anahtarı tanımlı değil.".into());
        }
        let file_id = candidate.file_id.ok_or_else(|| "Altyazı kimliği geçersiz.".to_string())?;
        let body = json!({ "file_id": file_id });
        let payload = match http_json("POST", &format!("{OPENSUBTITLES_BASE}/download"), &[("Accept", "application/json"), ("Content-Type", "application/json"), ("Api-Key", key)], Some(&body)) {
            HttpOutcome::Ok(value) => value,
            HttpOutcome::Status(401 | 403) => return Err("OpenSubtitles indirme izni vermedi. API anahtarınızı ve günlük indirme hakkınızı kontrol edin.".into()),
            HttpOutcome::Status(code) => return Err(format!("OpenSubtitles indirme isteğini reddetti ({code}).")),
            HttpOutcome::Transport(error) => return Err(format!("OpenSubtitles'a ulaşılamadı: {error}")),
        };
        let link = payload.get("link").and_then(|v| v.as_str()).unwrap_or("");
        if !is_safe_https_url(link) {
            return Err("OpenSubtitles indirme bağlantısı alınamadı.".into());
        }
        http_bytes(link)?
    } else {
        return Err("Bilinmeyen altyazı kaynağı.".into());
    };
    let content = decode_subtitle_bytes(&bytes);
    if content.trim().is_empty() || !looks_like_subtitle(&content) {
        return Err("İndirilen dosya geçerli bir altyazı gibi görünmüyor.".into());
    }
    Ok(DownloadedSubtitle { content })
}

pub fn downloaded_subtitle_label(candidate: &SubtitleCandidate) -> String {
    let short: String = if candidate.title.chars().count() > 46 {
        format!("{}…", candidate.title.chars().take(45).collect::<String>())
    } else {
        candidate.title.clone()
    };
    format!("{} · {}", language_label(&candidate.language), short)
}

pub fn download_and_install_subtitle(store: &mut Store, data_dir: &Path, media_file: &MediaFile, candidate: &SubtitleCandidate) -> Result<LoadedSubtitle, String> {
    let key = store.data.settings.effective_api_key();
    let downloaded = download_subtitle_content(&key, candidate)?;
    let label = downloaded_subtitle_label(candidate);
    persist_installed_subtitle(
        store,
        data_dir,
        media_file,
        &label,
        &candidate.language,
        &downloaded.content,
        "download",
        Some(&candidate.provider),
        Some(&candidate.title),
    )
}

pub fn test_open_subtitles_key(api_key: &str) -> (bool, String) {
    let key = api_key.trim();
    if key.is_empty() {
        return (false, "Önce bir API anahtarı girin.".into());
    }
    match http_json("GET", &format!("{OPENSUBTITLES_BASE}/infos/languages"), &[("Accept", "application/json"), ("Api-Key", key)], None) {
        HttpOutcome::Ok(_) => (true, "OpenSubtitles bağlantısı doğrulandı.".into()),
        HttpOutcome::Status(401 | 403) => (false, "Anahtar kabul edilmedi. OpenSubtitles panelinden oluşturduğunuz API anahtarını kontrol edin.".into()),
        HttpOutcome::Status(code) => (false, format!("OpenSubtitles şu anda yanıt vermiyor ({code}).")),
        HttpOutcome::Transport(error) => (false, format!("Bağlantı kurulamadı: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stremio_indirme_adresleri_yalnizca_guvenli_alan_adi_ve_yoldan_kabul_edilir() {
        assert!(is_allowed_stremio_url("https://subs5.strem.io/en/download/subencoding-stremio-utf8/src-api/file/1952846466"));
        assert!(is_allowed_stremio_url("https://strem.io/en/download/x"));
        assert!(!is_allowed_stremio_url("http://subs5.strem.io/download/x"));
        assert!(!is_allowed_stremio_url("https://subs5.strem.io.evil.example/download/x"));
        assert!(!is_allowed_stremio_url("https://evil.example/download/x"));
        assert!(!is_allowed_stremio_url("https://subs5.strem.io/other/x"));
        assert!(!is_allowed_stremio_url("file:///C:/Windows/win.ini"));
        // Kullanıcı adı/parola (userinfo) hilesiyle alan adı taklidi reddedilmeli.
        assert!(!is_allowed_stremio_url("https://subs5.strem.io:443@evil.example/en/download/x"));
        assert!(!is_allowed_stremio_url("https://user:pass@subs5.strem.io/en/download/x"));
        assert!(!is_allowed_stremio_url("https://subs5.strem.io:8443/en/download/x"));
        assert!(!is_allowed_stremio_url("https://subs5.strem.io%40evil.example/en/download/x"));
    }

    #[test]
    fn opensubtitles_indirme_baglantilari_ozel_ag_adreslerine_izin_vermez() {
        assert!(is_safe_https_url("https://dl.opensubtitles.com/download/abc"));
        assert!(is_safe_https_url("https://fs9.opensubtitles.com/x"));
        assert!(!is_safe_https_url("http://dl.opensubtitles.com/x"));
        assert!(!is_safe_https_url("https://127.0.0.1/x"));
        assert!(!is_safe_https_url("https://localhost/x"));
        assert!(!is_safe_https_url("https://192.168.1.20/x"));
        assert!(!is_safe_https_url("https://172.16.5.4/x"));
        assert!(!is_safe_https_url("https://10.0.0.1/x"));
        assert!(!is_safe_https_url("https://printer.local/x"));
        // userinfo ile gerçek hedefi gizleme ve IPv6 özel adresleri reddedilmeli.
        assert!(!is_safe_https_url("https://dl.opensubtitles.com@127.0.0.1/x"));
        assert!(!is_safe_https_url("https://user:pass@dl.opensubtitles.com/x"));
        assert!(!is_safe_https_url("https://[::1]/x"));
        assert!(!is_safe_https_url("https://[::ffff:127.0.0.1]/x"));
        assert!(!is_safe_https_url("https://[fd00::1]/x"));
        assert!(!is_safe_https_url("https://169.254.169.254/latest/meta-data"));
        assert!(!is_safe_https_url("https://dl.opensubtitles.com:8443/x"));
        assert!(is_safe_https_url("https://dl.opensubtitles.com:443/x"));
    }

    #[test]
    fn bos_veya_bozuk_icerik_altyazi_olarak_kabul_edilmez() {
        assert!(!looks_like_subtitle(""));
        assert!(!looks_like_subtitle("<!DOCTYPE html><html><body>404</body></html>"));
        assert!(looks_like_subtitle("1\n00:00:01,000 --> 00:00:02,000\nMerhaba\n"));
        assert!(looks_like_subtitle("[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Merhaba\n"));
    }

    #[test]
    fn bos_veya_gecersiz_saatli_cue_listesi_bos_doner() {
        let (format, cues) = parse_subtitles("", "bos.srt");
        assert_eq!(format, "srt");
        assert!(cues.is_empty());
        let (_, cues) = parse_subtitles("1\n99:99 --> 00:00:02,000\nbozuk\n", "bozuk.srt");
        assert!(cues.is_empty());
        let (_, cues) = parse_subtitles("[Events]\nDialogue: 0,bozuk,0:00:02.00,Default,,0,0,0,,x\n", "bozuk.ass");
        assert!(cues.is_empty());
    }

    #[test]
    fn yonlendirmeler_her_adimda_https_ve_genel_ag_hedefi_olarak_dogrulanir() {
        // Aynı alan adındaki göreli yönlendirme güvenli.
        assert_eq!(
            resolve_redirect_url("https://dl.opensubtitles.com/download/a", "/cdn/b.zipsub").unwrap(),
            "https://dl.opensubtitles.com/cdn/b.zipsub"
        );
        // Açık HTTPS CDN alan adına yönlendirme kabul edilir.
        assert_eq!(
            resolve_redirect_url("https://dl.opensubtitles.com/a", "https://fs9.opensubtitles.com/file").unwrap(),
            "https://fs9.opensubtitles.com/file"
        );
        // HTTP'ye, geri döngüye, özel ağa veya kimlik bilgili adrese yönlendirme reddedilir.
        assert!(resolve_redirect_url("https://dl.opensubtitles.com/a", "http://dl.opensubtitles.com/a").is_err());
        assert!(resolve_redirect_url("https://dl.opensubtitles.com/a", "https://127.0.0.1/gizli").is_err());
        assert!(resolve_redirect_url("https://dl.opensubtitles.com/a", "//192.168.1.1/yönetici").is_err());
        assert!(resolve_redirect_url("https://dl.opensubtitles.com/a", "https://kullanici@dl.opensubtitles.com/a").is_err());
        // Genel IPv6 hedefi kabul, özel IPv6 reddedilir (parantezli literal gerçekten ayrıştırılır).
        assert!(is_safe_https_url("https://[2606:4700:4700::1111]/x"));
        assert!(!is_safe_https_url("https://[fe80::1]/x"));
    }
}
