//! Altyazı görünüm profilleri — Netflix, Prime Video, Apple TV+ ve daha fazlası.

use crate::core::models::SubtitleStyle;

#[derive(Clone, Copy)]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub tagline: &'static str,
    pub swatch: (u32, u32),
}

pub const PRESETS: &[Preset] = &[
    Preset { id: "netflix", label: "Netflix", tagline: "Temiz beyaz, ince kontur", swatch: (0xE50914, 0x0B0B0F) },
    Preset { id: "prime", label: "Prime Video", tagline: "Yumuşak koyu zemin", swatch: (0x00A8E1, 0x0F171E) },
    Preset { id: "appletv", label: "Apple TV+", tagline: "Havada duran cam kapsül", swatch: (0xF5F5F7, 0x1D1D1F) },
    Preset { id: "cinema", label: "Sinema", tagline: "Sıcak serif, klasik duruş", swatch: (0xF6E3B4, 0x1B130A) },
    Preset { id: "contrast", label: "Yüksek Kontrast", tagline: "Sarı ve kalın, siyah zemin", swatch: (0xFFE45E, 0x000000) },
    Preset { id: "minimal", label: "Sade", tagline: "Yalnızca ışık ve gölge", swatch: (0xB8FF5A, 0x101418) },
];

pub fn preset_style(id: &str) -> Option<SubtitleStyle> {
    let (font, size, weight, color, outline, outline_color, shadow, bg_style, bg_opacity, radius, bottom, maxw, lh, ls, upper) = match id {
        "netflix" => ("inter", 34.0, 500, "#FFFFFF", 1.4, "#000000", 0.8, "none", 0.0, 8.0, 64.0, 84.0, 1.32, 0.0, false),
        "prime" => ("manrope", 34.0, 650, "#FFFFFF", 0.0, "#000000", 0.25, "soft", 0.54, 12.0, 62.0, 78.0, 1.38, 0.005, false),
        "appletv" => ("inter", 33.0, 600, "#FFFFFF", 0.0, "#000000", 0.45, "box", 0.44, 18.0, 66.0, 74.0, 1.34, -0.005, false),
        "cinema" => ("georgia", 33.0, 500, "#FFF2D6", 1.6, "#1A1106", 1.1, "soft", 0.28, 6.0, 58.0, 80.0, 1.36, 0.01, false),
        "contrast" => ("segoe", 36.0, 800, "#FFE45E", 0.5, "#000000", 0.0, "box", 0.90, 6.0, 60.0, 88.0, 1.36, 0.0, false),
        "minimal" => ("segoe", 32.0, 500, "#FFFFFF", 0.0, "#000000", 1.9, "none", 0.0, 0.0, 62.0, 82.0, 1.36, 0.005, false),
        _ => return None,
    };
    Some(SubtitleStyle {
        preset_id: id.into(),
        font_family: font.into(),
        font_size_px: size,
        font_weight: weight,
        color: color.into(),
        outline_width: outline,
        outline_color: outline_color.into(),
        shadow_strength: shadow,
        background_style: bg_style.into(),
        background_opacity: bg_opacity,
        background_radius_px: radius,
        bottom_offset_px: bottom,
        max_width_percent: maxw,
        line_height: lh,
        letter_spacing_em: ls,
        uppercase: upper,
    })
}

pub fn detect_preset_id(style: &SubtitleStyle) -> String {
    for preset in PRESETS {
        if let Some(candidate) = preset_style(preset.id) {
            if same_style_fields(style, &candidate) {
                return preset.id.to_string();
            }
        }
    }
    "custom".into()
}

fn same_style_fields(a: &SubtitleStyle, b: &SubtitleStyle) -> bool {
    a.font_family == b.font_family
        && (a.font_size_px - b.font_size_px).abs() < 0.01
        && a.font_weight == b.font_weight
        && a.color.eq_ignore_ascii_case(&b.color)
        && (a.outline_width - b.outline_width).abs() < 0.01
        && a.outline_color.eq_ignore_ascii_case(&b.outline_color)
        && (a.shadow_strength - b.shadow_strength).abs() < 0.01
        && a.background_style == b.background_style
        && (a.background_opacity - b.background_opacity).abs() < 0.01
        && (a.background_radius_px - b.background_radius_px).abs() < 0.01
        && (a.bottom_offset_px - b.bottom_offset_px).abs() < 0.01
        && (a.max_width_percent - b.max_width_percent).abs() < 0.01
        && (a.line_height - b.line_height).abs() < 0.01
        && (a.letter_spacing_em - b.letter_spacing_em).abs() < 0.002
        && a.uppercase == b.uppercase
}

/// GPUI'nin anlayacağı font aile adı.
pub fn font_family_css(key: &str) -> &'static str {
    match key {
        "inter" => "Segoe UI Variable Text",
        "manrope" => "Segoe UI Variable Display",
        "georgia" => "Georgia",
        "mono" => "Consolas",
        _ => "Segoe UI",
    }
}

/// "#RRGGBB" → 0xRRGGBB
pub fn parse_hex(color: &str) -> u32 {
    u32::from_str_radix(color.trim_start_matches('#'), 16).unwrap_or(0xFFFFFF)
}
