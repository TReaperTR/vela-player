//! Vela'nın çekirdek veri modelleri. Hem oynatıcı hem kütüphane aynı dili konuşur.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const APP_NAME: &str = "Vela";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    #[default]
    Movie,
    Episode,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct AudioTrack {
    pub stream_index: u32,
    pub codec: String,
    pub language: String,
    pub title: Option<String>,
    pub channels: u32,
    pub channel_layout: Option<String>,
    pub default: bool,
    pub bitrate: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct SubtitleTrackInfo {
    pub stream_index: u32,
    pub codec: String,
    pub language: String,
    pub title: Option<String>,
    pub default: bool,
    pub forced: bool,
    pub supported: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Chapter {
    pub index: u32,
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: String,
    /// "intro" | "credits" | "chapter"
    pub kind: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct MediaProbe {
    pub duration_ms: i64,
    pub size_bytes: u64,
    pub bitrate: u64,
    pub format_name: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub video_stream_index: Option<u32>,
    pub video_codec: Option<String>,
    pub pix_fmt: Option<String>,
    pub fps: Option<f64>,
    pub video_bitrate: Option<u64>,
    pub audio: Vec<AudioTrack>,
    pub subtitles: Vec<SubtitleTrackInfo>,
    pub chapters: Vec<Chapter>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MediaFile {
    pub id: String,
    pub file_path: String,
    pub file_name: String,
    pub folder_path: String,
    pub size_bytes: u64,
    pub added_at: i64,
    pub kind: MediaKind,
    pub parsed_title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub year: Option<u32>,
    pub collection_id: String,
    pub probe: Option<MediaProbe>,
    pub probe_error: Option<String>,
    pub demo: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EpisodeMeta {
    pub name: Option<String>,
    pub overview: Option<String>,
    pub thumbnail: Option<String>,
    pub released: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MetadataMatch {
    /// "cinemeta" | "local"
    pub provider: String,
    pub id: String,
    /// "movie" | "series"
    #[serde(rename = "type")]
    pub media_type: String,
    pub name: String,
    pub description: Option<String>,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub logo: Option<String>,
    #[serde(alias = "releaseInfo")]
    pub release_info: Option<String>,
    #[serde(alias = "imdbRating")]
    pub imdb_rating: Option<String>,
    pub genres: Vec<String>,
    pub cast: Vec<String>,
    pub episodes: HashMap<String, EpisodeMeta>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WatchProgress {
    pub position_ms: i64,
    pub duration_ms: i64,
    pub updated_at: i64,
    pub finished: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct InstalledSubtitle {
    pub id: String,
    pub media_id: String,
    pub label: String,
    pub language: String,
    /// "srt" | "vtt" | "ass"
    pub format: String,
    /// "download" | "file"
    pub source: String,
    pub provider: Option<String>,
    pub release_name: Option<String>,
    pub added_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EmbeddedSubtitleInfo {
    pub id: String,
    pub stream_index: u32,
    pub language: String,
    pub language_label: String,
    pub title: Option<String>,
    pub codec: String,
    pub supported: bool,
    pub reason: Option<String>,
    pub default: bool,
    pub forced: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SidecarSubtitleInfo {
    pub id: String,
    pub file_name: String,
    pub language: String,
    pub format: String,
    pub forced: bool,
    pub sdh: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SubtitleListing {
    pub embedded: Vec<EmbeddedSubtitleInfo>,
    pub sidecars: Vec<SidecarSubtitleInfo>,
    pub installed: Vec<InstalledSubtitle>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SubtitleCandidate {
    pub id: String,
    /// "stremio" | "opensubtitles"
    pub provider: String,
    pub language: String,
    pub language_label: String,
    pub title: String,
    pub release_name: Option<String>,
    pub downloads: Option<u64>,
    pub rating: Option<f64>,
    pub format: Option<String>,
    pub url: Option<String>,
    pub file_id: Option<i64>,
    pub hearing_impaired: bool,
    pub machine_translated: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SubtitleSearchResponse {
    pub candidates: Vec<SubtitleCandidate>,
    pub notices: Vec<String>,
    pub providers: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct SkipMarker {
    /// "intro" | "credits"
    pub kind: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub label: String,
    /// "chapters" | "theintrodb"
    pub source: String,
}

#[derive(Clone, Debug, Default)]
pub struct IntroData {
    pub markers: Vec<SkipMarker>,
    pub online_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleStyle {
    pub preset_id: String,
    pub font_family: String,
    pub font_size_px: f32,
    pub font_weight: u16,
    pub color: String,
    pub outline_width: f32,
    pub outline_color: String,
    pub shadow_strength: f32,
    /// "none" | "soft" | "box"
    pub background_style: String,
    pub background_opacity: f32,
    pub background_radius_px: f32,
    pub bottom_offset_px: f32,
    pub max_width_percent: f32,
    pub line_height: f32,
    pub letter_spacing_em: f32,
    pub uppercase: bool,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        crate::core::subtitle_styles::preset_style("netflix").expect("netflix preset")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub subtitles: SubtitleStyle,
    pub preferred_subtitle_languages: Vec<String>,
    pub preferred_audio_languages: Vec<String>,
    pub compatibility_mode: bool,
    pub auto_skip_intro: bool,
    pub auto_next_episode: bool,
    pub volume: f32,
    pub muted: bool,
    pub playback_rate: f64,
    pub open_subtitles_api_key: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            subtitles: SubtitleStyle::default(),
            preferred_subtitle_languages: vec!["tr".into(), "en".into()],
            preferred_audio_languages: vec!["tr".into(), "en".into()],
            compatibility_mode: false,
            auto_skip_intro: false,
            auto_next_episode: false,
            volume: 0.9,
            muted: false,
            playback_rate: 1.0,
            open_subtitles_api_key: String::new(),
        }
    }
}

impl Settings {
    pub fn effective_api_key(&self) -> String {
        if !self.open_subtitles_api_key.trim().is_empty() {
            return self.open_subtitles_api_key.trim().to_string();
        }
        std::env::var("OPENSUBTITLES_API_KEY").unwrap_or_default().trim().to_string()
    }

    pub fn api_configured(&self) -> bool {
        !self.effective_api_key().is_empty()
    }
}

// ---------- Görünüm modelleri (koleksiyon / bölüm) ----------

#[derive(Clone, Debug)]
pub struct EpisodeView {
    pub file: MediaFile,
    pub code: String,
    pub label: String,
    pub title: String,
    pub overview: Option<String>,
    pub thumbnail: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CollectionView {
    pub id: String,
    pub kind: MediaKind,
    pub title: String,
    pub description: Option<String>,
    pub year: Option<String>,
    pub release_info: Option<String>,
    pub rating: Option<String>,
    pub genres: Vec<String>,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub cast: Vec<String>,
    pub files: Vec<MediaFile>,
    pub episodes: Vec<EpisodeView>,
    pub matched: bool,
    pub demo: bool,
    pub added_at: i64,
    pub accent: (u32, u32),
}

impl CollectionView {
    pub fn total_duration_ms(&self) -> i64 {
        self.files.iter().filter_map(|f| f.probe.as_ref().map(|p| p.duration_ms)).sum()
    }
}

#[derive(Clone, Debug)]
pub struct ContinueEntry {
    pub collection_id: String,
    pub collection_title: String,
    pub file_id: String,
    pub episode_code: String,
    pub episode_title: String,
    pub background: Option<String>,
    pub poster: Option<String>,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub percent: f32,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MetadataSearchResult {
    pub id: String,
    #[serde(rename = "type")]
    pub media_type: String,
    pub name: String,
    pub release_info: Option<String>,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub description: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CachedIntro {
    pub key: String,
    pub markers: Vec<SkipMarker>,
    pub fetched_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct StoreData {
    pub files: Vec<MediaFile>,
    pub matches: HashMap<String, MetadataMatch>,
    pub progress: HashMap<String, WatchProgress>,
    pub installed_subtitles: HashMap<String, Vec<InstalledSubtitle>>,
    pub intro_cache: HashMap<String, CachedIntro>,
    pub settings: Settings,
    pub folders: Vec<String>,
    pub demo_seeded: bool,
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
