//! Cinemeta (Stremio kataloğu) ile yapım eşleştirme ve TheIntroDB ile intro/kapanış tespiti.

use crate::core::languages::language_label;
use crate::core::models::*;
use crate::core::store::Store;
use serde_json::Value;
use std::collections::HashMap;

const CINEMETA_BASE: &str = "https://v3-cinemeta.strem.io";
const INTRODB_BASE: &str = "https://api.theintrodb.org/v2/media";
const CACHE_TTL_MS: i64 = 24 * 60 * 60 * 1000;

fn get_json(url: &str, timeout_secs: u64) -> Result<Value, String> {
    let mut last_error = String::new();
    for attempt in 0..3 {
        let agent = crate::core::http::agent(timeout_secs);
        match agent.get(url).set("Accept", "application/json").call() {
            Ok(response) => {
                return response
                    .into_json::<Value>()
                    .map_err(|e| format!("Yanıt okunamadı: {e}"));
            }
            Err(ureq::Error::Status(404, _)) => return Err("404".into()),
            Err(ureq::Error::Status(code, _)) => {
                return Err(format!("Katalog servisi yanıt vermedi ({code})."));
            }
            Err(ureq::Error::Transport(error)) => {
                last_error = format!("Katalog servisine ulaşılamadı: {error}");
                if attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(300));
                }
            }
        }
    }
    Err(last_error)
}

fn percent_encode(text: &str) -> String {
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

fn upgrade_image(url: Option<&str>, kind: &str) -> Option<String> {
    let url = url?.trim();
    if url.is_empty() {
        return None;
    }
    let upgraded = match kind {
        "poster" => url.replace("/poster/small/", "/poster/large/"),
        "background" => url.replace("/background/medium/", "/background/large/"),
        _ => url.to_string(),
    };
    Some(upgraded)
}

pub fn normalize_cinemeta_meta(raw: &Value, media_type: &str) -> MetadataMatch {
    let mut episodes = HashMap::new();
    if media_type == "series" {
        if let Some(videos) = raw.get("videos").and_then(|v| v.as_array()) {
            for video in videos {
                let season = video.get("season").and_then(|v| v.as_i64()).unwrap_or(0);
                let number = video.get("number").or_else(|| video.get("episode")).and_then(|v| v.as_i64()).unwrap_or(0);
                if season <= 0 || number <= 0 {
                    continue;
                }
                let key = format!("{season}:{number}");
                episodes.entry(key).or_insert_with(|| EpisodeMeta {
                    name: video.get("name").and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
                    overview: video
                        .get("overview")
                        .and_then(|v| v.as_str())
                        .or_else(|| video.get("description").and_then(|v| v.as_str()))
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty()),
                    thumbnail: video.get("thumbnail").and_then(|v| v.as_str()).map(str::to_string),
                    released: video
                        .get("released")
                        .and_then(|v| v.as_str())
                        .or_else(|| video.get("firstAired").and_then(|v| v.as_str()))
                        .map(str::to_string),
                });
            }
        }
    }
    MetadataMatch {
        provider: "cinemeta".into(),
        id: raw.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        media_type: media_type.to_string(),
        name: raw.get("name").and_then(|v| v.as_str()).unwrap_or("Bilinmeyen Yapım").trim().to_string(),
        description: raw.get("description").and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        poster: upgrade_image(raw.get("poster").and_then(|v| v.as_str()), "poster"),
        background: upgrade_image(raw.get("background").and_then(|v| v.as_str()), "background"),
        logo: upgrade_image(raw.get("logo").and_then(|v| v.as_str()), "logo"),
        release_info: raw.get("releaseInfo").and_then(|v| v.as_str()).map(str::to_string),
        imdb_rating: raw.get("imdbRating").and_then(|v| v.as_str()).map(str::to_string),
        genres: raw
            .get("genres")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|g| g.as_str().map(str::to_string)).take(6).collect())
            .unwrap_or_default(),
        cast: raw
            .get("cast")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|g| g.as_str().map(str::to_string)).take(8).collect())
            .unwrap_or_default(),
        episodes,
    }
}

pub fn search_cinemeta(query: &str, media_type: &str) -> Result<Vec<MetadataSearchResult>, String> {
    let trimmed = query.trim();
    if trimmed.chars().count() < 2 {
        return Ok(Vec::new());
    }
    let kind = if media_type == "series" { "series" } else { "movie" };
    let url = format!("{CINEMETA_BASE}/catalog/{kind}/top/search={}.json", percent_encode(trimmed));
    let payload = get_json(&url, 15).map_err(|e| e.replace("Katalog servisine", "Cinemeta kataloğuna"))?;
    let mut results = Vec::new();
    for meta in payload.get("metas").and_then(|m| m.as_array()).cloned().unwrap_or_default() {
        let id = meta.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if !(id.starts_with("tt") && id.len() > 2 && id[2..].chars().all(|c| c.is_ascii_digit())) {
            continue;
        }
        results.push(MetadataSearchResult {
            id: id.to_string(),
            media_type: kind.to_string(),
            name: meta.get("name").and_then(|v| v.as_str()).unwrap_or("Bilinmeyen Yapım").trim().to_string(),
            release_info: meta.get("releaseInfo").and_then(|v| v.as_str()).map(str::to_string),
            poster: upgrade_image(meta.get("poster").and_then(|v| v.as_str()), "poster"),
            background: upgrade_image(meta.get("background").and_then(|v| v.as_str()), "background"),
            description: meta.get("description").and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        });
    }
    Ok(results)
}

pub fn fetch_cinemeta_meta(id: &str, media_type: &str) -> Result<MetadataMatch, String> {
    if !(id.starts_with("tt") && id.len() > 2 && id[2..].chars().all(|c| c.is_ascii_digit())) {
        return Err("Geçersiz yapım kimliği.".into());
    }
    let kind = if media_type == "series" { "series" } else { "movie" };
    let url = format!("{CINEMETA_BASE}/meta/{kind}/{id}.json");
    let payload = get_json(&url, 15).map_err(|e| if e == "404" { "Yapım bilgisi katalogda bulunamadı.".to_string() } else { e })?;
    let meta = payload.get("meta").ok_or_else(|| "Yapım bilgisi katalogda bulunamadı.".to_string())?;
    if meta.get("id").and_then(|v| v.as_str()) != Some(id) {
        return Err("Yapım bilgisi katalogda bulunamadı.".into());
    }
    Ok(normalize_cinemeta_meta(meta, kind))
}

// ---------- Intro / Kapanış ----------

pub fn markers_from_chapters(media_file: &MediaFile) -> Vec<SkipMarker> {
    let Some(probe) = media_file.probe.as_ref() else { return Vec::new() };
    let duration = probe.duration_ms;
    let mut markers = Vec::new();
    for chapter in &probe.chapters {
        if chapter.kind != "intro" && chapter.kind != "credits" {
            continue;
        }
        let kind = if chapter.kind == "credits" { "credits" } else { "intro" };
        let end = if chapter.end_ms > chapter.start_ms {
            if duration > 0 { chapter.end_ms.min(duration) } else { chapter.end_ms }
        } else {
            duration
        };
        if end > chapter.start_ms + 500 {
            markers.push(SkipMarker {
                kind: kind.into(),
                start_ms: chapter.start_ms,
                end_ms: end,
                label: if kind == "credits" { "Kapanış" } else { "İntro" }.into(),
                source: "chapters".into(),
            });
        }
    }
    markers
}

pub fn fetch_theintrodb_markers(imdb_id: &str, media_type: &str, season: Option<u32>, episode: Option<u32>, duration_ms: i64) -> Result<Vec<SkipMarker>, String> {
    if !(imdb_id.starts_with("tt") && imdb_id[2..].chars().all(|c| c.is_ascii_digit())) {
        return Ok(Vec::new());
    }
    let mut url = format!("{INTRODB_BASE}?imdb_id={imdb_id}");
    if media_type == "series" {
        match (season, episode) {
            (Some(s), Some(e)) => url.push_str(&format!("&season={s}&episode={e}")),
            _ => return Ok(Vec::new()),
        }
    }
    let payload = match get_json(&url, 9) {
        Ok(value) => value,
        Err(error) if error == "404" => return Ok(Vec::new()),
        Err(error) => return Err(format!("Intro verisi alınamadı: {error}").replace("Katalog servisine", "TheIntroDB'ye")),
    };
    let mut markers = Vec::new();
    for entry in payload.get("intro").and_then(|v| v.as_array()).cloned().unwrap_or_default() {
        let start = entry.get("start_ms").and_then(|v| v.as_f64());
        let end = entry.get("end_ms").and_then(|v| v.as_f64());
        if let (Some(start), Some(end)) = (start, end) {
            if start >= 0.0 && end > start + 500.0 {
                let capped = if duration_ms > 0 { end.min(duration_ms as f64) } else { end };
                if capped > start + 500.0 {
                    markers.push(SkipMarker { kind: "intro".into(), start_ms: start.round() as i64, end_ms: capped.round() as i64, label: "İntro".into(), source: "theintrodb".into() });
                }
            }
        }
    }
    for entry in payload.get("credits").and_then(|v| v.as_array()).cloned().unwrap_or_default() {
        let Some(start) = entry.get("start_ms").and_then(|v| v.as_f64()) else { continue };
        if start < 0.0 {
            continue;
        }
        let raw_end = entry.get("end_ms").and_then(|v| v.as_f64()).unwrap_or(duration_ms as f64);
        let end = if raw_end > start { raw_end } else { duration_ms as f64 };
        let capped = if duration_ms > 0 { end.min(duration_ms as f64) } else { end };
        if capped > start + 500.0 {
            markers.push(SkipMarker { kind: "credits".into(), start_ms: start.round() as i64, end_ms: capped.round() as i64, label: "Kapanış".into(), source: "theintrodb".into() });
        }
    }
    Ok(markers)
}

pub fn merge_markers(chapter_markers: Vec<SkipMarker>, online_markers: Vec<SkipMarker>) -> Vec<SkipMarker> {
    let online_kinds: Vec<String> = online_markers.iter().map(|m| m.kind.clone()).collect();
    let mut merged: Vec<SkipMarker> = online_markers;
    for marker in chapter_markers {
        if !online_kinds.iter().any(|kind| kind == &marker.kind) {
            merged.push(marker);
        }
    }
    merged.sort_by_key(|m| m.start_ms);
    merged
}

fn intro_cache_key(media_file: &MediaFile, matched: Option<&MetadataMatch>) -> String {
    match matched {
        Some(m) => {
            if media_file.kind == MediaKind::Episode {
                format!("{}:{}:{}:{}", media_file.id, m.id, media_file.season.unwrap_or(0), media_file.episode.unwrap_or(0))
            } else {
                format!("{}:{}:movie", media_file.id, m.id)
            }
        }
        None => format!("{}:none", media_file.id),
    }
}

/// İntro verisini çözer fakat kayıt defterine DOKUNMAZ. Arka plan görevlerinin
/// bayat bir kopyayla diski ezmemesi için ağ isteği burada yapılır; önbelleğe
/// yazma işi çağıranın canlı kayıt defterinde (arayüz iş parçacığında) yapılır.
pub struct IntroResolution {
    pub data: IntroData,
    pub cache_entry: Option<CachedIntro>,
}

pub fn resolve_intro_data_detached(store: &Store, media_file: &MediaFile, matched: Option<&MetadataMatch>, force: bool) -> IntroResolution {
    let chapters = markers_from_chapters(media_file);
    let can_online = matched
        .map(|m| m.provider == "cinemeta" && m.id.starts_with("tt") && (m.media_type == "movie" || (media_file.kind == MediaKind::Episode && media_file.season.is_some() && media_file.episode.is_some())))
        .unwrap_or(false);
    if !can_online {
        return IntroResolution { data: IntroData { markers: chapters, online_error: None }, cache_entry: None };
    }
    let m = matched.expect("checked above");
    let key = intro_cache_key(media_file, Some(m));
    let now = unix_now();
    if !force {
        if let Some(cached) = store.data.intro_cache.get(&key) {
            if now - cached.fetched_at < CACHE_TTL_MS {
                let online: Vec<SkipMarker> = cached.markers.iter().filter(|x| x.source == "theintrodb").cloned().collect();
                return IntroResolution { data: IntroData { markers: merge_markers(chapters, online), online_error: None }, cache_entry: None };
            }
        }
    }
    let duration = media_file.probe.as_ref().map(|p| p.duration_ms).unwrap_or(0);
    match fetch_theintrodb_markers(&m.id, &m.media_type, media_file.season, media_file.episode, duration) {
        Ok(online) => {
            let entry = CachedIntro { key, markers: online.clone(), fetched_at: now };
            IntroResolution { data: IntroData { markers: merge_markers(chapters, online), online_error: None }, cache_entry: Some(entry) }
        }
        Err(error) => IntroResolution {
            data: IntroData { markers: merge_markers(chapters, Vec::new()), online_error: Some(error) },
            cache_entry: None,
        },
    }
}

/// İntro verisini çözer ve başarılı çevrim içi yanıtı önbelleğe yazar.
pub fn resolve_intro_data(store: &mut Store, media_file: &MediaFile, matched: Option<&MetadataMatch>, force: bool) -> IntroData {
    let resolution = resolve_intro_data_detached(store, media_file, matched, force);
    if let Some(entry) = resolution.cache_entry {
        store.data.intro_cache.insert(entry.key.clone(), entry);
        store.save();
    }
    resolution.data
}

/// Altyazı aramasında tarayıcıda gösterilecek kısa etiket.
pub fn match_language_desc(code: &str) -> String {
    language_label(code)
}
