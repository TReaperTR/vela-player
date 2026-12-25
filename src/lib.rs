//! Vela — Rust + GPUI ile yazılmış, cam berraklığında masaüstü video oynatıcı.

pub mod assets;
pub mod core;
pub mod ui;

use assets::VelaAssets;
use core::store::resources_dir;
use gpui::{px, size, App, AppContext as _, Bounds, TaskExt as _, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowOptions};
use gpui_platform::application;
use ui::app::VelaApp;

pub fn enable_dpi_awareness() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
        // Manifest etkin değilse bile pencereyi keskin ve fiziksel piksel koordinatlarında tut.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Fiziksel ekran boyutu ve DPI ölçeğinden mantıksal pencere konumunu hesaplar.
fn initial_window_geometry() -> (f32, f32, f32, f32) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, LOGPIXELSX, ReleaseDC};
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        let sw = GetSystemMetrics(SM_CXSCREEN).max(800) as f32;
        let sh = GetSystemMetrics(SM_CYSCREEN).max(600) as f32;
        // Ekran DC'sinden fiziksel DPI (PerMonitorV2 süreçlerde güvenilir kaynak).
        let hdc = GetDC(None);
        let dpi = if hdc.is_invalid() { 96 } else { GetDeviceCaps(Some(hdc), LOGPIXELSX) };
        if !hdc.is_invalid() {
            let _ = ReleaseDC(None, hdc);
        }
        let scale = ((dpi.max(96) as f32) / 96.0).max(1.0);
        let logical_w = sw / scale;
        let logical_h = sh / scale;
        let win_w = 1440.0_f32.min(logical_w - 48.0).max(960.0);
        let win_h = 860.0_f32.min(logical_h - 48.0).max(620.0);
        let x = ((logical_w - win_w) / 2.0).max(0.0);
        let y = ((logical_h - win_h) / 2.0).max(0.0);
        return (win_w, win_h, x, y);
    }
    #[cfg(not(windows))]
    {
        (1440.0, 860.0, 100.0, 60.0)
    }
}

pub fn run() {
    enable_dpi_awareness();
    let assets_base = resources_dir();
    application()
        .with_assets(VelaAssets { base: assets_base })
        .run(|cx: &mut App| {
            // Pencereyi ekranın fiziksel ölçeğine göre ortala (GPUI'nin varsayılan
            // ortalaması %125 ölçekte pencereyi sağa taşırabiliyor).
            let (win_w, win_h, origin_x, origin_y) = initial_window_geometry();
            let bounds = Bounds::new(gpui::point(px(origin_x), px(origin_y)), size(px(win_w), px(win_h)));
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1120.), px(720.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Vela".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_background: WindowBackgroundAppearance::Opaque,
                ..Default::default()
            };
            cx.open_window(options, |_window, cx| cx.new(VelaApp::new))
                .detach_and_log_err(cx);
            cx.activate(true);
        });
}
