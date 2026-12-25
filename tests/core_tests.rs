use serde_json::json;
use std::fs;
use std::path::PathBuf;
use vela::core::filename::*;
use vela::core::languages::*;
use vela::core::library::*;
use vela::core::metadata::*;
use vela::core::models::*;
use vela::core::probe::*;
use vela::core::store::*;
use vela::core::subtitle_styles::*;
use vela::core::subtitles::*;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vela-test-{tag}-{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn demo_file(file_name: &str) -> MediaFile {
    MediaFile {
        id: "f1".into(),
        file_path: format!("C:/media/{file_name}"),
        file_name: file_name.into(),
        folder_path: "C:/media".into(),
        size_bytes: 10_000_000,
        added_at: 1,
        kind: MediaKind::Movie,
        parsed_title: "Test".into(),
        collection_id: "movie:test".into(),
        ..Default::default()
    }
}

#[test]
fn parses_common_episode_and_movie_names() {
    let p = parse_media_file_name("Game.of.Thrones.S01E01.1080p.BluRay.x264-Group.mkv", None);
    assert_eq!(p.kind, MediaKind::Episode);
    assert_eq!(p.title, "Game of Thrones");
    assert_eq!((p.season, p.episode), (Some(1), Some(1)));
    assert_eq!(p.collection_id, "series:game-of-thrones");

    let p = parse_media_file_name("Aurora_Protokolu_S01E02_1080p.mkv", None);
    assert_eq!(p.title, "Aurora Protokolu");
    assert_eq!((p.season, p.episode), (Some(1), Some(2)));

    let p = parse_media_file_name("Inception.2010.1080p.BluRay.x264.mkv", None);
    assert_eq!(p.kind, MediaKind::Movie);
    assert_eq!(p.title, "Inception");
    assert_eq!(p.year, Some(2010));
    assert_eq!(p.collection_id, "movie:inception-2010");

    let p = parse_media_file_name("Blade.Runner.2049.2017.1080p.mkv", None);
    assert_eq!(p.title, "Blade Runner 2049");
    assert_eq!(p.year, Some(2017));

    let p = parse_media_file_name("S01E03.mkv", Some("Dark"));
    assert_eq!(p.title, "Dark");
    assert_eq!((p.season, p.episode), (Some(1), Some(3)));

    let p = parse_media_file_name("Show.Name.1x04.HDTV.mkv", None);
    assert_eq!(p.title, "Show Name");
    assert_eq!((p.season, p.episode), (Some(1), Some(4)));

    let p = parse_media_file_name("Karanlik 2. Sezon 3. Bolum.mkv", None);
    assert_eq!(p.title, "Karanlik");
    assert_eq!((p.season, p.episode), (Some(2), Some(3)));

    let p = parse_media_file_name("1920x1080.Test.Film.mp4", None);
    assert_eq!(p.kind, MediaKind::Movie);
    assert_eq!(p.year, None);
}

#[test]
fn turkish_titles_are_slugified_cleanly() {
    assert_eq!(slugify_title("Aurora Protokolü"), "aurora-protokolu");
    assert_eq!(slugify_title("Gece Yarısı Hattı"), "gece-yarisi-hatti");
    assert_eq!(slugify_title("ÇÖĞŞÜİ"), "cogsui");
    assert_eq!(slugify_title("!!!"), "bilinmeyen");
}

#[test]
fn formats_clock_bytes_and_resolution() {
    assert_eq!(format_clock(0, false), "0:00");
    assert_eq!(format_clock(65_000, false), "1:05");
    assert_eq!(format_clock(3_725_000, false), "1:02:05");
    assert_eq!(format_clock(-5, true), "0:00:00");
    assert_eq!(format_bytes(1_073_741_824), "1,00 GB");
    assert_eq!(format_resolution(Some(3840), Some(2160)), "4K · 3840×2160");
    assert_eq!(format_episode_code(Some(1), Some(7)), "S01 · B07");
    assert_eq!(channel_label(6, None), "5.1");
    assert_eq!(codec_label("hevc"), "HEVC / H.265");
}

#[test]
fn language_aliases_and_suffix_detection() {
    assert_eq!(normalize_language_code("eng"), "en");
    assert_eq!(normalize_language_code("TUR"), "tr");
    assert_eq!(normalize_language_code("tr-TR"), "tr");
    assert_eq!(normalize_language_code(""), "und");
    assert_eq!(language_label("ger"), "Almanca");
    assert_eq!(language_label("und"), "Bilinmeyen dil");
    let (code, forced, sdh) = detect_language_tokens(&["", "tr", "forced"]);
    assert_eq!((code.as_str(), forced, sdh), ("tr", true, false));
    let (code, forced, sdh) = detect_language_tokens(&["english", "sdh"]);
    assert_eq!((code.as_str(), forced, sdh), ("en", false, true));
}

#[test]
fn parses_srt_with_bom_crlf_and_markup() {
    let content = "\u{feff}1\r\n00:00:01,000 --> 00:00:03,500\r\n<i>Merhaba</i> dünya\r\nikinci satır\r\n\r\n2\r\n00:00:04,000 --> 00:00:05,250\r\n<b>Kalın</b> &amp; net\r\n";
    let (format, cues) = parse_subtitles(content, "movie.srt");
    assert_eq!(format, "srt");
    assert_eq!(cues.len(), 2);
    assert_eq!(cues[0].start_ms, 1000);
    assert_eq!(cues[0].end_ms, 3500);
    assert_eq!(cues[0].text, "Merhaba dünya\nikinci satır");
    assert_eq!(cues[1].text, "Kalın & net");
}

#[test]
fn parses_webvtt_with_notes_settings_and_short_timestamps() {
    let content = "WEBVTT\n\nNOTE bu bir yorum\ngöz ardı edilir\n\nSTYLE\n::cue { color: red }\n\ncue-1\n00:01.500 --> 00:03.000 align:middle line:90%\n<v Anlatıcı>Kısa format</v>\n\n00:00:04.000 --> 00:00:06.000\nİkinci <c.yellow>satır</c>\n";
    let (format, cues) = parse_subtitles(content, "x.vtt");
    assert_eq!(format, "vtt");
    assert_eq!(cues.len(), 2);
    assert_eq!((cues[0].start_ms, cues[0].end_ms), (1500, 3000));
    assert_eq!(cues[0].text, "Kısa format");
    assert_eq!(cues[1].text, "İkinci satır");
}

#[test]
fn parses_ass_dialogue_with_commas_and_override_tags() {
    let content = r#"[Script Info]
Title: Test
[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:01.50,0:00:04.25,Default,,0,0,0,,{\i1}Merhaba, dünya{\i0}\Nİkinci satır
Comment: 0,0:00:05.00,0:00:06.00,Default,,0,0,0,,Yorum
Dialogue: 0,0:00:07.00,0:00:08.10,Default,,0,0,0,,Satır bir, virgül, virgül
"#;
    let (format, cues) = parse_subtitles(content, "x.ass");
    assert_eq!(format, "ass");
    assert_eq!(cues.len(), 2);
    assert_eq!((cues[0].start_ms, cues[0].end_ms), (1500, 4250));
    assert_eq!(cues[0].text, "Merhaba, dünya\nİkinci satır");
    assert_eq!(cues[1].text, "Satır bir, virgül, virgül");
}

#[test]
fn subtitle_delay_shifts_cues_earlier_and_later() {
    let cues = vec![SubtitleCue { start_ms: 1000, end_ms: 3000, text: "a".into() }];
    assert!(active_cue_at(&cues, 500, 0).is_none());
    assert!(active_cue_at(&cues, 1500, 0).is_some());
    // +5 sn gecikme: 6.000–8.000 arasında görünür, 1,5 sn'de görünmez.
    assert!(active_cue_at(&cues, 1500, 5000).is_none());
    assert!(active_cue_at(&cues, 5200, 5000).is_none());
    assert!(active_cue_at(&cues, 6200, 5000).is_some());
    assert!(active_cue_at(&cues, 8100, 5000).is_none());
    // −1,5 sn erken: 0–1.500 arasında görünür.
    assert!(active_cue_at(&cues, 500, -1500).is_some());
    assert!(active_cue_at(&cues, 1600, -1500).is_none());
}

#[test]
fn decodes_utf16_and_windows_1254_subtitles() {
    let sample = "1\r\n00:00:01,000 --> 00:00:02,000\r\nTürkçe altyazı: ğüşiöç\r\n";
    let mut utf16 = vec![0xFF, 0xFE];
    for unit in sample.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    let decoded = decode_subtitle_bytes(&utf16);
    assert!(decoded.contains("Türkçe altyazı: ğüşiöç"));

    let (encoded, _, _) = encoding_rs::WINDOWS_1254.encode(sample);
    let decoded = decode_subtitle_bytes(&encoded);
    assert!(decoded.contains("Türkçe altyazı: ğüşiöç"));
}

#[test]
fn probe_json_is_classified() {
    let raw = json!({
        "format": { "duration": "5400.5", "size": "75161927680", "bit_rate": "111400000", "format_name": "matroska,webm" },
        "streams": [
            { "index": 0, "codec_type": "video", "codec_name": "hevc", "width": 3840, "height": 2160, "pix_fmt": "yuv420p10le", "avg_frame_rate": "24000/1001" },
            { "index": 1, "codec_type": "audio", "codec_name": "truehd", "channels": 8, "channel_layout": "7.1", "tags": { "language": "tur", "title": "Türkçe Atmos" }, "disposition": { "default": 1 } },
            { "index": 2, "codec_type": "audio", "codec_name": "ac3", "channels": 6, "tags": { "language": "eng" }, "disposition": { "default": 0 } },
            { "index": 3, "codec_type": "subtitle", "codec_name": "subrip", "tags": { "language": "tur" }, "disposition": { "default": 1 } },
            { "index": 4, "codec_type": "subtitle", "codec_name": "hdmv_pgs_subtitle", "tags": { "language": "eng" } }
        ],
        "chapters": [
            { "start_time": "0", "end_time": "62", "tags": { "title": "Bölüm 1" } },
            { "start_time": "62", "end_time": "90", "tags": { "title": "Intro" } },
            { "start_time": "90", "end_time": "5200", "tags": { "title": "Hikâye" } },
            { "start_time": "5200", "end_time": "5400.5", "tags": { "title": "Kapanış" } }
        ]
    });
    let probe = parse_probe_output(&raw, 0);
    assert_eq!(probe.width, Some(3840));
    assert_eq!(probe.video_codec.as_deref(), Some("hevc"));
    assert_eq!(probe.video_stream_index, Some(0));
    assert_eq!(probe.duration_ms, 5_400_500);
    assert_eq!(probe.size_bytes, 75_161_927_680);
    assert_eq!(probe.audio.len(), 2);
    assert_eq!(probe.audio[0].language, "tr");
    assert!(probe.audio[0].default);
    assert_eq!(probe.audio[1].language, "en");
    assert_eq!(probe.subtitles.len(), 2);
    assert!(probe.subtitles[0].supported);
    assert!(!probe.subtitles[1].supported);
    let intro = probe.chapters.iter().find(|c| c.kind == "intro").unwrap();
    assert_eq!((intro.start_ms, intro.end_ms), (62_000, 90_000));
    assert_eq!(probe.chapters.last().unwrap().kind, "credits");
    assert!((probe.fps.unwrap() - 23.976).abs() < 0.01);
}

#[test]
fn chapter_classifier_handles_turkish_and_credits() {
    assert_eq!(classify_chapter_title("Opening Credits"), "intro");
    assert_eq!(classify_chapter_title("Jenerik"), "intro");
    assert_eq!(classify_chapter_title("End Credits"), "credits");
    assert_eq!(classify_chapter_title("Kapanış"), "credits");
    assert_eq!(classify_chapter_title("Bölüm 2"), "chapter");
}

#[test]
fn subtitle_presets_and_custom_style_detection() {
    assert_eq!(detect_preset_id(&preset_style("netflix").unwrap()), "netflix");
    assert_eq!(detect_preset_id(&preset_style("prime").unwrap()), "prime");
    let current = preset_style("netflix").unwrap();
    let changed = apply_subtitle_change(&current, None, Some(("font_size", "42")));
    assert_eq!(changed.preset_id, "custom");
    assert_eq!(changed.font_size_px, 42.0);
    let switched = apply_subtitle_change(&changed, Some("appletv"), None);
    assert_eq!(switched.preset_id, "appletv");
    assert_eq!(switched.background_style, "box");
    let clamped = apply_subtitle_change(&switched, None, Some(("font_size", "999")));
    assert_eq!(clamped.font_size_px, 64.0);
    let back = apply_subtitle_change(&current, None, Some(("font_size", "30")));
    let back = apply_subtitle_change(&back, None, Some(("font_size", "34")));
    assert_eq!(back.preset_id, "netflix");
}

#[test]
fn store_roundtrip_and_settings_persistence() {
    let dir = temp_dir("store");
    let mut store = Store::open(&dir);
    assert!(store.data.files.is_empty());
    store.data.settings.subtitles = apply_subtitle_change(&store.data.settings.subtitles, Some("cinema"), None);
    store.data.settings.open_subtitles_api_key = "k".repeat(10);
    store.data.progress.insert("f1".into(), WatchProgress { position_ms: 1200, duration_ms: 5000, updated_at: 7, finished: false });
    store.save();
    let reopened = Store::open(&dir);
    assert_eq!(reopened.data.settings.subtitles.preset_id, "cinema");
    assert!(reopened.data.settings.api_configured());
    assert_eq!(reopened.data.progress.get("f1").unwrap().position_ms, 1200);
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn damaged_store_is_backed_up_and_replaced() {
    let dir = temp_dir("corrupt");
    fs::write(dir.join("vela-data.json"), "{ this is not json").unwrap();
    let store = Store::open(&dir);
    assert!(store.data.files.is_empty());
    let backups: Vec<_> = fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().contains("corrupt")).collect();
    assert_eq!(backups.len(), 1);
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn sidecar_discovery_and_safe_loading() {
    let dir = temp_dir("sidecars");
    let video = dir.join("Aurora.Protokolu.S01E01.mkv");
    fs::write(&video, b"fake").unwrap();
    fs::write(dir.join("Aurora.Protokolu.S01E01.tr.srt"), "1\n00:00:01,000 --> 00:00:02,000\nMerhaba\n").unwrap();
    fs::write(dir.join("Aurora.Protokolu.S01E01.en.forced.vtt"), "WEBVTT\n\n00:01.000 --> 00:02.000\nHello\n").unwrap();
    fs::write(dir.join("Baska.Film.srt"), "1\n00:00:01,000 --> 00:00:02,000\nYabancı\n").unwrap();
    let mut media = demo_file("Aurora.Protokolu.S01E01.mkv");
    media.folder_path = dir.to_string_lossy().to_string();
    media.file_path = video.to_string_lossy().to_string();
    let sidecars = discover_sidecars(&media);
    assert_eq!(sidecars.len(), 2);
    let tr = sidecars.iter().find(|s| s.language == "tr").unwrap();
    assert!(!tr.forced);
    let en = sidecars.iter().find(|s| s.language == "en").unwrap();
    assert!(en.forced);
    let loaded = load_sidecar(&media, &tr.id).unwrap();
    assert_eq!(loaded.cues.len(), 1);
    assert_eq!(loaded.cues[0].text, "Merhaba");
    // Başka filme ait altyazı yüklenemez.
    let foreign_id = format!("{:02x}", 0).repeat(0) + &"Baska.Film.srt".bytes().map(|b| format!("{b:02x}")).collect::<String>();
    assert!(load_sidecar(&media, &foreign_id).is_err());
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn collections_continue_watching_and_episode_navigation() {
    let mut data = StoreData::default();
    let file1 = MediaFile {
        id: "e1".into(), file_name: "Aurora.S01E01.mkv".into(), parsed_title: "Aurora".into(), kind: MediaKind::Episode,
        season: Some(1), episode: Some(1), collection_id: "series:aurora".into(), added_at: 10,
        probe: Some(MediaProbe { duration_ms: 60_000, ..Default::default() }), ..Default::default()
    };
    let file2 = MediaFile {
        id: "e2".into(), file_name: "Aurora.S01E02.mkv".into(), parsed_title: "Aurora".into(), kind: MediaKind::Episode,
        season: Some(1), episode: Some(2), collection_id: "series:aurora".into(), added_at: 11,
        probe: Some(MediaProbe { duration_ms: 90_000, ..Default::default() }), ..Default::default()
    };
    let movie = MediaFile {
        id: "m1".into(), file_name: "Cam.Deniz.2025.mkv".into(), parsed_title: "Cam Deniz".into(), kind: MediaKind::Movie,
        year: Some(2025), collection_id: "movie:cam-deniz-2025".into(), added_at: 5, ..Default::default()
    };
    data.files = vec![file2.clone(), file1.clone(), movie.clone()];
    let mut ep_meta = std::collections::HashMap::new();
    ep_meta.insert("1:1".to_string(), EpisodeMeta { name: Some("Sinyal".into()), ..Default::default() });
    ep_meta.insert("1:2".to_string(), EpisodeMeta { name: Some("Fırtına".into()), ..Default::default() });
    data.matches.insert("series:aurora".into(), MetadataMatch {
        provider: "cinemeta".into(), id: "tt123".into(), media_type: "series".into(), name: "Aurora".into(),
        release_info: Some("2026".into()), genres: vec!["Bilim Kurgu".into()], episodes: ep_meta, ..Default::default()
    });
    data.progress.insert("e1".into(), WatchProgress { position_ms: 20_000, duration_ms: 60_000, updated_at: 100, finished: false });
    data.progress.insert("e2".into(), WatchProgress { position_ms: 89_000, duration_ms: 90_000, updated_at: 200, finished: false });
    let collections = build_collections(&data);
    let aurora = collections.iter().find(|c| c.id == "series:aurora").unwrap();
    assert_eq!(aurora.kind, MediaKind::Episode);
    assert_eq!(aurora.episodes.len(), 2);
    assert_eq!(aurora.episodes[0].file.id, "e1");
    assert_eq!(aurora.episodes[0].title, "Sinyal");
    assert_eq!(aurora.episodes[1].title, "Fırtına");
    assert_eq!(aurora.year.as_deref(), Some("2026"));
    assert_eq!(next_episode(aurora, "e1").unwrap().file.id, "e2");
    assert!(next_episode(aurora, "e2").is_none());
    assert!(previous_episode(aurora, "e1").is_none());
    assert_eq!(previous_episode(aurora, "e2").unwrap().file.id, "e1");
    let continuing = build_continue(&data, &collections);
    // e2 %96,5 üzerinde olduğu için "izlemeye devam et" listesinde yer almaz.
    assert_eq!(continuing.len(), 1);
    assert_eq!(continuing[0].file_id, "e1");
    assert!((continuing[0].percent - 33.333).abs() < 0.1);
    assert!(is_in_progress(data.progress.get("e1"), 60_000));
    assert!(!is_in_progress(data.progress.get("e2"), 90_000));
    assert_eq!(search_collections(&collections, "aurora").len(), 1);
    assert_eq!(search_collections(&collections, "bilim").len(), 1);
}

#[test]
fn intro_markers_prefer_online_and_keep_chapter_fallback() {
    let media = MediaFile {
        id: "x".into(), kind: MediaKind::Episode, season: Some(1), episode: Some(1),
        probe: Some(MediaProbe {
            duration_ms: 100_000,
            chapters: vec![
                Chapter { index: 0, start_ms: 1000, end_ms: 8000, title: "Açılış".into(), kind: "chapter".into() },
                Chapter { index: 1, start_ms: 8000, end_ms: 20_000, title: "Intro".into(), kind: "intro".into() },
                Chapter { index: 2, start_ms: 84_000, end_ms: 100_000, title: "Kapanış".into(), kind: "credits".into() },
            ],
            ..Default::default()
        }),
        ..Default::default()
    };
    let chapters = markers_from_chapters(&media);
    assert_eq!(chapters.len(), 2);
    assert_eq!(chapters[0].kind, "intro");
    let online = vec![SkipMarker { kind: "intro".into(), start_ms: 7000, end_ms: 19_000, label: "İntro".into(), source: "theintrodb".into() }];
    let merged = merge_markers(chapters, online);
    assert_eq!(merged.len(), 2);
    let intro = merged.iter().find(|m| m.kind == "intro").unwrap();
    assert_eq!((intro.start_ms, intro.end_ms, intro.source.as_str()), (7000, 19_000, "theintrodb"));
    let credits = merged.iter().find(|m| m.kind == "credits").unwrap();
    assert_eq!(credits.source, "chapters");
}

#[test]
fn cinemeta_meta_normalization_builds_episode_index() {
    let raw = json!({
        "id": "tt0944947", "name": "Game of Thrones", "description": "Özet", "releaseInfo": "2011–2019",
        "imdbRating": "9.2", "genres": ["Drama", "Fantasy"], "cast": ["Emilia Clarke"],
        "poster": "https://images.metahub.space/poster/small/tt0944947/img",
        "background": "https://images.metahub.space/background/medium/tt0944947/img",
        "videos": [
            { "season": 0, "number": 1, "name": "Ekstra" },
            { "season": 1, "number": 1, "name": "Winter Is Coming", "overview": "Kuzeyde bir haber gelir.", "thumbnail": "https://episodes.metahub.space/tt0944947/1/1/w780.jpg" }
        ]
    });
    let meta = normalize_cinemeta_meta(&raw, "series");
    assert_eq!(meta.provider, "cinemeta");
    assert_eq!(meta.id, "tt0944947");
    assert_eq!(meta.media_type, "series");
    assert!(meta.poster.unwrap().contains("/poster/large/"));
    assert!(meta.background.unwrap().contains("/background/large/"));
    assert_eq!(meta.episodes.len(), 1);
    let ep = meta.episodes.get("1:1").unwrap();
    assert_eq!(ep.name.as_deref(), Some("Winter Is Coming"));
    assert_eq!(ep.overview.as_deref(), Some("Kuzeyde bir haber gelir."));
}

#[test]
fn art_keys_map_local_svg_to_png_asset() {
    assert_eq!(art_key_for("local:aurora-poster.svg"), "demo/art/aurora-poster.png");
    assert_eq!(art_key_for("https://images.metahub.space/poster/large/tt1/img"), "https://images.metahub.space/poster/large/tt1/img");
}

#[test]
fn demo_manifest_is_valid_and_files_exist() {
    let dir = resources_dir().join("demo");
    let manifest = fs::read_to_string(dir.join("manifest.json")).unwrap_or_else(|e| panic!("demo manifest okunamadı ({e}); kaynak={:?}; exe={:?}", resources_dir(), std::env::current_exe()));
    let value: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    let files = value["files"].as_array().unwrap();
    assert!(files.len() >= 5);
    for file in files {
        let rel = file["relativePath"].as_str().unwrap();
        assert!(dir.join(rel).exists(), "eksik demo dosyası: {rel}");
    }
    assert!(dir.join("art/aurora-backdrop.png").exists());
    assert!(dir.join("art/aurora-poster.png").exists());
}

#[test]
fn store_tolerates_utf8_bom() {
    let dir = temp_dir("bom");
    fs::write(
        dir.join("vela-data.json"),
        "\u{feff}{\"files\":[],\"settings\":{\"auto_next_episode\":true}}",
    )
    .unwrap();
    let store = Store::open(&dir);
    assert!(store.data.settings.auto_next_episode);
    let backups = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains("corrupt"))
        .count();
    assert_eq!(backups, 0);
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn demo_media_probes_and_serves_embedded_and_sidecar_subtitles() {
    let root = resources_dir();
    let demo = root.join("demo");
    let mkv = demo.join("aurora").join("Aurora.Protokolu.S01E01.1080p.WEB-DL.x264-Vela.mkv");
    let ffprobe = root.join("bin").join(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" });
    let ffmpeg = root.join("bin").join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" });
    assert!(mkv.exists(), "örnek video eksik: {}", mkv.display());

    let probe = probe_media_file(&mkv.to_string_lossy(), &ffprobe.to_string_lossy()).expect("demo video çözümlenmeli");
    assert_eq!(probe.video_codec.as_deref(), Some("h264"));
    assert_eq!(probe.audio.len(), 2, "iki ses parçası olmalı");
    assert_eq!(probe.audio[0].language, "tr");
    assert!(probe.audio[0].default);
    assert_eq!(probe.audio[1].language, "en");
    assert_eq!(probe.subtitles.len(), 2, "iki gömülü altyazı olmalı");
    assert!(probe.subtitles.iter().all(|s| s.supported));
    assert!(probe.chapters.iter().any(|c| c.kind == "intro"), "intro bölümü olmalı");
    assert!(probe.chapters.iter().any(|c| c.kind == "credits"), "kapanış bölümü olmalı");
    assert!((probe.duration_ms as f64 - 92_000.0).abs() < 1_500.0);

    let media = MediaFile {
        id: media_id_for_path(&mkv.to_string_lossy()),
        file_path: mkv.to_string_lossy().to_string(),
        file_name: mkv.file_name().unwrap().to_string_lossy().to_string(),
        folder_path: mkv.parent().unwrap().to_string_lossy().to_string(),
        kind: MediaKind::Episode,
        collection_id: "series:aurora-protokolu".into(),
        probe: Some(probe.clone()),
        ..Default::default()
    };
    let dir = temp_dir("subs");
    let store = Store::open(&dir);
    let listing = list_subtitles(&store, &media);
    assert_eq!(listing.embedded.len(), 2);
    assert_eq!(listing.embedded[0].language_label, "Türkçe");
    assert_eq!(listing.sidecars.len(), 1, "yanında duran İngilizce zorunlu altyazı bulunmalı");
    assert_eq!(listing.sidecars[0].language, "en");
    assert!(listing.sidecars[0].forced);

    let embedded = load_embedded_subtitle(
        &store,
        &dir,
        &ffmpeg.to_string_lossy(),
        &media,
        listing.embedded[0].stream_index,
    )
    .expect("gömülü Türkçe altyazı çıkarılmalı");
    assert!(!embedded.cues.is_empty());
    assert!(embedded.cues.iter().any(|c| c.text.contains("Rüzgâr") || c.text.contains("Sinyal")));
    assert_eq!(embedded.label, "Türkçe · Gömülü");
    // İkinci çağrı önbellekten gelir.
    let cached = load_embedded_subtitle(&store, &dir, &ffmpeg.to_string_lossy(), &media, listing.embedded[0].stream_index).unwrap();
    assert_eq!(cached.cues.len(), embedded.cues.len());

    let sidecar = load_sidecar(&media, &listing.sidecars[0].id).expect("dış altyazı okunmalı");
    assert_eq!(sidecar.format, "srt");
    assert!(!sidecar.cues.is_empty());
    assert!(sidecar.cues[0].text.contains("soft wind") || sidecar.cues.iter().any(|c| c.text.contains("Signal")));
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn intro_resolution_uses_local_chapters_then_fresh_cache() {
    let dir = temp_dir("intro");
    let mut store = Store::open(&dir);
    let media = MediaFile {
        id: "ep1".into(),
        kind: MediaKind::Episode,
        season: Some(1),
        episode: Some(1),
        collection_id: "series:x".into(),
        probe: Some(MediaProbe {
            duration_ms: 3_600_000,
            chapters: vec![
                Chapter { index: 0, start_ms: 60_000, end_ms: 120_000, title: "Intro".into(), kind: "intro".into() },
                Chapter { index: 1, start_ms: 3_420_000, end_ms: 3_600_000, title: "Kapanış".into(), kind: "credits".into() },
            ],
            ..Default::default()
        }),
        ..Default::default()
    };
    // Yerel eşleşmede çevrim içi istek yapılmaz; bölüm işaretleri kalır.
    let local_match = MetadataMatch { provider: "local".into(), id: "local:x".into(), media_type: "series".into(), ..Default::default() };
    let local = resolve_intro_data(&mut store, &media, Some(&local_match), true);
    assert_eq!(local.markers.len(), 2);
    assert!(local.markers.iter().all(|m| m.source == "chapters"));
    assert!(local.online_error.is_none());

    // Taze önbellek varsa ağa çıkmadan çevrim içi intro işareti bölüm işaretinin önüne geçer.
    let cinemeta_match = MetadataMatch { provider: "cinemeta".into(), id: "tt1234567".into(), media_type: "series".into(), ..Default::default() };
    let key = "ep1:tt1234567:1:1".to_string();
    store.data.intro_cache.insert(
        key.clone(),
        CachedIntro {
            key,
            markers: vec![SkipMarker { kind: "intro".into(), start_ms: 45_000, end_ms: 110_000, label: "İntro".into(), source: "theintrodb".into() }],
            fetched_at: unix_now(),
        },
    );
    let merged = resolve_intro_data(&mut store, &media, Some(&cinemeta_match), false);
    assert!(merged.online_error.is_none());
    assert_eq!(merged.markers.len(), 2, "intro çevrim içinden, kapanış bölümden gelmeli");
    let intro = merged.markers.iter().find(|m| m.kind == "intro").unwrap();
    assert_eq!((intro.start_ms, intro.end_ms, intro.source.as_str()), (45_000, 110_000, "theintrodb"));
    let credits = merged.markers.iter().find(|m| m.kind == "credits").unwrap();
    assert_eq!(credits.source, "chapters");
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn turkish_and_unicode_file_names_never_panic_and_parse_correctly() {
    // Eski sürümde çok baytlı karakterin ortasında dilimleme paniğe yol açıyordu.
    let cases = [
        "Gece.Yarısı.Hattı.2024.1080p.WEB-DL.mkv",
        "Ağaçların.Altında.2021.Türkçe.Dublaj.mkv",
        "Şarkılar.ve.Gözyaşları.2019.mkv",
        "Çok.Özel.Bir.Film.2022.mkv",
    ];
    for name in cases {
        let parsed = parse_media_file_name(name, None);
        assert_eq!(parsed.kind, MediaKind::Movie, "{name}");
        assert!(parsed.year.is_some(), "{name} için yıl bulunmalı");
        assert!(!parsed.title.is_empty());
    }
    let gece = parse_media_file_name("Gece.Yarısı.Hattı.2024.1080p.WEB-DL.mkv", None);
    assert_eq!(gece.title, "Gece Yarısı Hattı");
    assert_eq!(gece.year, Some(2024));
    assert_eq!(extract_year("Ağaçların Altında 2021"), Some((2021, "Ağaçların Altında ".len())));
    assert_eq!(extract_year("1920x1080 çözünürlük"), None);
    assert_eq!(extract_year("şşşşşş"), None);
}

#[test]
fn collection_year_from_turkish_release_info_does_not_panic() {
    let mut data = StoreData::default();
    data.files.push(MediaFile {
        id: "m".into(),
        file_name: "Film.mkv".into(),
        parsed_title: "Film".into(),
        kind: MediaKind::Movie,
        collection_id: "movie:film".into(),
        added_at: 1,
        ..Default::default()
    });
    data.matches.insert(
        "movie:film".into(),
        MetadataMatch {
            provider: "cinemeta".into(),
            id: "tt0000002".into(),
            media_type: "movie".into(),
            name: "Film".into(),
            release_info: Some("1. Bölüm 2024 · Özel Gösterim".into()),
            ..Default::default()
        },
    );
    let collections = build_collections(&data);
    assert_eq!(collections[0].year.as_deref(), Some("2024"));
}

#[test]
fn release_year_range_uses_the_first_year() {
    let mut data = StoreData::default();
    data.files.push(MediaFile {
        id: "s".into(),
        file_name: "Dizi.S01E01.mkv".into(),
        parsed_title: "Dizi".into(),
        kind: MediaKind::Episode,
        season: Some(1),
        episode: Some(1),
        collection_id: "series:dizi".into(),
        added_at: 1,
        ..Default::default()
    });
    data.matches.insert(
        "series:dizi".into(),
        MetadataMatch {
            provider: "cinemeta".into(),
            id: "tt0000003".into(),
            media_type: "series".into(),
            name: "Dizi".into(),
            release_info: Some("2011–2019".into()),
            ..Default::default()
        },
    );
    let collections = build_collections(&data);
    assert_eq!(collections[0].year.as_deref(), Some("2011"));
}

#[test]
fn invalid_utf8_store_is_backed_up_instead_of_overwritten() {
    let dir = temp_dir("badutf8");
    let bad = [0xFF, 0xFE, 0x00, 0xD8, 0x41, 0x00];
    fs::write(dir.join("vela-data.json"), bad).unwrap();
    let store = Store::open(&dir);
    assert!(store.data.files.is_empty());
    let backups: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains("corrupt"))
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read(backups[0].path()).unwrap(), bad, "bozuk dosyanın aynısı yedeklenmeli");
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn long_subtitle_cue_survives_many_short_cues_starting_after_it() {
    let mut cues = vec![SubtitleCue { start_ms: 0, end_ms: 120_000, text: "Uzun şarkı sözü".into() }];
    for i in 1..=30 {
        cues.push(SubtitleCue { start_ms: i * 2_000, end_ms: i * 2_000 + 1_200, text: format!("kısa {i}") });
    }
    cues.sort_by_key(|c| c.start_ms);
    let active = active_cue_at(&cues, 70_000, 0).expect("uzun cue hâlâ görünür olmalı");
    assert_eq!(active.text, "Uzun şarkı sözü");
    // Gecikme de uzun cue üzerinde doğru kaydırır.
    assert!(active_cue_at(&cues, 123_000, 5000).is_some());
}

#[test]
fn playback_finish_logic_handles_pause_before_eof_and_short_files() {
    use vela::core::playback::should_finish_playback;
    // mpv önce pause=true sonra eof=true bildirse bile bitiş görülmeli:
    assert!(should_finish_playback(true, false, false, false, true, 90_000, 91_821));
    // Oynatırken son 360 ms içinde bitir.
    assert!(should_finish_playback(false, true, false, false, true, 10_000, 9_700));
    // Kullanıcı son 360 ms içinde duraklattıysa hemen bitirme.
    assert!(!should_finish_playback(false, false, false, false, true, 10_000, 9_800));
    // 1,5 saniyeden kısa video yalnızca EOF ile biter.
    assert!(!should_finish_playback(false, true, false, false, true, 1_200, 1_190));
    assert!(should_finish_playback(true, false, false, false, true, 1_200, 1_200));
    // Hata, zaten bitmişlik veya bekleme süresi bitişi engeller.
    assert!(!should_finish_playback(true, false, true, false, true, 10_000, 10_000));
    assert!(!should_finish_playback(true, false, false, true, true, 10_000, 10_000));
    assert!(!should_finish_playback(true, false, false, false, false, 10_000, 10_000));
}

#[test]
fn chapter_classifier_handles_capital_i_with_dot() {
    assert_eq!(classify_chapter_title("İntro"), "intro");
    assert_eq!(classify_chapter_title("GİRİŞ"), "intro");
    assert_eq!(classify_chapter_title("AÇILIŞ"), "intro");
    assert_eq!(classify_chapter_title("KAPANIŞ"), "credits");
}

#[test]
fn uncommon_language_codes_are_not_mislabeled() {
    assert_eq!(normalize_language_code("ben"), "bn");
    assert_eq!(language_label("ben"), "Bengalce");
    assert_eq!(normalize_language_code("lav"), "lv");
    assert_eq!(language_label("lav"), "Letonca");
    assert_eq!(normalize_language_code("mal"), "ml");
    assert_eq!(normalize_language_code("xyz"), "xyz");
    assert_eq!(language_label("xyz"), "XYZ");
    assert_eq!(normalize_language_code("tr-TR"), "tr");
}
