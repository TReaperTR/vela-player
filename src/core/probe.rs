//! ffprobe çıktısını Vela'nın anladığı medya bilgisine çevirir.

use crate::core::languages::normalize_language_code;
use crate::core::models::{AudioTrack, Chapter, MediaProbe, SubtitleTrackInfo};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;

fn as_u64(v: Option<&Value>) -> Option<u64> {
    let v = v?;
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok())).or_else(|| {
        v.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)
    })
}

fn as_f64(v: Option<&Value>) -> Option<f64> {
    let v = v?;
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
}

fn tag<'a>(tags: Option<&'a Value>, key: &str) -> Option<&'a str> {
    tags?.get(key)?.as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn tag_ci(tags: Option<&Value>, key: &str) -> Option<String> {
    let map = tags?.as_object()?;
    for (k, v) in map {
        if k.eq_ignore_ascii_case(key) {
            if let Some(s) = v.as_str() {
                let s = s.trim();
                if !s.is_empty() {
                    return Some(s.to_string());
                }
            }
        }
    }
    None
}

fn disposition(stream: &Value, key: &str) -> i64 {
    stream.get("disposition").and_then(|d| d.get(key)).and_then(|v| v.as_i64()).unwrap_or(0)
}

pub fn classify_chapter_title(title: &str) -> &'static str {
    // Unicode küçük harfe çevirirken Türkçe büyük I/İ ve aksanlar farklı davranır
    // ("AÇILIŞ" → "açiliş", "İntro" → "i̇ntro"). Bu yüzden hem küçük harfli hem
    // de aksanları sadeleştirilmiş (ASCII) biçime bakılır.
    let lower = title.to_lowercase().replace('\u{307}', "");
    let folded: String = lower
        .chars()
        .map(|c| match c {
            'ç' => 'c',
            'ğ' => 'g',
            'ı' | 'i' | 'İ' | 'I' => 'i',
            'ö' => 'o',
            'ş' => 's',
            'ü' => 'u',
            'â' | 'á' | 'à' => 'a',
            'é' | 'è' => 'e',
            other => other,
        })
        .collect();
    let has = |keys: &[&str]| keys.iter().any(|k| lower.contains(k) || folded.contains(k));
    if has(&["opening", "intro", "açılış", "acilis", "jenerik", "giriş", "giris", "title sequence", "opening credits"]) {
        return "intro";
    }
    if has(&["end credits", "closing credits", "kapanış", "kapanis", "kredi", "outro"])
        || lower
            .split_whitespace()
            .chain(folded.split_whitespace())
            .any(|w| w.trim_matches(|c: char| !c.is_alphanumeric()) == "credits")
    {
        return "credits";
    }
    "chapter"
}

pub fn classify_subtitle_codec(codec: &str) -> (bool, Option<String>) {
    let lower = codec.to_lowercase();
    const SUPPORTED: &[&str] = &[
        "subrip", "srt", "ass", "ssa", "mov_text", "webvtt", "text", "microdvd", "jacosub", "sami",
        "realtext", "subviewer", "subviewer1", "vplayer", "mpl2", "pjs", "stl",
    ];
    if SUPPORTED.contains(&lower.as_str()) {
        return (true, None);
    }
    if ["pgs", "dvd_subtitle", "dvb_subtitle", "xsub", "dvb_teletext", "hdmv"]
        .iter()
        .any(|hint| lower.contains(hint))
    {
        return (false, Some("Görüntü tabanlı altyazı (PGS/DVD) metne çevrilemiyor.".into()));
    }
    (false, Some("Bu altyazı biçimi oynatıcı içinde çözülemiyor.".into()))
}

fn parse_fraction(value: Option<&Value>) -> Option<f64> {
    let raw = value?.as_str()?;
    let mut parts = raw.split('/');
    let a: f64 = parts.next()?.parse().ok()?;
    let b: f64 = parts.next().unwrap_or("1").parse().ok()?;
    if b == 0.0 {
        return None;
    }
    let fps = a / b;
    if fps > 0.0 && fps < 1000.0 { Some((fps * 1000.0).round() / 1000.0) } else { None }
}

/// ffprobe JSON metnini ayrıştırır. Saf fonksiyon — birim testlerde doğrudan kullanılır.
pub fn parse_probe_output(raw: &Value, fallback_size: u64) -> MediaProbe {
    let format = raw.get("format").cloned().unwrap_or(Value::Null);
    let streams = raw.get("streams").and_then(|s| s.as_array()).cloned().unwrap_or_default();
    let empty = Vec::new();

    let video_streams: Vec<&Value> = streams
        .iter()
        .filter(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("video"))
        .collect();
    let main_video = video_streams
        .iter()
        .find(|s| disposition(s, "attached_pic") != 1)
        .or_else(|| video_streams.first())
        .copied();
    let audio_streams: Vec<&Value> = streams
        .iter()
        .filter(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("audio"))
        .collect();

    let format_duration_ms = (as_f64(format.get("duration")).unwrap_or(0.0) * 1000.0).round() as i64;
    let video_duration_ms = main_video
        .and_then(|s| as_f64(s.get("duration")))
        .map(|d| (d * 1000.0).round() as i64)
        .unwrap_or(0);
    let audio_duration_ms = audio_streams
        .iter()
        .filter_map(|s| as_f64(s.get("duration")))
        .map(|d| (d * 1000.0).round() as i64)
        .fold(0, i64::max);
    let duration_ms = format_duration_ms.max(video_duration_ms).max(audio_duration_ms).max(0);

    let audio: Vec<AudioTrack> = audio_streams
        .iter()
        .map(|stream| AudioTrack {
            stream_index: stream.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            codec: stream.get("codec_name").and_then(|v| v.as_str()).unwrap_or("unknown").to_lowercase(),
            language: normalize_language_code(stream.get("tags").and_then(|t| t.get("language")).and_then(|v| v.as_str()).unwrap_or("und")),
            title: stream.get("tags").and_then(|t| t.get("title")).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
            channels: stream.get("channels").and_then(|v| v.as_u64()).unwrap_or(2) as u32,
            channel_layout: stream.get("channel_layout").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(str::to_string),
            default: disposition(stream, "default") == 1 || tag_ci(stream.get("tags"), "DEFAULT").as_deref() == Some("1"),
            bitrate: as_u64(stream.get("bit_rate")),
        })
        .collect();

    let subtitles: Vec<SubtitleTrackInfo> = streams
        .iter()
        .filter(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("subtitle"))
        .map(|stream| {
            let codec = stream.get("codec_name").and_then(|v| v.as_str()).unwrap_or("unknown").to_lowercase();
            let (supported, reason) = classify_subtitle_codec(&codec);
            let forced_flag = disposition(stream, "forced");
            SubtitleTrackInfo {
                stream_index: stream.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                codec,
                language: normalize_language_code(stream.get("tags").and_then(|t| t.get("language")).and_then(|v| v.as_str()).unwrap_or("und")),
                title: tag(stream.get("tags"), "title").map(str::to_string),
                default: disposition(stream, "default") == 1,
                forced: forced_flag == 1 || forced_flag == 2,
                supported,
                reason,
            }
        })
        .collect();

    let raw_chapters = raw.get("chapters").and_then(|c| c.as_array()).cloned().unwrap_or(empty);
    let mut chapters: Vec<Chapter> = raw_chapters
        .iter()
        .enumerate()
        .map(|(index, ch)| {
            let start_ms = (as_f64(ch.get("start_time")).unwrap_or(0.0) * 1000.0).round().max(0.0) as i64;
            let end_ms = (as_f64(ch.get("end_time")).unwrap_or(0.0) * 1000.0).round().max(0.0) as i64;
            let title = ch
                .get("tags")
                .and_then(|t| t.get("title"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("Bölüm {}", index + 1));
            let kind = classify_chapter_title(&title).to_string();
            Chapter { index: index as u32, start_ms, end_ms, title, kind }
        })
        .collect();
    for i in 0..chapters.len() {
        let next_start = chapters.get(i + 1).map(|c| c.start_ms);
        let current = &mut chapters[i];
        if current.end_ms <= current.start_ms {
            current.end_ms = next_start.unwrap_or(duration_ms);
        }
        if duration_ms > 0 && current.end_ms > duration_ms {
            current.end_ms = duration_ms;
        }
    }
    chapters.retain(|c| c.end_ms > c.start_ms);

    let size_bytes = as_u64(format.get("size")).unwrap_or(fallback_size);
    let bitrate = as_u64(format.get("bit_rate")).unwrap_or_else(|| {
        if duration_ms > 0 && size_bytes > 0 {
            (size_bytes as f64 * 8.0 * 1000.0 / duration_ms as f64).round() as u64
        } else {
            0
        }
    });

    MediaProbe {
        duration_ms,
        size_bytes,
        bitrate,
        format_name: format.get("format_name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        width: main_video.and_then(|s| s.get("width")).and_then(|v| v.as_u64()).map(|v| v as u32),
        height: main_video.and_then(|s| s.get("height")).and_then(|v| v.as_u64()).map(|v| v as u32),
        video_stream_index: main_video.and_then(|s| s.get("index")).and_then(|v| v.as_u64()).map(|v| v as u32),
        video_codec: main_video.and_then(|s| s.get("codec_name")).and_then(|v| v.as_str()).map(|s| s.to_lowercase()),
        pix_fmt: main_video.and_then(|s| s.get("pix_fmt")).and_then(|v| v.as_str()).map(str::to_string),
        fps: parse_fraction(main_video.and_then(|s| s.get("avg_frame_rate")))
            .or_else(|| parse_fraction(main_video.and_then(|s| s.get("r_frame_rate")))),
        video_bitrate: main_video.and_then(|s| as_u64(s.get("bit_rate"))),
        audio,
        subtitles,
        chapters,
    }
}

pub fn probe_media_file(file_path: &str, ffprobe_path: &str) -> Result<MediaProbe, String> {
    let meta = fs::metadata(file_path).map_err(|_| "Dosya bulunamadı ya da erişilemiyor.".to_string())?;
    let output = Command::new(ffprobe_path)
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams", "-show_chapters", file_path])
        .output()
        .map_err(|e| format!("Dosya bilgisi aracı başlatılamadı: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim().lines().last().unwrap_or("").trim();
        return Err(if detail.is_empty() {
            "Dosya çözümlenemedi.".into()
        } else {
            format!("Dosya çözümlenemedi: {detail}")
        });
    }
    let raw: Value = serde_json::from_slice(&output.stdout).map_err(|_| "Dosya bilgisi okunamadı.".to_string())?;
    let probe = parse_probe_output(&raw, meta.len());
    if probe.video_codec.is_none() && probe.audio.is_empty() {
        return Err("Bu dosyada oynatılabilir bir görüntü ya da ses izi bulunamadı.".into());
    }
    Ok(probe)
}

pub fn title_folder_for(folder_path: &str) -> String {
    let base = Path::new(folder_path).file_name().and_then(|n| n.to_str()).unwrap_or("");
    let lower = base.to_lowercase();
    let is_season_folder = lower.starts_with("season ")
        || lower.starts_with("sezon ")
        || (lower.starts_with('s') && lower[1..].chars().all(|c| c.is_ascii_digit()) && lower.len() > 1)
        || (lower.ends_with("sezon") || lower.ends_with("season")) && lower.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false);
    if is_season_folder {
        if let Some(parent) = Path::new(folder_path).parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
            if !parent.is_empty() {
                return parent.to_string();
            }
        }
    }
    base.to_string()
}
