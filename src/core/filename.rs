//! Dosya adı çözümleme, biçimlendirme ve yapım kimliği üretimi.

use crate::core::models::MediaKind;
use regex::Regex;
use sha1::{Digest, Sha1};
use std::path::Path;
use std::sync::OnceLock;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParsedMediaName {
    pub kind: MediaKind,
    pub title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub year: Option<u32>,
    pub collection_id: String,
}

fn release_tags() -> &'static [&'static str] {
    &[
        "2160p", "1080p", "1080i", "720p", "576p", "480p", "4k", "uhd", "bluray", "blu-ray", "bdrip",
        "brrip", "bdremux", "remux", "webrip", "web-dl", "webdl", "web", "hdtv", "dvdrip", "dvdscr",
        "hdrip", "x264", "x265", "h264", "h265", "hevc", "avc", "av1", "xvid", "divx", "10bit", "8bit",
        "hdr", "hdr10", "dv", "dolby", "proper", "repack", "extended", "unrated", "internal", "multi",
        "dual", "dublaj", "altyazili", "altyazılı", "turkce", "türkçe", "turkish", "türk", "english",
        "hin", "ita", "eng", "ger", "fre", "spa",
    ]
}

pub fn is_release_tag(token: &str) -> bool {
    let cleaned = token.trim_matches(|c: char| "[](){}".contains(c)).to_lowercase();
    release_tags().contains(&cleaned.as_str())
}

pub fn clean_title(raw: &str) -> String {
    let mut text = raw.replace(['.', '_'], " ");
    // Baştaki [Grup] etiketini at.
    let trimmed = text.trim_start();
    if trimmed.starts_with('[') {
        if let Some(end) = trimmed.find(']') {
            text = trimmed[end + 1..].to_string();
        }
    }
    let text = text
        .replace("()", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    text.trim_matches(|c: char| c.is_whitespace() || "-–—|:".contains(c))
        .to_string()
}

pub fn truncate_at_release_tag(raw: &str) -> String {
    let tokens: Vec<&str> = raw.split([' ', '.', '_']).filter(|t| !t.is_empty()).collect();
    for (index, token) in tokens.iter().enumerate() {
        if index > 0 && is_release_tag(token) {
            return tokens[..index].join(" ");
        }
    }
    tokens.join(" ")
}

/// Son geçerli yıl adayını döndürür (çözünürlük sayılarını yıl sanmaz).
/// Yalnız bayt katmanında çalışır; çok baytlı UTF-8 karakterlerinin ortasından
/// dilim almadığı için Türkçe/Unicode adlarda asla paniklemez.
fn year_candidates(raw: &str) -> Vec<(u32, usize)> {
    let bytes = raw.as_bytes();
    let mut found = Vec::new();
    if bytes.len() < 4 {
        return found;
    }
    for i in 0..=bytes.len() - 4 {
        if !bytes[i..i + 4].iter().all(u8::is_ascii_digit) {
            continue;
        }
        // Yılın hemen öncesi/sonrası başka bir ASCII harf/rakam olmamalı;
        // "1920x1080" gibi çözünürlükler x yüzünden elenir.
        let before_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        let after_ok = match bytes.get(i + 4) {
            None => true,
            Some(byte) => !byte.is_ascii_alphanumeric() && *byte != b'x' && *byte != b'X',
        };
        if !before_ok || !after_ok {
            continue;
        }
        // Dört baytın tamamı ASCII rakam olduğundan bu dilim geçerli UTF-8 sınırındadır.
        if let Ok(year) = raw[i..i + 4].parse::<u32>() {
            if (1900..=2099).contains(&year) {
                found.push((year, i));
            }
        }
    }
    found
}

/// Dosya adındaki son geçerli yıl adayı: "Blade Runner 2049 (2017)" → 2017.
pub fn extract_year(raw: &str) -> Option<(u32, usize)> {
    year_candidates(raw).pop()
}

/// İlk geçerli yıl adayı: "2011–2019" aralığında başlangıç yılı 2011.
pub fn extract_first_year(raw: &str) -> Option<(u32, usize)> {
    year_candidates(raw).into_iter().next()
}

fn year_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(.*?)[\s._-]*s(\d{1,2})[\s._-]*[eb](\d{1,3})").unwrap())
}
fn x_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(.*?)[\s._-]+(\d{1,2})x(\d{1,3})").unwrap())
}
fn tr_season_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(.*?)[\s._-]*(\d{1,2})\.?[\s._-]*(?:sezon|season)[\s._-]*(\d{1,3})\.?[\s._-]*(?:bölüm|bolum|episode)").unwrap()
    })
}

fn folder_title(folder: Option<&str>) -> String {
    let Some(folder) = folder else { return String::new() };
    let raw = folder.trim();
    // "Season 1", "S01", "1. Sezon" gibi klasörlerde bir üst klasör yapım adıdır; çağıran taraf zaten düzeltir.
    let title = clean_title(&truncate_at_release_tag(raw));
    if title.is_empty() { "Bilinmeyen Yapım".into() } else { title }
}

/// Dosya adını (ve gerekirse klasör adını) yapım adı, sezon ve bölüme ayırır.
pub fn parse_media_file_name(file_name: &str, folder_name: Option<&str>) -> ParsedMediaName {
    let without_ext = match file_name.rfind('.') {
        Some(index) if index > 0 => &file_name[..index],
        _ => file_name,
    };
    let normalized = without_ext.replace(['.', '_'], " ");
    let normalized = normalized.split_whitespace().collect::<Vec<_>>().join(" ");

    let patterns = [year_regex(), tr_season_regex(), x_regex()];
    for re in patterns {
        if let Some(caps) = re.captures(&normalized) {
            let title_raw = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let season: u32 = caps.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(1);
            let episode: u32 = caps.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(1);
            let truncated = truncate_at_release_tag(title_raw);
            let (year, title) = match extract_year(&truncated) {
                Some((y, pos)) => {
                    let before = clean_title(&truncated[..pos]);
                    (Some(y), if before.is_empty() { clean_title(title_raw) } else { before })
                }
                None => (None, clean_title(&truncated)),
            };
            let title = if title.is_empty() { folder_title(folder_name) } else { title };
            let slug = slugify_title(&title);
            return ParsedMediaName {
                kind: MediaKind::Episode,
                collection_id: format!("series:{slug}"),
                title,
                season: Some(season),
                episode: Some(episode),
                year,
            };
        }
    }

    // Film / tek video
    let tokens: Vec<&str> = normalized.split(' ').filter(|t| !t.is_empty()).collect();
    let cutoff = tokens
        .iter()
        .enumerate()
        .find(|(i, t)| *i > 0 && is_release_tag(t))
        .map(|(i, _)| i)
        .unwrap_or(tokens.len());
    let before_tags = tokens[..cutoff].join(" ");
    let (year, title) = match extract_year(&before_tags) {
        Some((y, pos)) => {
            let before = clean_title(&before_tags[..pos]);
            (Some(y), if before.is_empty() { clean_title(&before_tags) } else { before })
        }
        None => (None, clean_title(&before_tags)),
    };
    let mut title = title;
    if title.is_empty() {
        title = clean_title(&without_ext);
    }
    if title.is_empty() {
        title = folder_title(folder_name);
    }
    let slug = slugify_title(&title);
    let collection_id = match year {
        Some(y) => format!("movie:{slug}-{y}"),
        None => format!("movie:{slug}"),
    };
    ParsedMediaName {
        kind: MediaKind::Movie,
        collection_id,
        title,
        season: None,
        episode: None,
        year,
    }
}

pub fn slugify_title(raw: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for ch in raw.chars() {
        let mapped: Option<char> = match ch {
            'ı' | 'İ' | 'I' | 'i' => Some('i'),
            'ş' | 'Ş' => Some('s'),
            'ğ' | 'Ğ' => Some('g'),
            'ü' | 'Ü' => Some('u'),
            'ö' | 'Ö' => Some('o'),
            'ç' | 'Ç' => Some('c'),
            c if c.is_ascii_alphanumeric() => Some(c.to_ascii_lowercase()),
            c if c.is_alphanumeric() => {
                // Latin dışı harfleri korumak yerine tireye çevir.
                None
            }
            _ => None,
        };
        match mapped {
            Some(c) => {
                out.push(c);
                last_dash = false;
            }
            None => {
                if !last_dash {
                    out.push('-');
                    last_dash = true;
                }
            }
        }
        if out.len() >= 64 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() { "bilinmeyen".into() } else { trimmed }
}

pub fn media_id_for_path(file_path: &str) -> String {
    let normalized = if cfg!(windows) {
        Path::new(file_path).to_string_lossy().to_lowercase()
    } else {
        file_path.to_string()
    };
    let mut hasher = Sha1::new();
    hasher.update(normalized.as_bytes());
    let digest = format!("{:x}", hasher.finalize());
    format!("m_{}", &digest[..16])
}

pub fn is_media_extension(file_name: &str) -> bool {
    let lower = file_name.to_lowercase();
    [".mp4", ".mkv", ".webm", ".mov", ".m4v", ".avi", ".ts", ".m2ts", ".wmv", ".flv", ".mpg", ".mpeg"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

pub fn format_clock(ms: i64, force_hours: bool) -> String {
    let total_seconds = (ms.max(0)) / 1000;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;
    if hours > 0 || force_hours {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "—".into();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut index = 0;
    while value >= 1024.0 && index < units.len() - 1 {
        value /= 1024.0;
        index += 1;
    }
    let digits = if value >= 100.0 || index == 0 { 0 } else if value >= 10.0 { 1 } else { 2 };
    format!("{value:.digits$} {}", units[index]).replace('.', ",")
}

pub fn format_episode_code(season: Option<u32>, episode: Option<u32>) -> String {
    format!(
        "S{:02} · B{:02}",
        season.unwrap_or(0),
        episode.unwrap_or(0)
    )
}

pub fn format_bitrate(bps: u64) -> String {
    if bps == 0 {
        "—".into()
    } else if bps >= 1_000_000 {
        format!("{:.1} Mbps", bps as f64 / 1_000_000.0).replace('.', ",")
    } else {
        format!("{} kbps", bps / 1000)
    }
}

pub fn format_resolution(width: Option<u32>, height: Option<u32>) -> String {
    let (Some(w), Some(h)) = (width, height) else { return "—".into() };
    let label = if h >= 4320 {
        "8K"
    } else if h >= 2160 {
        "4K"
    } else if h >= 1440 {
        "2K"
    } else if h >= 1080 {
        "Full HD"
    } else if h >= 720 {
        "HD"
    } else {
        ""
    };
    if label.is_empty() {
        format!("{w}×{h}")
    } else {
        format!("{label} · {w}×{h}")
    }
}

pub fn codec_label(codec: &str) -> String {
    match codec.to_lowercase().as_str() {
        "h264" => "H.264".into(),
        "hevc" => "HEVC / H.265".into(),
        "av1" => "AV1".into(),
        "vp9" => "VP9".into(),
        "vp8" => "VP8".into(),
        "mpeg4" => "MPEG-4".into(),
        "mpeg2video" => "MPEG-2".into(),
        "vc1" => "VC-1".into(),
        "aac" => "AAC".into(),
        "ac3" => "Dolby Digital (AC-3)".into(),
        "eac3" => "Dolby Digital Plus".into(),
        "dts" => "DTS".into(),
        "truehd" => "Dolby TrueHD".into(),
        "flac" => "FLAC".into(),
        "opus" => "Opus".into(),
        "mp3" => "MP3".into(),
        "vorbis" => "Vorbis".into(),
        "subrip" | "srt" => "SRT".into(),
        "ass" => "ASS".into(),
        "ssa" => "SSA".into(),
        "mov_text" => "MP4 metin".into(),
        "webvtt" => "WebVTT".into(),
        "hdmv_pgs_subtitle" => "PGS".into(),
        "dvd_subtitle" => "DVD".into(),
        other => other.to_uppercase(),
    }
}

pub fn channel_label(channels: u32, layout: Option<&str>) -> String {
    if let Some(layout) = layout {
        if !layout.is_empty() {
            return layout.replace("(side)", "").replace("(back)", "").trim().to_string();
        }
    }
    match channels {
        8 => "7.1".into(),
        6 => "5.1".into(),
        2 => "Stereo".into(),
        1 => "Mono".into(),
        n => format!("{n} kanal"),
    }
}
