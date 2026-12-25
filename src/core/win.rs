//! Windows pencere yardımcıları: mpv video yüzeyi, üstte kalma, ekran dikdörtgeni.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn hwnd_from_gpui(window: &gpui::Window) -> Option<isize> {
    let handle = HasWindowHandle::window_handle(&*window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as isize),
        _ => None,
    }
}

pub fn primary_screen_rect() -> ScreenRect {
    unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN);
        let h = GetSystemMetrics(SM_CYSCREEN);
        ScreenRect { x: 0, y: 0, width: w.max(800), height: h.max(600) }
    }
}

pub fn window_rect_fullscreen() -> ScreenRect {
    primary_screen_rect()
}

pub fn window_rect_theater(screen: ScreenRect) -> ScreenRect {
    let width = (screen.width as f32 * 0.82).round() as i32;
    let height = (screen.height as f32 * 0.82).round() as i32;
    ScreenRect {
        x: screen.x + (screen.width - width) / 2,
        y: screen.y + (screen.height - height) / 2,
        width: width.max(960),
        height: height.max(600),
    }
}

/// Verilen HWND'nin istemci alanının ekran koordinatlarındaki karşılığı.
pub fn client_rect_on_screen(hwnd: isize) -> Option<ScreenRect> {
    unsafe {
        let hwnd = HWND(hwnd as *mut core::ffi::c_void);
        let mut rect = RECT::default();
        if GetClientRect(hwnd, &mut rect).is_err() {
            return None;
        }
        let mut top_left = windows::Win32::Foundation::POINT { x: 0, y: 0 };
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut top_left);
        Some(ScreenRect {
            x: top_left.x,
            y: top_left.y,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        })
    }
}

pub fn hide_window(hwnd: isize) {
    unsafe {
        let _ = ShowWindow(HWND(hwnd as *mut core::ffi::c_void), SW_HIDE);
    }
}

pub fn show_and_focus_window(hwnd: isize) {
    unsafe {
        let h = HWND(hwnd as *mut core::ffi::c_void);
        let _ = ShowWindow(h, SW_SHOW);
        let _ = SetForegroundWindow(h);
    }
}

/// GPUI penceresine nazikçe kapanma isteği gönderir (WM_CLOSE).
pub fn post_close(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
            Some(HWND(hwnd as *mut core::ffi::c_void)),
            windows::Win32::UI::WindowsAndMessaging::WM_CLOSE,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

pub fn make_topmost(hwnd: isize) {
    unsafe {
        let _ = SetWindowPos(
            HWND(hwnd as *mut core::ffi::c_void),
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

pub fn move_overlay_topmost(hwnd: isize, rect: ScreenRect) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let _ = SetWindowPos(
            HWND(hwnd as *mut core::ffi::c_void),
            Some(HWND_TOPMOST),
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
        );
    }
}

pub fn move_host_window(hwnd: isize, rect: ScreenRect) {
    unsafe {
        let _ = SetWindowPos(
            HWND(hwnd as *mut core::ffi::c_void),
            Some(HWND_TOPMOST),
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

const HOST_CLASS: &str = "VelaVideoHostWindow";

unsafe extern "system" fn host_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// mpv'nin içine çizim yapacağı, siyah, çerçevesiz, en üstte duran ana pencere.
pub fn create_video_host(rect: ScreenRect) -> Result<isize, String> {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    unsafe {
        let hinstance = GetModuleHandleW(None).map_err(|e| format!("Pencere modülü alınamadı: {e}"))?;
        let class_name = wide(HOST_CLASS);
        let already = *REGISTERED.get_or_init(|| {
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(host_wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance.into(),
                hIcon: HICON::default(),
                hCursor: HCURSOR::default(),
                hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH((5 + 1) as *mut core::ffi::c_void), // BLACK_BRUSH
                lpszMenuName: PCWSTR::null(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
            };
            RegisterClassW(&wc) != 0
        });
        if !already {
            return Err("Video yüzeyi penceresi kaydedilemedi.".into());
        }
        let title = wide("Vela Video");
        let ex_style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let style = WS_POPUP;
        let hwnd = CreateWindowExW(
            ex_style,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            style,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .map_err(|e| format!("Video yüzeyi oluşturulamadı: {e}"))?;
        let raw = hwnd.0 as isize;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        Ok(raw)
    }
}

pub fn destroy_video_host(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let _ = DestroyWindow(HWND(hwnd as *mut core::ffi::c_void));
    }
}
