//! Vela görsel dili: gece camı, ay ışığı ve sakin vurgu renkleri.

use gpui::{
    BoxShadow, Div, FontWeight, Hsla, Rgba, SharedString, div, linear_color_stop,
    linear_gradient, prelude::*, px, rgb, rgba, svg, Svg,
};

pub const BG: u32 = 0x05070C;
pub const TEXT: u32 = 0xF4F7FA;
pub const TEXT_SOFT: u32 = 0xB9C3D0;
pub const TEXT_MUTED: u32 = 0x7D8A9A;
pub const ACCENT: u32 = 0xB8FF5A;
pub const ACCENT_DARK: u32 = 0x0B1606;
pub const ACCENT_TEAL: u32 = 0x6CF2D0;
pub const BLUE: u32 = 0x8FD3FF;
pub const WARM: u32 = 0xFFB86B;
pub const DANGER: u32 = 0xFF7A7A;
pub const PANEL: u32 = 0x0C1119;

pub fn col(hex: u32) -> Rgba {
    rgb(hex)
}

/// 0xRRGGBB + saydamlık → Rgba
pub fn a(hex: u32, alpha: f32) -> Rgba {
    let byte = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    rgba((hex << 8) | byte)
}

pub fn hs(hex: u32, alpha: f32) -> Hsla {
    Hsla::from(a(hex, alpha))
}

pub fn glow(hex: u32, alpha: f32, blur: f32, offset_y: f32) -> BoxShadow {
    BoxShadow::new(px(0.), px(offset_y), hs(hex, alpha)).blur_radius(px(blur))
}

pub fn shadow_glass() -> Vec<BoxShadow> {
    vec![glow(0x000000, 0.42, 48.0, 18.0), glow(0xFFFFFF, 0.06, 0.0, 1.0)]
}

pub fn shadow_float() -> Vec<BoxShadow> {
    vec![glow(0x000000, 0.35, 30.0, 10.0)]
}

/// Cam panel: yarı saydam koyu zemin, ince beyaz kenar, yumuşak gölge.
pub fn glass(radius: f32) -> Div {
    div()
        .bg(a(0x0C1119, 0.86))
        .border_1()
        .border_color(a(0xFFFFFF, 0.09))
        .rounded(px(radius))
        .shadow(shadow_glass())
}

pub fn glass_soft(radius: f32) -> Div {
    div()
        .bg(a(0x121926, 0.62))
        .border_1()
        .border_color(a(0xFFFFFF, 0.07))
        .rounded(px(radius))
}

pub fn chip(active: bool) -> Div {
    if active {
        div()
            .bg(a(ACCENT, 0.95))
            .text_color(col(ACCENT_DARK))
            .border_1()
            .border_color(a(ACCENT, 0.9))
            .rounded_full()
            .px(px(14.))
            .py(px(6.))
            .text_size(px(12.5))
            .font_weight(FontWeight::BOLD)
            .cursor_pointer()
    } else {
        div()
            .bg(a(0xFFFFFF, 0.06))
            .text_color(col(TEXT_SOFT))
            .border_1()
            .border_color(a(0xFFFFFF, 0.08))
            .rounded_full()
            .px(px(14.))
            .py(px(6.))
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
    }
}

pub fn icon_button(size: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .bg(a(0xFFFFFF, 0.07))
        .border_1()
        .border_color(a(0xFFFFFF, 0.08))
        .cursor_pointer()
        .hover(|style| style.bg(a(0xFFFFFF, 0.14)))
}

pub fn glass_pill() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .bg(a(0x0C1119, 0.72))
        .border_1()
        .border_color(a(0xFFFFFF, 0.11))
        .rounded_full()
        .px(px(16.))
        .py(px(9.))
        .text_color(col(TEXT))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|style| style.bg(a(0x182131, 0.88)))
}

pub fn primary_button() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(9.))
        .bg(linear_gradient(135., linear_color_stop(col(0xD4FF7A), 0.), linear_color_stop(col(0x9FF04A), 1.)))
        .text_color(col(ACCENT_DARK))
        .rounded_full()
        .px(px(22.))
        .py(px(12.))
        .text_size(px(14.5))
        .font_weight(FontWeight::BOLD)
        .cursor_pointer()
        .shadow(vec![glow(ACCENT, 0.22, 24.0, 8.0)])
        .hover(|style| style.opacity(0.92))
}

pub fn section_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(19.))
        .font_weight(FontWeight::BOLD)
        .text_color(col(TEXT))
        .child(text.into())
}

// ---------- İkonlar (satır içi SVG, 24×24) ----------

pub fn icon(name: &str, size: f32, color: u32) -> Svg {
    let hex = format!("#{color:06X}");
    let body: String = match name {
        "play" => format!(r##"<path d="M8 5.2v13.6a.8.8 0 0 0 1.2.7l11-6.8a.8.8 0 0 0 0-1.4l-11-6.8A.8.8 0 0 0 8 5.2z" fill="{hex}"/>"##),
        "pause" => format!(r##"<rect x="6" y="5" width="4.2" height="14" rx="1.4" fill="{hex}"/><rect x="13.8" y="5" width="4.2" height="14" rx="1.4" fill="{hex}"/>"##),
        "back" | "chevron-left" => format!(r##"<path d="M15 5l-7 7 7 7" stroke="{hex}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"##),
        "chevron-right" => format!(r##"<path d="M9 5l7 7-7 7" stroke="{hex}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"##),
        "chevron-down" => format!(r##"<path d="M5 9l7 7 7-7" stroke="{hex}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"##),
        "close" => format!(r##"<path d="M6 6l12 12M18 6L6 18" stroke="{hex}" stroke-width="2.2" stroke-linecap="round" fill="none"/>"##),
        "rewind" => format!(r##"<path d="M4 12a8 8 0 1 0 2.6-5.9M4 4v5h5" stroke="{hex}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"##),
        "forward" => format!(r##"<path d="M20 12a8 8 0 1 1-2.6-5.9M20 4v5h-5" stroke="{hex}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"##),
        "volume" => format!(r##"<path d="M11 5L6.5 8.8H3.5v6.4h3L11 19z" fill="{hex}"/><path d="M15.2 8.6a4.8 4.8 0 0 1 0 6.8M18 5.8a8.6 8.6 0 0 1 0 12.4" stroke="{hex}" stroke-width="1.9" stroke-linecap="round" fill="none"/>"##),
        "mute" => format!(r##"<path d="M11 5L6.5 8.8H3.5v6.4h3L11 19z" fill="{hex}"/><path d="M15.5 9.5l5 5M20.5 9.5l-5 5" stroke="{hex}" stroke-width="1.9" stroke-linecap="round" fill="none"/>"##),
        "captions" => format!(r##"<rect x="3" y="5" width="18" height="14" rx="3.6" stroke="{hex}" stroke-width="1.8" fill="none"/><path d="M10 10.2a2.3 2.3 0 1 0 0 3.6M17 10.2a2.3 2.3 0 1 0 0 3.6" stroke="{hex}" stroke-width="1.8" stroke-linecap="round" fill="none"/>"##),
        "audio" => format!(r##"<path d="M4 10v4M8 7v10M12 4v16M16 8v8M20 10v4" stroke="{hex}" stroke-width="2" stroke-linecap="round" fill="none"/>"##),
        "settings" => format!(r##"<circle cx="12" cy="12" r="3.1" stroke="{hex}" stroke-width="1.9" fill="none"/><path d="M12 2.8v2.4M12 18.8v2.4M2.8 12h2.4M18.8 12h2.4M5.5 5.5l1.7 1.7M16.8 16.8l1.7 1.7M18.5 5.5l-1.7 1.7M7.2 16.8l-1.7 1.7" stroke="{hex}" stroke-width="1.9" stroke-linecap="round" fill="none"/><circle cx="12" cy="12" r="7.2" stroke="{hex}" stroke-width="1.8" fill="none"/>"##),
        "fullscreen" => format!(r##"<path d="M8 3.5H5.5a2 2 0 0 0-2 2V8M16 3.5h2.5a2 2 0 0 1 2 2V8M8 20.5H5.5a2 2 0 0 0-2-2V16M16 20.5h2.5a2 2 0 0 0 2-2V16" stroke="{hex}" stroke-width="2" stroke-linecap="round" fill="none"/>"##),
        "shrink" => format!(r##"<path d="M4 9h5V4M20 9h-5V4M4 15h5v5M20 15h-5v5" stroke="{hex}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"##),
        "home" => format!(r##"<path d="M3.5 10.6L12 3.5l8.5 7.1V19a1.6 1.6 0 0 1-1.6 1.6h-4.2v-6H9.3v6H5.1A1.6 1.6 0 0 1 3.5 19z" stroke="{hex}" stroke-width="1.9" stroke-linejoin="round" fill="none"/>"##),
        "library" => format!(r##"<rect x="3.5" y="3.5" width="7" height="7" rx="2.2" stroke="{hex}" stroke-width="1.9" fill="none"/><rect x="13.5" y="3.5" width="7" height="7" rx="2.2" stroke="{hex}" stroke-width="1.9" fill="none"/><rect x="3.5" y="13.5" width="7" height="7" rx="2.2" stroke="{hex}" stroke-width="1.9" fill="none"/><rect x="13.5" y="13.5" width="7" height="7" rx="2.2" stroke="{hex}" stroke-width="1.9" fill="none"/>"##),
        "search" => format!(r##"<circle cx="10.8" cy="10.8" r="6.4" stroke="{hex}" stroke-width="2" fill="none"/><path d="M15.6 15.6L20.5 20.5" stroke="{hex}" stroke-width="2.2" stroke-linecap="round"/>"##),
        "plus" => format!(r##"<path d="M12 5v14M5 12h14" stroke="{hex}" stroke-width="2.2" stroke-linecap="round" fill="none"/>"##),
        "minus" => format!(r##"<path d="M5 12h14" stroke="{hex}" stroke-width="2.2" stroke-linecap="round" fill="none"/>"##),
        "folder" => format!(r##"<path d="M3 7.2A2.2 2.2 0 0 1 5.2 5h3.9l2 2.2h7.7A2.2 2.2 0 0 1 21 9.4v8.4a2.2 2.2 0 0 1-2.2 2.2H5.2A2.2 2.2 0 0 1 3 17.8z" stroke="{hex}" stroke-width="1.9" stroke-linejoin="round" fill="none"/>"##),
        "file" => format!(r##"<path d="M13.5 3H6.5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2V9z" stroke="{hex}" stroke-width="1.9" stroke-linejoin="round" fill="none"/><path d="M13.5 3v6h6" stroke="{hex}" stroke-width="1.9" stroke-linejoin="round" fill="none"/>"##),
        "check" => format!(r##"<path d="M5 12.6l4.4 4.4L19.2 7" stroke="{hex}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"##),
        "refresh" => format!(r##"<path d="M20.5 12a8.5 8.5 0 1 1-2.5-6M20.5 4v5.5H15" stroke="{hex}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"##),
        "trash" => format!(r##"<path d="M4 7h16M9.5 7V4.2h5V7M6.5 7l.9 13h9.2l.9-13M10 11v5.5M14 11v5.5" stroke="{hex}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"##),
        "clock" => format!(r##"<circle cx="12" cy="12" r="8.6" stroke="{hex}" stroke-width="1.9" fill="none"/><path d="M12 7.4V12l3.2 2" stroke="{hex}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"##),
        "star" => format!(r##"<path d="M12 3.2l2.7 5.6 6.1.8-4.5 4.3 1.1 6.1L12 17.1 6.6 20l1.1-6.1L3.2 9.6l6.1-.8z" fill="{hex}"/>"##),
        "info" => format!(r##"<circle cx="12" cy="12" r="8.8" stroke="{hex}" stroke-width="1.9" fill="none"/><path d="M12 11v5.2M12 7.7v.4" stroke="{hex}" stroke-width="2.1" stroke-linecap="round" fill="none"/>"##),
        "keyboard" => format!(r##"<rect x="2.8" y="5.5" width="18.4" height="13" rx="3" stroke="{hex}" stroke-width="1.8" fill="none"/><path d="M6.5 9.5h.2M10 9.5h.2M13.5 9.5h.2M17 9.5h.2M7.5 14h9" stroke="{hex}" stroke-width="2" stroke-linecap="round" fill="none"/>"##),
        "skip-next" => format!(r##"<path d="M5 5.5l9.5 6.5L5 18.5z" fill="{hex}"/><rect x="16.5" y="5" width="2.6" height="14" rx="1.2" fill="{hex}"/>"##),
        "skip-prev" => format!(r##"<path d="M19 5.5L9.5 12 19 18.5z" fill="{hex}"/><rect x="4.9" y="5" width="2.6" height="14" rx="1.2" fill="{hex}"/>"##),
        "download" => format!(r##"<path d="M12 3.5v11M7.5 10.5L12 15l4.5-4.5M4.5 19.5h15" stroke="{hex}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"##),
        "sparkle" => format!(r##"<path d="M11 3l1.9 5.6L18.5 10.5l-5.6 1.9L11 18l-1.9-5.6L3.5 10.5l5.6-1.9z" fill="{hex}"/><path d="M18.5 14.5l.8 2.2 2.2.8-2.2.8-.8 2.2-.8-2.2-2.2-.8 2.2-.8z" fill="{hex}"/>"##),
        "link" => format!(r##"<path d="M10 14a4.2 4.2 0 0 0 6 0l3-3a4.2 4.2 0 0 0-6-6l-1.4 1.4M14 10a4.2 4.2 0 0 0-6 0l-3 3a4.2 4.2 0 0 0 6 6l1.4-1.4" stroke="{hex}" stroke-width="1.9" stroke-linecap="round" fill="none"/>"##),
        "list" => format!(r##"<path d="M8.5 6.5H20M8.5 12H20M8.5 17.5H20M4 6.5h.2M4 12h.2M4 17.5h.2" stroke="{hex}" stroke-width="2.1" stroke-linecap="round" fill="none"/>"##),
        "film" => format!(r##"<rect x="3.5" y="4.5" width="17" height="15" rx="3" stroke="{hex}" stroke-width="1.8" fill="none"/><path d="M8 4.5v15M16 4.5v15M3.5 9.5h4.5M3.5 14.5h4.5M16 9.5h4.5M16 14.5h4.5" stroke="{hex}" stroke-width="1.6" fill="none"/>"##),
        "window-min" => format!(r##"<path d="M5 12h14" stroke="{hex}" stroke-width="2.2" stroke-linecap="round"/>"##),
        "window-max" => format!(r##"<rect x="5" y="5" width="14" height="14" rx="2.5" stroke="{hex}" stroke-width="2" fill="none"/>"##),
        "loader" => format!(r##"<path d="M12 3a9 9 0 1 0 9 9" stroke="{hex}" stroke-width="2.4" stroke-linecap="round" fill="none"/>"##),
        _ => format!(r##"<circle cx="12" cy="12" r="8" stroke="{hex}" stroke-width="2" fill="none"/>"##),
    };
    let svg_text = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">{body}</svg>"##
    );
    let bytes = svg_text.into_bytes();
    svg().data(&bytes).size(px(size)).flex_none().text_color(col(color))
}
