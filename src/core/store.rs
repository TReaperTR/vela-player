//! Kalıcı veri: kütüphane, izleme geçmişi, ayarlar ve altyazı kataloğu.

use crate::core::models::{StoreData, SubtitleStyle};
use crate::core::subtitle_styles::{detect_preset_id, preset_style};
use std::fs;
use std::path::{Path, PathBuf};

pub fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("VELA_DATA_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("Vela");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".vela");
    }
    PathBuf::from(".vela-data")
}

pub fn resources_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("VELA_RESOURCES_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cursor = exe.parent().map(|p| p.to_path_buf());
        for _ in 0..10 {
            let Some(dir) = cursor else { break };
            let candidate = dir.join("resources");
            if candidate.join("bin").exists() {
                return candidate;
            }
            cursor = dir.parent().map(|p| p.to_path_buf());
        }
    }
    PathBuf::from("resources")
}

pub fn bin_path(name: &str) -> String {
    let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    resources_dir().join("bin").join(file).to_string_lossy().to_string()
}

pub fn clamp_subtitle_style(mut style: SubtitleStyle) -> SubtitleStyle {
    style.font_size_px = style.font_size_px.clamp(20.0, 64.0).round();
    style.font_weight = ((style.font_weight.clamp(300, 900) / 50) * 50).max(300);
    if parse_hex_opt(&style.color).is_none() {
        style.color = "#FFFFFF".into();
    }
    if parse_hex_opt(&style.outline_color).is_none() {
        style.outline_color = "#000000".into();
    }
    style.outline_width = (style.outline_width.clamp(0.0, 5.0) * 10.0).round() / 10.0;
    style.shadow_strength = (style.shadow_strength.clamp(0.0, 3.0) * 10.0).round() / 10.0;
    if !matches!(style.background_style.as_str(), "none" | "soft" | "box") {
        style.background_style = "none".into();
    }
    style.background_opacity = (style.background_opacity.clamp(0.0, 1.0) * 100.0).round() / 100.0;
    style.background_radius_px = style.background_radius_px.clamp(0.0, 40.0).round();
    style.bottom_offset_px = style.bottom_offset_px.clamp(20.0, 220.0).round();
    style.max_width_percent = style.max_width_percent.clamp(45.0, 96.0).round();
    style.line_height = (style.line_height.clamp(1.05, 1.8) * 100.0).round() / 100.0;
    style.letter_spacing_em = (style.letter_spacing_em.clamp(-0.05, 0.12) * 1000.0).round() / 1000.0;
    style
}

fn parse_hex_opt(value: &str) -> Option<u32> {
    let raw = value.trim().trim_start_matches('#');
    if raw.len() == 6 && raw.chars().all(|c| c.is_ascii_hexdigit()) {
        u32::from_str_radix(raw, 16).ok()
    } else {
        None
    }
}

/// Profil seçimi veya tek bir görünüm alanının değiştirilmesi.
pub fn apply_subtitle_change(current: &SubtitleStyle, preset_id: Option<&str>, field: Option<(&str, &str)>) -> SubtitleStyle {
    if let Some(field) = field {
        let mut next = current.clone();
        let (key, value) = field;
        match key {
            "font_family" => next.font_family = value.to_string(),
            "font_size" => next.font_size_px = value.parse().unwrap_or(next.font_size_px),
            "font_weight" => next.font_weight = value.parse().unwrap_or(next.font_weight),
            "color" => next.color = value.to_string(),
            "outline_width" => next.outline_width = value.parse().unwrap_or(next.outline_width),
            "shadow_strength" => next.shadow_strength = value.parse().unwrap_or(next.shadow_strength),
            "background_style" => next.background_style = value.to_string(),
            "background_opacity" => next.background_opacity = value.parse().unwrap_or(next.background_opacity),
            "bottom_offset" => next.bottom_offset_px = value.parse().unwrap_or(next.bottom_offset_px),
            "max_width" => next.max_width_percent = value.parse().unwrap_or(next.max_width_percent),
            "uppercase" => next.uppercase = value == "true",
            _ => {}
        }
        let previous_preset = current.preset_id.clone();
        next = clamp_subtitle_style(next);
        let detected = detect_preset_id(&next);
        next.preset_id = if detected != "custom" { detected } else if previous_preset == "custom" { "custom".into() } else { "custom".into() };
        let _ = preset_id;
        return next;
    }
    if let Some(id) = preset_id {
        if let Some(style) = preset_style(id) {
            return style;
        }
    }
    current.clone()
}

#[derive(Clone)]
pub struct Store {
    pub data: StoreData,
    pub path: PathBuf,
    pub data_dir: PathBuf,
}

impl Store {
    pub fn open(data_dir: &Path) -> Self {
        let path = data_dir.join("vela-data.json");
        let mut data = Self::load(&path);
        data.settings.subtitles = clamp_subtitle_style(data.settings.subtitles);
        if data.settings.preferred_subtitle_languages.is_empty() {
            data.settings.preferred_subtitle_languages = vec!["tr".into(), "en".into()];
        }
        if data.settings.preferred_audio_languages.is_empty() {
            data.settings.preferred_audio_languages = vec!["tr".into(), "en".into()];
        }
        Self { data, path, data_dir: data_dir.to_path_buf() }
    }

    fn load(path: &Path) -> StoreData {
        if !path.exists() {
            return StoreData::default();
        }
        let backup_on_failure = |reason: &str| {
            let backup = path.with_extension(format!("corrupt-{}.json", crate::core::models::unix_now()));
            let _ = fs::copy(path, &backup);
            eprintln!("[Vela] Kayıt dosyası okunamadı ({reason}), yeni kütüphane kuruluyor. Yedek: {}", backup.display());
        };
        let text = match fs::read(path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(error) => {
                    backup_on_failure(&format!("geçersiz kodlama: {error}"));
                    return StoreData::default();
                }
            },
            Err(error) => {
                backup_on_failure(&format!("dosya okunamadı: {error}"));
                return StoreData::default();
            }
        };
        match serde_json::from_str::<StoreData>(text.trim_start_matches('\u{feff}')) {
            Ok(mut data) => {
                data.settings.subtitles = clamp_subtitle_style(data.settings.subtitles);
                data
            }
            Err(error) => {
                backup_on_failure(&format!("bozuk JSON: {error}"));
                StoreData::default()
            }
        }
    }

    pub fn save(&self) {
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        // Her kayıt kendi tekil geçici dosyasına yazar; iki kayıt üst üste binerse
        // yarım kalmış JSON yerine son tamamlanan kayıt geçerli olur.
        let tmp = self.path.with_extension(format!("tmp-{}-{}.json", std::process::id(), uuid::Uuid::new_v4().simple()));
        match serde_json::to_string_pretty(&self.data) {
            Ok(json) => {
                let result = fs::write(&tmp, json).and_then(|_| fs::rename(&tmp, &self.path));
                if let Err(error) = result {
                    let _ = fs::remove_file(&tmp);
                    eprintln!("[Vela] Kayıt yazılamadı: {error}");
                }
            }
            Err(error) => eprintln!("[Vela] Kayıt yazılamadı: {error}"),
        }
    }

    pub fn file(&self, media_id: &str) -> Option<&crate::core::models::MediaFile> {
        self.data.files.iter().find(|f| f.id == media_id)
    }
}
