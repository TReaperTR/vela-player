//! İsteğe bağlı çevrim içi duman testi: Cinemeta, TheIntroDB ve OpenSubtitles
//! (Stremio aynası) uçtan uca. `cargo run --example network_smoke` ile çalıştırılır.
//! İnternet gerektirir; normal test paketine dahil değildir.

use std::path::PathBuf;
use vela::core::metadata::{fetch_cinemeta_meta, resolve_intro_data, search_cinemeta};
use vela::core::models::*;
use vela::core::store::Store;
use vela::core::subtitles::{download_and_install_subtitle, search_subtitles};

fn main() -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("vela-net-smoke-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut store = Store::open(&dir);

    // 1) Cinemeta'da dizi ara ve eşleştir
    let results = search_cinemeta("Game of Thrones", "series")?;
    println!("Cinemeta arama: {} sonuç", results.len());
    let candidate = results.iter().find(|r| r.id == "tt0944947").ok_or("tt0944947 aramada yok")?;
    let meta = fetch_cinemeta_meta(&candidate.id, &candidate.media_type)?;
    println!("Eşleşme: {} ({}) · {} bölüm kaydı · puan {}", meta.name, meta.release_info.clone().unwrap_or_default(), meta.episodes.len(), meta.imdb_rating.clone().unwrap_or_default());
    if meta.poster.is_none() || meta.background.is_none() {
        return Err("Cinemeta afiş/arka plan alanları boş".into());
    }

    // 2) TheIntroDB intro/kapanış işaretleri
    let media = MediaFile {
        id: "smoke-got-s01e01".into(),
        file_path: dir.join("Game.of.Thrones.S01E01.mkv").to_string_lossy().to_string(),
        file_name: "Game.of.Thrones.S01E01.mkv".into(),
        folder_path: dir.to_string_lossy().to_string(),
        kind: MediaKind::Episode,
        parsed_title: "Game of Thrones".into(),
        season: Some(1),
        episode: Some(1),
        collection_id: "series:game-of-thrones".into(),
        probe: Some(MediaProbe { duration_ms: 3_600_000, ..Default::default() }),
        ..Default::default()
    };
    store.data.matches.insert("series:game-of-thrones".into(), meta.clone());
    store.data.files.push(media.clone());
    let intro = resolve_intro_data(&mut store, &media, Some(&meta), true);
    println!("Intro işaretleri: {:?} · hata: {:?}", intro.markers.iter().map(|m| (m.kind.clone(), m.start_ms / 1000, m.end_ms / 1000)).collect::<Vec<_>>(), intro.online_error);
    if intro.markers.is_empty() {
        println!("UYARI: TheIntroDB bu bölüm için işaret döndürmedi.");
    }

    // 3) OpenSubtitles (Stremio aynası) araması
    let response = search_subtitles(&store, &media, Some(&meta), Some(&["tr".into(), "en".into()]), false);
    println!("Altyazı araması: {} aday · sağlayıcılar: {:?} · notlar: {:?}", response.candidates.len(), response.providers, response.notices);
    for candidate in response.candidates.iter().take(3) {
        println!("  - [{}] {} · {}", candidate.language_label, candidate.title, candidate.provider);
    }
    let pick = response
        .candidates
        .iter()
        .find(|c| c.language == "tr" && c.provider == "stremio")
        .or_else(|| response.candidates.iter().find(|c| c.provider == "stremio"))
        .ok_or("İndirilebilir Stremio altyazı adayı yok")?;
    let loaded = {
        let mut store_mut = store.clone();
        download_and_install_subtitle(&mut store_mut, &dir, &media, pick)?
    };
    println!("İndirilen altyazı: {} · {} cue · biçim {}", loaded.label, loaded.cues.len(), loaded.format);
    if loaded.cues.is_empty() {
        return Err("İndirilen altyazıdan hiç cue ayrıştırılamadı".into());
    }
    println!("İlk cue: {:?}", loaded.cues[0]);
    let _ = std::fs::remove_dir_all(PathBuf::from(&dir));
    println!("ÇEVRİM İÇİ DUMAN TESTİ: PASS");
    Ok(())
}
