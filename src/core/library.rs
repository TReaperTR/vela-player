//! Kütüphane: klasör tarama, örnek koleksiyon, yapım/bölüm görünümleri.

use crate::core::filename::{
    clean_title, format_episode_code, media_id_for_path, parse_media_file_name, truncate_at_release_tag, is_media_extension,
};
use crate::core::models::*;
use crate::core::probe::{probe_media_file, title_folder_for};
use crate::core::store::Store;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

const IGNORED_DIRS: &[&str] = &[
    "node_modules", "$recycle.bin", "system volume information", "windows", "program files",
    "program files (x86)", "@eadir", "#recycle", ".git", "recycler",
];
const MIN_FOLDER_FILE_BYTES: u64 = 256 * 1024;
const MAX_SCAN_DEPTH: usize = 8;
const ACCENTS: &[(u32, u32)] = &[
    (0xB8FF5A, 0x0E5E52),
    (0xFFB86B, 0x7A2E1D),
    (0x8FD3FF, 0x163C78),
    (0xE7A8FF, 0x4A1B68),
    (0xFF8E9E, 0x6E1F36),
    (0xFFE680, 0x6A5212),
];

pub fn parse_media_path(file_path: &Path) -> MediaFile {
    let absolute = fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    let file_name = absolute.file_name().and_then(|n| n.to_str()).unwrap_or("video").to_string();
    let folder_path = absolute.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let folder_title = clean_title(&truncate_at_release_tag(&title_folder_for(&folder_path)));
    let parsed = parse_media_file_name(&file_name, if folder_title.is_empty() { None } else { Some(&folder_title) });
    let size_bytes = fs::metadata(&absolute).map(|m| m.len()).unwrap_or(0);
    MediaFile {
        id: media_id_for_path(&absolute.to_string_lossy()),
        file_path: absolute.to_string_lossy().to_string(),
        file_name,
        folder_path,
        size_bytes,
        added_at: unix_now(),
        kind: parsed.kind,
        parsed_title: parsed.title,
        season: parsed.season,
        episode: parsed.episode,
        year: parsed.year,
        collection_id: parsed.collection_id,
        probe: None,
        probe_error: None,
        demo: false,
    }
}

pub fn collect_video_files(paths: &[String], errors: &mut Vec<String>) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    fn walk(dir: &Path, depth: usize, found: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>, errors: &mut Vec<String>) {
        if depth > MAX_SCAN_DEPTH {
            return;
        }
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => {
                errors.push(format!("Klasör okunamadı: {} ({error})", dir.display()));
                return;
            }
        };
        let mut items: Vec<_> = entries.filter_map(|e| e.ok()).collect();
        items.sort_by(|a, b| a.file_name().to_string_lossy().to_lowercase().cmp(&b.file_name().to_string_lossy().to_lowercase()));
        for entry in items {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let Ok(file_type) = entry.file_type() else { continue };
            if file_type.is_symlink() {
                continue;
            }
            let full = entry.path();
            if file_type.is_dir() {
                if IGNORED_DIRS.contains(&name.to_lowercase().as_str()) {
                    continue;
                }
                walk(&full, depth + 1, found, seen, errors);
            } else if file_type.is_file() && is_media_extension(&name) {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                if size < MIN_FOLDER_FILE_BYTES {
                    continue;
                }
                let canonical = fs::canonicalize(&full).unwrap_or(full);
                if seen.insert(canonical.clone()) {
                    found.push(canonical);
                }
            }
        }
    }

    for raw in paths {
        if raw.trim().is_empty() {
            continue;
        }
        let path = PathBuf::from(raw);
        let Ok(meta) = fs::metadata(&path) else {
            errors.push(format!("Bulunamadı: {raw}"));
            continue;
        };
        if meta.is_dir() {
            walk(&path, 0, &mut found, &mut seen, errors);
        } else if meta.is_file() && is_media_extension(raw) {
            let canonical = fs::canonicalize(&path).unwrap_or(path);
            if seen.insert(canonical.clone()) {
                found.push(canonical);
            }
        } else {
            errors.push(format!("Desteklenmeyen dosya: {raw}"));
        }
    }
    found
}

#[derive(Default)]
pub struct ScanOutcome {
    pub files: Vec<MediaFile>,
    pub added: usize,
    pub updated: usize,
    pub skipped: usize,
    pub errors: Vec<String>,
}

pub fn scan_media_paths(paths: &[String], existing: &[MediaFile], ffprobe_path: &str) -> ScanOutcome {
    let mut outcome = ScanOutcome::default();
    let collected = collect_video_files(paths, &mut outcome.errors);
    let by_id: HashMap<&str, &MediaFile> = existing.iter().map(|f| (f.id.as_str(), f)).collect();
    let now = unix_now();
    for (index, path) in collected.iter().enumerate() {
        let base = parse_media_path(path);
        if let Some(prev) = by_id.get(base.id.as_str()) {
            if prev.probe.is_some() && prev.size_bytes == base.size_bytes && prev.probe_error.is_none() {
                outcome.skipped += 1;
                continue;
            }
        }
        let mut entry = base.clone();
        let previous_added = by_id.get(entry.id.as_str()).map(|p| p.added_at);
        entry.added_at = previous_added.unwrap_or(now + index as i64);
        match probe_media_file(&entry.file_path, ffprobe_path) {
            Ok(probe) => {
                entry.size_bytes = probe.size_bytes;
                entry.probe = Some(probe);
            }
            Err(error) => {
                entry.probe_error = Some(error.clone());
                outcome.errors.push(format!("{}: {error}", entry.file_name));
            }
        }
        if previous_added.is_some() {
            outcome.updated += 1;
        } else {
            outcome.added += 1;
        }
        outcome.files.push(entry);
    }
    outcome
}

pub fn merge_files(existing: &mut Vec<MediaFile>, incoming: Vec<MediaFile>) {
    for file in incoming {
        if let Some(slot) = existing.iter_mut().find(|f| f.id == file.id) {
            *slot = file;
        } else {
            existing.push(file);
        }
    }
}

pub fn add_paths_to_store(store: &mut Store, paths: Vec<String>, ffprobe_path: &str) -> ScanOutcome {
    for raw in &paths {
        let path = PathBuf::from(raw);
        if path.is_dir() {
            let resolved = fs::canonicalize(&path).unwrap_or(path).to_string_lossy().to_string();
            if !store.data.folders.contains(&resolved) {
                store.data.folders.push(resolved);
            }
        }
    }
    let outcome = scan_media_paths(&paths, &store.data.files, ffprobe_path);
    // Önceki kütüphanedeki dosyalar korunur, tarananlar eklenir/güncellenir.
    let mut merged = store.data.files.clone();
    merge_files(&mut merged, outcome.files.clone());
    store.data.files = merged;
    store.save();
    outcome
}

pub fn prune_missing(store: &mut Store) -> usize {
    let before = store.data.files.len();
    store.data.files.retain(|f| Path::new(&f.file_path).exists());
    let live_ids: HashSet<String> = store.data.files.iter().map(|f| f.id.clone()).collect();
    for id in live_ids.clone() {
        let _ = id;
    }
    store.data.progress.retain(|id, _| live_ids.contains(id));
    store.data.installed_subtitles.retain(|id, _| live_ids.contains(id));
    let collections: HashSet<String> = store.data.files.iter().map(|f| f.collection_id.clone()).collect();
    store.data.matches.retain(|id, _| collections.contains(id));
    before.saturating_sub(store.data.files.len())
}

pub fn remove_file_from_store(store: &mut Store, media_id: &str) {
    let Some(target) = store.data.files.iter().find(|f| f.id == media_id).cloned() else { return };
    store.data.files.retain(|f| f.id != media_id);
    store.data.progress.remove(media_id);
    store.data.installed_subtitles.remove(media_id);
    if !store.data.files.iter().any(|f| f.collection_id == target.collection_id) {
        store.data.matches.remove(&target.collection_id);
    }
    store.save();
}

pub fn remove_collection_from_store(store: &mut Store, collection_id: &str) {
    let removed: Vec<MediaFile> = store.data.files.iter().filter(|f| f.collection_id == collection_id).cloned().collect();
    store.data.files.retain(|f| f.collection_id != collection_id);
    for file in removed {
        store.data.progress.remove(&file.id);
        store.data.installed_subtitles.remove(&file.id);
    }
    store.data.matches.remove(collection_id);
    store.save();
}

// ---------- Örnek koleksiyon ----------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DemoFileEntry {
    relative_path: String,
    collection_id: String,
    parsed_title: String,
    kind: MediaKind,
    season: Option<u32>,
    episode: Option<u32>,
    year: Option<u32>,
}

#[derive(Deserialize)]
struct DemoManifest {
    matches: HashMap<String, MetadataMatch>,
    files: Vec<DemoFileEntry>,
}

pub fn seed_demo(store: &mut Store, demo_dir: &Path, ffprobe_path: &str, force: bool) -> usize {
    let manifest_path = demo_dir.join("manifest.json");
    let Ok(text) = fs::read_to_string(&manifest_path) else { return 0 };
    let Ok(manifest) = serde_json::from_str::<DemoManifest>(&text) else { return 0 };
    let mut added = 0;
    let base_time: i64 = 1_700_000_000_000;
    for (index, entry) in manifest.files.iter().enumerate() {
        let file_path = demo_dir.join(&entry.relative_path);
        let Ok(canonical) = fs::canonicalize(&file_path) else { continue };
        let path_str = canonical.to_string_lossy().to_string();
        let id = media_id_for_path(&path_str);
        if !force && store.data.files.iter().any(|f| f.id == id) {
            continue;
        }
        let size_bytes = fs::metadata(&canonical).map(|m| m.len()).unwrap_or(0);
        let mut file = MediaFile {
            id,
            file_path: path_str.clone(),
            file_name: canonical.file_name().and_then(|n| n.to_str()).unwrap_or("demo.mkv").to_string(),
            folder_path: canonical.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            size_bytes,
            added_at: base_time + index as i64 * 60_000,
            kind: entry.kind.clone(),
            parsed_title: entry.parsed_title.clone(),
            season: entry.season,
            episode: entry.episode,
            year: entry.year,
            collection_id: entry.collection_id.clone(),
            probe: None,
            probe_error: None,
            demo: true,
        };
        match probe_media_file(&path_str, ffprobe_path) {
            Ok(probe) => file.probe = Some(probe),
            Err(error) => file.probe_error = Some(error),
        }
        merge_files(&mut store.data.files, vec![file]);
        added += 1;
    }
    for (key, value) in manifest.matches {
        store.data.matches.insert(key, value);
    }
    store.data.demo_seeded = true;
    store.save();
    added
}

// ---------- Görünüm modeli ----------

pub fn episode_key(season: Option<u32>, episode: Option<u32>) -> String {
    format!("{}:{}", season.unwrap_or(0), episode.unwrap_or(0))
}

pub fn build_collections(data: &StoreData) -> Vec<CollectionView> {
    let mut grouped: HashMap<&str, Vec<&MediaFile>> = HashMap::new();
    for file in &data.files {
        grouped.entry(file.collection_id.as_str()).or_default().push(file);
    }
    let mut collections = Vec::new();
    for (id, mut files) in grouped {
        files.sort_by(|a, b| {
            if a.kind == MediaKind::Episode && b.kind == MediaKind::Episode {
                let s = a.season.unwrap_or(0).cmp(&b.season.unwrap_or(0));
                if s != std::cmp::Ordering::Equal {
                    return s;
                }
                let e = a.episode.unwrap_or(0).cmp(&b.episode.unwrap_or(0));
                if e != std::cmp::Ordering::Equal {
                    return e;
                }
            }
            a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase())
        });
        let owned: Vec<MediaFile> = files.into_iter().cloned().collect();
        let matched = data.matches.get(id);
        let has_episodes = owned.iter().any(|f| f.kind == MediaKind::Episode);
        let is_series = match matched {
            Some(m) => m.media_type == "series",
            None => has_episodes,
        };
        let first = &owned[0];
        let accent = ACCENTS[hash_id(id) % ACCENTS.len()];
        let episodes: Vec<EpisodeView> = owned
            .iter()
            .enumerate()
            .map(|(i, file)| {
                let meta = if is_series {
                    matched.and_then(|m| m.episodes.get(&episode_key(file.season, file.episode)))
                } else {
                    None
                };
                let code = if is_series { format_episode_code(file.season, file.episode) } else { "Film".into() };
                let title = meta
                    .and_then(|m| m.name.clone())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| {
                        if is_series {
                            format!("{}. Sezon {} {} Bölüm", file.season.unwrap_or(1), file.season.unwrap_or(1), file.episode.unwrap_or((i + 1) as u32))
                        } else {
                            file.parsed_title.clone()
                        }
                    });
                EpisodeView {
                    file: file.clone(),
                    code,
                    label: if is_series { format!("B{:02}", file.episode.unwrap_or((i + 1) as u32)) } else { "Film".into() },
                    title,
                    overview: meta.and_then(|m| m.overview.clone()),
                    thumbnail: meta.and_then(|m| m.thumbnail.clone()),
                }
            })
            .collect();
        let year = matched
            .and_then(|m| year_from_release(m.release_info.as_deref()))
            .or_else(|| first.year.map(|y| y.to_string()));
        let added_at = owned.iter().map(|f| f.added_at).min().unwrap_or(0);
        collections.push(CollectionView {
            id: id.to_string(),
            kind: if is_series { MediaKind::Episode } else { MediaKind::Movie },
            title: matched.map(|m| m.name.clone()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| first.parsed_title.clone()),
            description: matched.and_then(|m| m.description.clone()),
            year,
            release_info: matched.and_then(|m| m.release_info.clone()),
            rating: matched.and_then(|m| m.imdb_rating.clone()),
            genres: matched.map(|m| m.genres.clone()).unwrap_or_default(),
            poster: matched.and_then(|m| m.poster.clone()),
            background: matched.and_then(|m| m.background.clone()),
            cast: matched.map(|m| m.cast.clone()).unwrap_or_default(),
            files: owned,
            episodes,
            matched: matched.is_some(),
            demo: files_demo(&data.files, id),
            added_at,
            accent,
        });
    }
    collections.sort_by(|a, b| {
        b.demo.cmp(&a.demo).then_with(|| b.added_at.cmp(&a.added_at)).then_with(|| a.title.cmp(&b.title))
    });
    collections
}

fn files_demo(files: &[MediaFile], collection_id: &str) -> bool {
    let mut any = false;
    for file in files.iter().filter(|f| f.collection_id == collection_id) {
        any = true;
        if !file.demo {
            return false;
        }
    }
    any
}

fn hash_id(id: &str) -> usize {
    let mut hash: u32 = 0;
    for b in id.bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(b as u32);
    }
    hash as usize
}

fn year_from_release(release: Option<&str>) -> Option<String> {
    let text = release?;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        let w = &text[i..i + 4];
        if w.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(y) = w.parse::<u32>() {
                if (1900..=2099).contains(&y) {
                    return Some(y.to_string());
                }
            }
        }
        let ch = text[i..].chars().next()?;
        i += ch.len_utf8();
    }
    None
}

pub fn progress_percent(progress: Option<&WatchProgress>, duration_ms: i64) -> f32 {
    let Some(p) = progress else { return 0.0 };
    let duration = if p.duration_ms > 0 { p.duration_ms } else { duration_ms };
    if duration <= 0 {
        return 0.0;
    }
    ((p.position_ms as f32 / duration as f32) * 100.0).clamp(0.0, 100.0)
}

pub fn is_in_progress(progress: Option<&WatchProgress>, duration_ms: i64) -> bool {
    let Some(p) = progress else { return false };
    if p.finished || p.position_ms < 1500 {
        return false;
    }
    let duration = if p.duration_ms > 0 { p.duration_ms } else { duration_ms };
    if duration > 0 && (p.position_ms as f32 / duration as f32) >= 0.965 {
        return false;
    }
    true
}

pub fn build_continue(data: &StoreData, collections: &[CollectionView]) -> Vec<ContinueEntry> {
    let mut entries = Vec::new();
    for collection in collections {
        for episode in &collection.episodes {
            let duration = episode.file.probe.as_ref().map(|p| p.duration_ms).unwrap_or(0);
            let progress = data.progress.get(&episode.file.id);
            if !is_in_progress(progress, duration) {
                continue;
            }
            let p = progress.unwrap();
            entries.push(ContinueEntry {
                collection_id: collection.id.clone(),
                collection_title: collection.title.clone(),
                file_id: episode.file.id.clone(),
                episode_code: episode.code.clone(),
                episode_title: episode.title.clone(),
                background: collection.background.clone(),
                poster: episode.thumbnail.clone().or_else(|| collection.poster.clone()),
                position_ms: p.position_ms,
                duration_ms: if p.duration_ms > 0 { p.duration_ms } else { duration },
                percent: progress_percent(Some(p), duration),
                updated_at: p.updated_at,
            });
        }
    }
    entries.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    entries
}

pub fn next_episode<'a>(collection: &'a CollectionView, file_id: &str) -> Option<&'a EpisodeView> {
    let index = collection.episodes.iter().position(|e| e.file.id == file_id)?;
    collection.episodes.get(index + 1)
}

pub fn previous_episode<'a>(collection: &'a CollectionView, file_id: &str) -> Option<&'a EpisodeView> {
    let index = collection.episodes.iter().position(|e| e.file.id == file_id)?;
    if index == 0 {
        None
    } else {
        collection.episodes.get(index - 1)
    }
}

/// Koleksiyonun ilk bölümü (Film ise filmin kendisi).
pub fn first_episode<'a>(collection: &'a CollectionView) -> Option<&'a EpisodeView> {
    collection.episodes.first()
}

pub fn search_collections<'a>(collections: &'a [CollectionView], query: &str) -> Vec<&'a CollectionView> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return collections.iter().collect();
    }
    collections
        .iter()
        .filter(|c| {
            let mut hay = format!("{} {} {} {}", c.title, c.description.clone().unwrap_or_default(), c.year.clone().unwrap_or_default(), c.genres.join(" "));
            for ep in &c.episodes {
                hay.push(' ');
                hay.push_str(&ep.code);
                hay.push(' ');
                hay.push_str(&ep.title);
                hay.push(' ');
                hay.push_str(&ep.file.file_name);
            }
            hay.to_lowercase().contains(&needle)
        })
        .collect()
}

pub fn art_key_for(url: &str) -> String {
    if let Some(name) = url.strip_prefix("local:") {
        let png = if name.to_lowercase().ends_with(".svg") {
            format!("{}.png", &name[..name.len() - 4])
        } else {
            name.to_string()
        };
        format!("demo/art/{png}")
    } else {
        url.to_string()
    }
}

pub fn title_initial(title: &str) -> String {
    title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "V".into())
}

pub fn demo_dir() -> PathBuf {
    crate::core::store::resources_dir().join("demo")
}
