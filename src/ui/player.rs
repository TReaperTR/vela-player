//! Vela oynatıcı katmanı: mpv video yüzeyinin üzerine GPUI ile çizilen şeffaf
//! kontrol, altyazı, intro ve ayar arayüzü.

use crate::core::filename::*;
use crate::core::languages::{language_label, normalize_language_code};
use crate::core::library::*;
use crate::core::metadata::{markers_from_chapters, resolve_intro_data_detached};
use crate::core::models::*;
use crate::core::mpv::{LaunchOptions, MpvController};
use crate::core::picker;
use crate::core::store::{apply_subtitle_change, Store};
use crate::core::subtitle_styles::{font_family_css, parse_hex, preset_style, PRESETS};
use crate::core::subtitles::*;
use crate::core::win::{self, ScreenRect};
use crate::ui::app::VelaApp;
use crate::ui::theme::*;
use gpui::prelude::*;
use gpui::{
    div, px, AnyElement, Div, FocusHandle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, SharedString, Task, Window,
};
use std::time::Duration;

const SPEEDS: &[f64] = &[0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

#[derive(Clone)]
pub struct LaunchData {
    pub app: gpui::Entity<VelaApp>,
    pub library_hwnd: isize,
    pub file_id: String,
    pub start_ms: i64,
    pub fullscreen: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Subtitles,
    SubtitleSearch,
    Audio,
    Settings,
    Episodes,
    Shortcuts,
}

struct Toast {
    message: String,
    until: i64,
}

struct Prepared {
    file: MediaFile,
    collection_id: String,
    title: String,
    episode_code: String,
    episode_title: String,
    matched: Option<MetadataMatch>,
    probe: MediaProbe,
    audio_tracks: Vec<AudioTrack>,
    selected_audio: Option<AudioTrack>,
    listing: SubtitleListing,
    chapter_markers: Vec<SkipMarker>,
    episode_count: usize,
}

fn prepare_media(store: &Store, file_id: &str, preferred_audio: &[String]) -> Option<Prepared> {
    let file = store.file(file_id)?.clone();
    let probe = file.probe.clone()?;
    let collections = build_collections(&store.data);
    let collection = collections.into_iter().find(|c| c.id == file.collection_id);
    let matched = store.data.matches.get(&file.collection_id).cloned();
    let title = matched.as_ref().map(|m| m.name.clone()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| file.parsed_title.clone());
    let (episode_code, episode_title, episode_count) = match &collection {
        Some(c) => {
            let ep = c.episodes.iter().find(|e| e.file.id == file.id);
            (
                ep.map(|e| if c.kind == MediaKind::Episode { e.code.clone() } else { String::new() }).unwrap_or_default(),
                ep.map(|e| e.title.clone()).unwrap_or_default(),
                c.episodes.len(),
            )
        }
        None => (String::new(), String::new(), 1),
    };
    let selected_audio = pick_audio_track(&probe, preferred_audio);
    let listing = list_subtitles(store, &file);
    let chapter_markers = markers_from_chapters(&file);
    Some(Prepared {
        file,
        collection_id: match &collection {
            Some(c) => c.id.clone(),
            None => String::new(),
        },
        title,
        episode_code,
        episode_title,
        matched,
        probe,
        audio_tracks: Vec::new(),
        selected_audio,
        listing,
        chapter_markers,
        episode_count,
    })
    .map(|mut p| {
        p.audio_tracks = p.probe.audio.clone();
        p
    })
}

fn pick_audio_track(probe: &MediaProbe, preferred: &[String]) -> Option<AudioTrack> {
    if probe.audio.is_empty() {
        return None;
    }
    for lang in preferred {
        if let Some(track) = probe.audio.iter().find(|t| normalize_language_code(&t.language) == *lang) {
            return Some(track.clone());
        }
    }
    probe.audio.iter().find(|t| t.default).or_else(|| probe.audio.first()).cloned()
}

fn pick_default_subtitle_key(listing: &SubtitleListing, preferred: &[String]) -> Option<String> {
    for lang in preferred {
        if let Some(s) = listing.installed.iter().find(|s| normalize_language_code(&s.language) == *lang) {
            return Some(format!("installed:{}", s.id));
        }
        if let Some(s) = listing.sidecars.iter().find(|s| normalize_language_code(&s.language) == *lang) {
            return Some(format!("sidecar:{}", s.id));
        }
        if let Some(s) = listing.embedded.iter().find(|s| s.supported && normalize_language_code(&s.language) == *lang) {
            return Some(format!("embedded:{}", s.stream_index));
        }
    }
    listing.embedded.iter().find(|s| s.supported && s.default).map(|s| format!("embedded:{}", s.stream_index))
}

fn load_track_sync(store: &Store, data_dir: &std::path::Path, ffmpeg: &str, file: &MediaFile, key: &str) -> Result<LoadedSubtitle, String> {
    let _ = normalize_language_code;
    if let Some(rest) = key.strip_prefix("installed:") {
        load_installed_subtitle(store, data_dir, rest)
    } else if let Some(rest) = key.strip_prefix("sidecar:") {
        load_sidecar(file, rest)
    } else if let Some(rest) = key.strip_prefix("embedded:") {
        let index: u32 = rest.parse().map_err(|_| "Altyazı izi geçersiz.".to_string())?;
        load_embedded_subtitle(store, data_dir, ffmpeg, file, index)
    } else {
        Err("Bilinmeyen altyazı kaynağı.".into())
    }
}

pub fn track_language_from_key(listing: &SubtitleListing, key: &str) -> String {
    if let Some(rest) = key.strip_prefix("installed:") {
        listing.installed.iter().find(|s| s.id == rest).map(|s| s.language.clone())
    } else if let Some(rest) = key.strip_prefix("sidecar:") {
        listing.sidecars.iter().find(|s| s.id == rest).map(|s| s.language.clone())
    } else if let Some(rest) = key.strip_prefix("embedded:") {
        let idx: u32 = rest.parse().unwrap_or(u32::MAX);
        listing.embedded.iter().find(|s| s.stream_index == idx).map(|s| s.language.clone())
    } else {
        None
    }
    .unwrap_or_else(|| "und".into())
}

pub fn all_track_keys(listing: &SubtitleListing, preferred: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for lang in preferred {
        for s in &listing.installed {
            if normalize_language_code(&s.language) == *lang {
                keys.push(format!("installed:{}", s.id));
            }
        }
        for s in &listing.sidecars {
            if normalize_language_code(&s.language) == *lang {
                keys.push(format!("sidecar:{}", s.id));
            }
        }
        for s in &listing.embedded {
            if s.supported && normalize_language_code(&s.language) == *lang {
                keys.push(format!("embedded:{}", s.stream_index));
            }
        }
    }
    for s in &listing.installed {
        let key = format!("installed:{}", s.id);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    for s in &listing.sidecars {
        let key = format!("sidecar:{}", s.id);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    for s in &listing.embedded {
        if !s.supported {
            continue;
        }
        let key = format!("embedded:{}", s.stream_index);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

fn fmt_delay(ms: i64) -> String {
    let sign = if ms >= 0 { "+" } else { "−" };
    format!("{sign}{:.1} sn", ms.abs() as f64 / 1000.0).replace('.', ",")
}

fn find_active_marker(markers: &[SkipMarker], position_ms: i64) -> Option<SkipMarker> {
    markers
        .iter()
        .filter(|m| position_ms >= m.start_ms && position_ms < m.end_ms.saturating_sub(500))
        .min_by_key(|m| (m.end_ms - position_ms).abs())
        .cloned()
}

fn subtitle_text_style(style: &SubtitleStyle, window_width: f32) -> (f32, f32, f32) {
    let scale = (window_width / 1440.0).clamp(0.72, 1.45);
    (style.font_size_px * scale, style.line_height * style.font_size_px * scale, scale)
}

/// Altyazı metnini kontur + gölge katmanlarıyla birlikte kurar.
fn cue_text_element(text: &str, style: &SubtitleStyle, window_width: f32, max_width: f32) -> Div {
    let (font_size, line_height, scale) = subtitle_text_style(style, window_width);
    let weight = match style.font_weight {
        w if w >= 700 => FontWeight::BOLD,
        w if w >= 600 => FontWeight::SEMIBOLD,
        w if w >= 500 => FontWeight::MEDIUM,
        _ => FontWeight::NORMAL,
    };
    let family = font_family_css(&style.font_family);
    let main_color = parse_hex(&style.color);
    let display_text = if style.uppercase { text.to_uppercase() } else { text.to_string() };
    let outline = style.outline_width * scale;
    let shadow = style.shadow_strength * scale;
    let make_layer = |color: u32| {
        div()
            .w_full()
            .text_center()
            .text_size(px(font_size))
            .line_height(px(line_height))
            .font_family(family)
            .font_weight(weight)
            .text_color(col(color))
            .child(display_text.clone())
    };
    let mut stack = div().relative().w_full();
    if outline > 0.05 {
        let steps = [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-0.75, -0.75), (0.75, -0.75), (-0.75, 0.75), (0.75, 0.75)];
        for (dx, dy) in steps {
            stack = stack.child(
                div()
                    .absolute()
                    .top(px(dy * outline))
                    .left(px(dx * outline))
                    .w_full()
                    .child(make_layer(parse_hex(&style.outline_color))),
            );
        }
    }
    if shadow > 0.08 {
        for factor in [1.0_f32, 0.55] {
            stack = stack.child(
                div()
                    .absolute()
                    .top(px(shadow * 2.2 * factor))
                    .left(px(0.))
                    .w_full()
                    .opacity(0.55 * factor)
                    .child(make_layer(0x000000)),
            );
        }
    }
    stack = stack.child(div().relative().child(make_layer(main_color)));
    let boxed = style.background_style != "none";
    let pad_x = if boxed { font_size * 0.52 } else { 0.0 };
    let pad_y = if boxed { if style.background_style == "box" { font_size * 0.24 } else { font_size * 0.14 } } else { 0.0 };
    let radius = if boxed { style.background_radius_px * scale } else { 0.0 };
    div()
        .max_w(px(max_width))
        .px(px(pad_x))
        .py(px(pad_y))
        .rounded(px(radius))
        .bg(if boxed { a(0x000000, style.background_opacity) } else { a(0x000000, 0.0) })
        .child(stack)
}

pub struct PlayerView {
    focus_handle: FocusHandle,
    app: gpui::Entity<VelaApp>,
    library_hwnd: isize,
    overlay_hwnd: isize,
    mpv_path: String,
    ffmpeg_path: String,
    data_dir: std::path::PathBuf,

    file: MediaFile,
    collection_id: String,
    title: String,
    episode_code: String,
    episode_title: String,
    matched: Option<MetadataMatch>,
    probe: MediaProbe,
    duration_ms: i64,
    episode_count: usize,

    mpv: Option<MpvController>,
    playing: bool,
    buffering: bool,
    position_ms: i64,
    ended: bool,
    error: Option<String>,
    seek_settle_until: i64,

    volume: f32,
    muted: bool,
    speed: f64,
    audio_tracks: Vec<AudioTrack>,
    selected_audio: u32,

    rect: ScreenRect,
    screen: ScreenRect,
    fullscreen: bool,

    controls_visible: bool,
    last_activity_ms: i64,
    window_size: (f32, f32),

    panel: Option<Panel>,
    scrubbing: bool,
    scrub_ms: i64,
    hover_frac: Option<f32>,

    listing: SubtitleListing,
    loaded_subtitles: Vec<LoadedSubtitle>,
    selected_subtitle: Option<String>,
    last_subtitle_key: Option<String>,
    subtitle_delay_ms: i64,
    subtitle_loading: bool,

    search_response: Option<SubtitleSearchResponse>,
    search_seq: u64,
    searching: bool,
    search_include_all: bool,
    downloading_id: Option<String>,
    importing_subtitle: bool,

    markers: Vec<SkipMarker>,
    chapter_markers: Vec<SkipMarker>,
    skipped_starts: Vec<i64>,

    last_progress_save_ms: i64,
    toast: Option<Toast>,
    _ticker: Task<()>,
}

impl PlayerView {
    pub fn new(cx: &mut Context<Self>, window: &mut Window, launch: LaunchData) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        let overlay_hwnd = win::hwnd_from_gpui(window).unwrap_or(0);
        let screen = win::primary_screen_rect();
        let rect = screen;
        let (store_snapshot, mpv_path, ffmpeg_path, app_data_dir) = launch.app.read_with(cx, |app, _| {
            (app.store.clone(), app.mpv_path.clone(), app.ffmpeg_path.clone(), app.data_dir.clone())
        });
        let settings = store_snapshot.data.settings.clone();
        let prepared = prepare_media(&store_snapshot, &launch.file_id, &settings.preferred_audio_languages).expect("launch file with probe");
        let listing = prepared.listing.clone();
        // Varsayılan altyazıyı burada çıkarmayız: ffmpeg gömülü altyazıyı
        // çıkarırken büyük dosyada arayüz donmasın diye yükleme arka planda yapılır.
        let default_subtitle_key = pick_default_subtitle_key(&listing, &settings.preferred_subtitle_languages);
        // Overlay'i tam ekran, en üstte konumlandır.
        if overlay_hwnd != 0 {
            win::move_overlay_topmost(overlay_hwnd, rect);
        }
        let mut view = Self {
            focus_handle,
            app: launch.app.clone(),
            library_hwnd: launch.library_hwnd,
            overlay_hwnd,
            mpv_path,
            ffmpeg_path,
            data_dir: app_data_dir,
            file: prepared.file.clone(),
            collection_id: prepared.collection_id.clone(),
            title: prepared.title.clone(),
            episode_code: prepared.episode_code.clone(),
            episode_title: prepared.episode_title.clone(),
            matched: prepared.matched.clone(),
            probe: prepared.probe.clone(),
            duration_ms: prepared.probe.duration_ms.max(1),
            episode_count: prepared.episode_count,
            mpv: None,
            playing: true,
            buffering: true,
            position_ms: launch.start_ms,
            ended: false,
            error: None,
            seek_settle_until: 0,
            volume: settings.volume,
            muted: settings.muted,
            speed: settings.playback_rate,
            audio_tracks: prepared.audio_tracks.clone(),
            selected_audio: prepared.selected_audio.as_ref().map(|t| t.stream_index).unwrap_or(0),
            rect,
            screen,
            fullscreen: launch.fullscreen,
            controls_visible: true,
            last_activity_ms: unix_now(),
            window_size: (screen.width as f32, screen.height as f32),
            panel: None,
            scrubbing: false,
            scrub_ms: launch.start_ms,
            hover_frac: None,
            listing,
            loaded_subtitles: Vec::new(),
            selected_subtitle: None,
            last_subtitle_key: None,
            subtitle_delay_ms: 0,
            subtitle_loading: false,
            search_response: None,
            search_seq: 0,
            searching: false,
            search_include_all: false,
            downloading_id: None,
            importing_subtitle: false,
            markers: prepared.chapter_markers.clone(),
            chapter_markers: prepared.chapter_markers.clone(),
            skipped_starts: Vec::new(),
            last_progress_save_ms: unix_now(),
            toast: None,
            _ticker: Task::ready(()),
        };
        view.launch_engine(launch.start_ms, cx);
        view.spawn_intro_fetch(&store_snapshot, cx);

        // 33 ms'lik kalp atışı: ilerleme, intro fırsatı, otomatik kontrol gizleme.
        let ticker = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(33)).await;
                if this.update(cx, |this, cx| this.on_tick(cx)).is_err() {
                    break;
                }
            }
        });
        view._ticker = ticker;
        // Tercih edilen dilde bir altyazı varsa arka planda hazırlanmak üzere seç.
        if let Some(key) = default_subtitle_key {
            view.select_subtitle(Some(key), cx);
        }
        view
    }

    fn spawn_intro_fetch(&mut self, store_snapshot: &Store, cx: &mut Context<Self>) {
        let can_online = self
            .matched
            .as_ref()
            .map(|m| m.provider == "cinemeta" && m.id.starts_with("tt") && (m.media_type == "movie" || (self.file.kind == MediaKind::Episode && self.file.season.is_some() && self.file.episode.is_some())))
            .unwrap_or(false);
        if !can_online {
            self.markers = self.chapter_markers.clone();
            return;
        }
        let store = store_snapshot.clone();
        let file = self.file.clone();
        let file_id = self.file.id.clone();
        let matched = self.matched.clone();
        cx.spawn(async move |this, cx| {
            let resolution = cx
                .background_executor()
                .spawn(async move { resolve_intro_data_detached(&store, &file, matched.as_ref(), false) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Bu arada başka bölüme geçildiyse eski bölümün işaretlerini yazma.
                if this.file.id != file_id {
                    return;
                }
                this.markers = resolution.data.markers;
                // Önbellek yalnızca canlı kayıt defterine, arayüz iş parçacığında işlenir;
                // arka plan görevi diske hiç yazmadığı için oynatma ilerlemesini ezemez.
                if let Some(entry) = resolution.cache_entry {
                    this.app.update(cx, |app, cx| {
                        app.store.data.intro_cache.insert(entry.key.clone(), entry);
                        app.store.save();
                        cx.notify();
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn selected_audio_track(&self) -> Option<AudioTrack> {
        self.audio_tracks.iter().find(|t| t.stream_index == self.selected_audio).cloned()
    }

    fn launch_engine(&mut self, start_ms: i64, cx: &mut Context<Self>) {
        self.mpv = None; // eski moturu durdur
        let options = LaunchOptions {
            mpv_path: self.mpv_path.clone(),
            file: self.file.clone(),
            start_ms,
            audio: self.selected_audio_track(),
            volume: self.volume,
            muted: self.muted,
            speed: self.speed,
            rect: self.rect,
        };
        match MpvController::launch(options) {
            Ok(controller) => {
                self.mpv = Some(controller);
                self.playing = true;
                self.buffering = true;
                self.ended = false;
                self.error = None;
                self.position_ms = start_ms;
                self.last_activity_ms = unix_now();
                if self.overlay_hwnd != 0 {
                    win::make_topmost(self.overlay_hwnd);
                }
            }
            Err(error) => {
                self.mpv = None;
                self.error = Some(error);
                self.buffering = false;
                self.playing = false;
            }
        }
        let _ = cx;
    }

    fn settings(&self, cx: &mut Context<Self>) -> Settings {
        self.app.read_with(cx, |app, _| app.store.data.settings.clone())
    }

    fn toast(&mut self, cx: &mut Context<Self>, message: impl Into<String>) {
        self.toast = Some(Toast { message: message.into(), until: unix_now() + 1900 });
        cx.notify();
    }

    fn note_activity(&mut self) {
        self.last_activity_ms = unix_now();
        self.controls_visible = true;
    }

    fn persist_progress(&mut self, finished: bool, cx: &mut Context<Self>) {
        let media_id = self.file.id.clone();
        let duration = self.duration_ms;
        let position = if finished { duration } else { self.position_ms.clamp(0, duration) };
        self.app.update(cx, |app, cx| {
            if app.store.data.files.iter().any(|f| f.id == media_id) {
                app.store.data.progress.insert(
                    media_id,
                    WatchProgress { position_ms: position, duration_ms: duration, updated_at: unix_now(), finished },
                );
                app.store.save();
                let _ = cx;
            }
        });
        self.last_progress_save_ms = unix_now();
    }

    /// Kullanıcı oynatıcı penceresini doğrudan kapatırsa (Alt+F4, görev çubuğu):
    /// ilerlemeyi kaydet, mpv'yi durdur ve gizli kalan kütüphaneyi geri getir.
    pub fn on_external_close(&mut self, cx: &mut Context<Self>) {
        // Bitiş kaydı zaten "tamamlandı" olarak yazıldıysa onu ezme; yine de
        // kütüphanenin görünür olduğundan emin ol.
        if !self.ended {
            self.persist_progress(false, cx);
        }
        self.mpv = None;
        if self.library_hwnd != 0 {
            win::show_and_focus_window(self.library_hwnd);
        }
        self.app.update(cx, |app, cx| {
            app.reload();
            cx.notify();
        });
    }

    fn exit_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let finished = self.ended;
        self.persist_progress(finished, cx);
        self.mpv = None;
        if self.library_hwnd != 0 {
            win::show_and_focus_window(self.library_hwnd);
        }
        self.app.update(cx, |app, cx| {
            app.reload();
            cx.notify();
        });
        window.remove_window();
    }

    fn toggle_play(&mut self, cx: &mut Context<Self>) {
        self.note_activity();
        if let Some(mpv) = &self.mpv {
            let next_paused = self.playing;
            mpv.set_pause(next_paused);
            self.playing = !next_paused;
        }
        cx.notify();
    }

    fn seek_to(&mut self, target_ms: i64, cx: &mut Context<Self>) {
        let target = target_ms.clamp(0, (self.duration_ms - 200).max(0));
        if let Some(mpv) = &self.mpv {
            mpv.seek(target);
        }
        self.position_ms = target;
        self.scrub_ms = target;
        self.ended = false;
        self.skipped_starts.clear();
        self.seek_settle_until = unix_now() + 300;
        self.note_activity();
        cx.notify();
    }

    fn seek_relative(&mut self, delta_ms: i64, cx: &mut Context<Self>) {
        let target = (self.position_ms + delta_ms).clamp(0, (self.duration_ms - 200).max(0));
        self.seek_to(target, cx);
        let secs = delta_ms / 1000;
        self.toast(cx, format!("{} sn {}", secs.abs(), if delta_ms >= 0 { "ileri" } else { "geri" }));
    }

    fn change_volume(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.volume = (self.volume + delta).clamp(0.0, 1.0);
        if self.volume > 0.0 && self.muted {
            self.muted = false;
            if let Some(mpv) = &self.mpv {
                mpv.set_mute(false);
            }
        }
        if let Some(mpv) = &self.mpv {
            mpv.set_volume(self.volume);
        }
        let (v, m) = (self.volume, self.muted);
        self.app.update(cx, |app, cx| {
            app.store.data.settings.volume = v;
            app.store.data.settings.muted = m;
            app.store.save();
            let _ = cx;
        });
        self.toast(cx, format!("Ses %{}", (self.volume * 100.0).round() as i32));
    }

    fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.muted = !self.muted;
        if let Some(mpv) = &self.mpv {
            mpv.set_mute(self.muted);
        }
        let m = self.muted;
        self.app.update(cx, |app, cx| {
            app.store.data.settings.muted = m;
            app.store.save();
            let _ = cx;
        });
        self.toast(cx, if self.muted { "Ses kapatıldı" } else { "Ses açıldı" });
    }

    fn set_speed(&mut self, speed: f64, cx: &mut Context<Self>) {
        self.speed = speed.clamp(0.25, 3.0);
        if let Some(mpv) = &self.mpv {
            mpv.set_speed(self.speed);
        }
        let s = self.speed;
        self.app.update(cx, |app, cx| {
            app.store.data.settings.playback_rate = s;
            app.store.save();
            let _ = cx;
        });
        self.toast(cx, format!("Hız {}×", format_speed(self.speed)));
        cx.notify();
    }

    fn change_speed(&mut self, direction: i32, cx: &mut Context<Self>) {
        let mut index = SPEEDS.iter().position(|s| (s - self.speed).abs() < 0.01).unwrap_or(2) as i32;
        index = (index + direction).clamp(0, SPEEDS.len() as i32 - 1);
        self.set_speed(SPEEDS[index as usize], cx);
    }

    fn toggle_fullscreen(&mut self, cx: &mut Context<Self>) {
        self.fullscreen = !self.fullscreen;
        let rect = if self.fullscreen { self.screen } else { win::window_rect_theater(self.screen) };
        self.rect = rect;
        if let Some(mpv) = &self.mpv {
            mpv.set_rect(rect);
        }
        if self.overlay_hwnd != 0 {
            win::move_overlay_topmost(self.overlay_hwnd, rect);
        }
        let _ = cx;
    }

    fn select_audio(&mut self, stream_index: u32, cx: &mut Context<Self>) {
        let Some(track) = self.audio_tracks.iter().find(|t| t.stream_index == stream_index).cloned() else { return };
        self.selected_audio = stream_index;
        if let Some(mpv) = &self.mpv {
            mpv.set_audio(stream_index);
        }
        let label = audio_track_label(&track);
        self.toast(cx, format!("Ses parçası: {label}"));
        cx.notify();
    }

    fn cycle_audio(&mut self, cx: &mut Context<Self>) {
        if self.audio_tracks.is_empty() {
            return;
        }
        let index = self.audio_tracks.iter().position(|t| t.stream_index == self.selected_audio).unwrap_or(0);
        let next = self.audio_tracks[(index + 1) % self.audio_tracks.len()].stream_index;
        self.select_audio(next, cx);
    }

    fn refresh_listing(&mut self, cx: &mut Context<Self>) {
        self.listing = self.app.read_with(cx, |app, _| list_subtitles(&app.store, &self.file));
    }

    fn select_subtitle(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        self.note_activity();
        let Some(key) = key else {
            self.selected_subtitle = None;
            self.subtitle_loading = false;
            cx.notify();
            return;
        };
        if self.loaded_subtitles.iter().any(|s| s.track_key == key) {
            self.selected_subtitle = Some(key.clone());
            self.last_subtitle_key = Some(key);
            self.subtitle_loading = false;
            cx.notify();
            return;
        }
        // Yükleniyor: arka planda çıkar/oku. Sonuç, başka bölüme geçildiyse yok sayılır.
        self.subtitle_loading = true;
        self.selected_subtitle = Some(key.clone());
        self.last_subtitle_key = Some(key.clone());
        cx.notify();
        let store = self.app.read_with(cx, |app, _| app.store.clone());
        let dir = self.data_dir.clone();
        let ffmpeg = self.ffmpeg_path.clone();
        let file = self.file.clone();
        let file_id = self.file.id.clone();
        let key_for_task = key.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { load_track_sync(&store, &dir, &ffmpeg, &file, &key_for_task) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.file.id != file_id {
                    return;
                }
                this.subtitle_loading = false;
                match result {
                    Ok(track) => {
                        if !this.loaded_subtitles.iter().any(|s| s.track_key == track.track_key) {
                            this.loaded_subtitles.push(track);
                        }
                        if this.selected_subtitle.as_deref() == Some(key.as_str()) {
                            this.toast(cx, "Altyazı hazır.");
                        }
                    }
                    Err(error) => {
                        if this.selected_subtitle.as_deref() == Some(key.as_str()) {
                            this.selected_subtitle = None;
                            this.toast(cx, format!("Altyazı yüklenemedi: {error}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_subtitles(&mut self, cx: &mut Context<Self>) {
        if self.selected_subtitle.is_some() {
            let current = self.selected_subtitle.clone();
            self.last_subtitle_key = current;
            self.select_subtitle(None, cx);
            self.toast(cx, "Altyazı kapatıldı");
        } else {
            let preferred = self.settings(cx).preferred_subtitle_languages;
            let key = self.last_subtitle_key.clone().or_else(|| {
                let keys = all_track_keys(&self.listing, &preferred);
                keys.first().cloned()
            });
            if let Some(key) = key {
                self.select_subtitle(Some(key), cx);
                self.toast(cx, "Altyazı açıldı");
            } else {
                self.toast(cx, "Bu yapım için kullanılabilir altyazı yok");
            }
        }
    }

    fn cycle_subtitles(&mut self, cx: &mut Context<Self>) {
        let preferred = self.settings(cx).preferred_subtitle_languages;
        let keys = all_track_keys(&self.listing, &preferred);
        if keys.is_empty() {
            self.toast(cx, "Kullanılabilir altyazı yok");
            return;
        }
        let next = match &self.selected_subtitle {
            None => keys[0].clone(),
            Some(current) => {
                let index = keys.iter().position(|k| k == current);
                match index {
                    Some(i) if i + 1 < keys.len() => keys[i + 1].clone(),
                    _ => {
                        self.select_subtitle(None, cx);
                        self.toast(cx, "Altyazı: Kapalı");
                        return;
                    }
                }
            }
        };
        let lang = track_language_from_key(&self.listing, &next);
        let short = subtitle_track_short_label(&self.listing, &next, &lang);
        self.select_subtitle(Some(next), cx);
        self.toast(cx, format!("Altyazı: {short}"));
    }

    fn change_subtitle_delay(&mut self, delta_ms: i64, cx: &mut Context<Self>) {
        self.subtitle_delay_ms = (self.subtitle_delay_ms + delta_ms).clamp(-30_000, 30_000);
        let msg = if self.subtitle_delay_ms == 0 {
            "Altyazı gecikmesi sıfırlandı".to_string()
        } else if delta_ms >= 0 {
            format!("Altyazı {} daha geç görünecek", fmt_delay(self.subtitle_delay_ms))
        } else {
            format!("Altyazı {} daha erken görünecek", fmt_delay(self.subtitle_delay_ms))
        };
        self.toast(cx, msg);
    }

    fn active_marker(&self) -> Option<SkipMarker> {
        find_active_marker(&self.markers, self.position_ms)
    }

    fn skip_active_marker(&mut self, cx: &mut Context<Self>) {
        let Some(marker) = self.active_marker() else {
            return;
        };
        self.skipped_starts.push(marker.start_ms);
        self.seek_to(marker.end_ms, cx);
        self.toast(cx, if marker.kind == "credits" { "Kapanış atlandı" } else { "İntro atlandı" });
    }

    fn collection_episode_nav(&self, cx: &mut Context<Self>, forward: bool) -> Option<EpisodeView> {
        let cid = self.collection_id.clone();
        let file_id = self.file.id.clone();
        self.app.read_with(cx, |app, _| {
            let collection = app.collections.iter().find(|c| c.id == cid)?;
            let ep = if forward { next_episode(collection, &file_id) } else { previous_episode(collection, &file_id) }?;
            Some(ep.clone())
        })
    }

    fn goto_episode(&mut self, file_id: &str, cx: &mut Context<Self>) -> bool {
        if !self.ended {
            self.persist_progress(false, cx);
        }
        let settings = self.settings(cx);
        let store_snapshot = self.app.read_with(cx, |app, _| app.store.clone());
        let Some(prepared) = prepare_media(&store_snapshot, file_id, &settings.preferred_audio_languages) else {
            self.toast(cx, "Bölüm açılamadı: medya bilgisi okunamadı.");
            return false;
        };
        let listing = prepared.listing.clone();
        let default_subtitle_key = pick_default_subtitle_key(&listing, &settings.preferred_subtitle_languages);
        let start_ms = store_snapshot
            .data
            .progress
            .get(file_id)
            .filter(|p| {
                let d = prepared.probe.duration_ms;
                is_in_progress(Some(p), d)
            })
            .map(|p| p.position_ms)
            .unwrap_or(0);
        self.file = prepared.file.clone();
        self.collection_id = prepared.collection_id.clone();
        self.title = prepared.title.clone();
        self.episode_code = prepared.episode_code.clone();
        self.episode_title = prepared.episode_title.clone();
        self.matched = prepared.matched.clone();
        self.duration_ms = prepared.probe.duration_ms.max(1);
        self.probe = prepared.probe.clone();
        self.episode_count = prepared.episode_count;
        self.audio_tracks = prepared.audio_tracks.clone();
        self.selected_audio = prepared.selected_audio.as_ref().map(|t| t.stream_index).unwrap_or(0);
        self.listing = listing;
        self.loaded_subtitles.clear();
        self.selected_subtitle = None;
        self.last_subtitle_key = None;
        self.subtitle_loading = false;
        // Önceki bölümden kalan arama/indirme/içe aktarma durumları yeni bölüme taşınmaz.
        self.search_response = None;
        self.searching = false;
        self.downloading_id = None;
        self.importing_subtitle = false;
        self.chapter_markers = prepared.chapter_markers.clone();
        self.markers = prepared.chapter_markers.clone();
        self.skipped_starts.clear();
        self.ended = false;
        self.error = None;
        self.panel = None;
        self.position_ms = start_ms;
        self.controls_visible = true;
        self.last_activity_ms = unix_now();
        self.launch_engine(start_ms, cx);
        self.spawn_intro_fetch(&store_snapshot, cx);
        // Varsayılan altyazı arka planda hazırlanır; büyük dosyada geçiş donmaz.
        if let Some(key) = default_subtitle_key {
            self.select_subtitle(Some(key), cx);
        }
        let msg = if self.episode_title.is_empty() {
            format!("Şimdi: {}", self.title)
        } else {
            format!("Şimdi: {} · {}", self.episode_code, self.episode_title)
        };
        self.toast(cx, msg);
        cx.notify();
        true
    }

    fn next_episode(&mut self, cx: &mut Context<Self>) {
        if let Some(ep) = self.collection_episode_nav(cx, true) {
            self.goto_episode(&ep.file.id, cx);
        } else {
            self.toast(cx, "Sonraki bölüm yok");
        }
    }

    fn previous_episode(&mut self, cx: &mut Context<Self>) {
        if let Some(ep) = self.collection_episode_nav(cx, false) {
            self.goto_episode(&ep.file.id, cx);
        } else {
            self.toast(cx, "Önceki bölüm yok");
        }
    }

    fn run_subtitle_search(&mut self, include_all: bool, cx: &mut Context<Self>) {
        self.search_seq = self.search_seq.wrapping_add(1);
        let sequence = self.search_seq;
        self.search_include_all = include_all;
        self.searching = true;
        self.search_response = None;
        cx.notify();
        let store = self.app.read_with(cx, |app, _| app.store.clone());
        let file = self.file.clone();
        let file_id = self.file.id.clone();
        let matched = self.matched.clone();
        let langs = self.settings(cx).preferred_subtitle_languages;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { search_subtitles(&store, &file, matched.as_ref(), Some(&langs), include_all) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Geç gelen eski bir arama, yeni aramanın veya yeni bölümün sonucunu ezmesin.
                if this.file.id != file_id || this.search_seq != sequence {
                    return;
                }
                this.searching = false;
                this.search_response = Some(result);
                cx.notify();
            });
        })
        .detach();
    }

    fn download_candidate(&mut self, candidate: SubtitleCandidate, cx: &mut Context<Self>) {
        if self.downloading_id.is_some() {
            return;
        }
        self.downloading_id = Some(candidate.id.clone());
        cx.notify();
        let api_key = self.settings(cx).effective_api_key();
        let file_id = self.file.id.clone();
        let dir = self.data_dir.clone();
        let candidate_for_task = candidate.clone();
        cx.spawn(async move |this, cx| {
            // Ağ işi yalnızca içerik indirir; canlı kayıt defterine dokunmaz.
            let result = cx
                .background_executor()
                .spawn(async move { download_subtitle_content(&api_key, &candidate_for_task) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.file.id != file_id {
                    // Bu sırada başka bölüme geçildi; eski indirmeyi yeni bölüme uygulama.
                    return;
                }
                this.downloading_id = None;
                match result {
                    Ok(downloaded) => {
                        let label = downloaded_subtitle_label(&candidate);
                        let installed = this.app.update(cx, |app, cx| {
                            let Some(media_file) = app.store.file(&file_id).cloned() else {
                                return Err("Dosya kütüphanede bulunamadı.".to_string());
                            };
                            let loaded = persist_installed_subtitle(
                                &mut app.store,
                                &dir,
                                &media_file,
                                &label,
                                &candidate.language,
                                &downloaded.content,
                                "download",
                                Some(&candidate.provider),
                                Some(&candidate.title),
                            )?;
                            app.reload();
                            cx.notify();
                            Ok(loaded)
                        });
                        match installed {
                            Ok(loaded) => {
                                this.refresh_listing(cx);
                                this.selected_subtitle = Some(loaded.track_key.clone());
                                this.last_subtitle_key = Some(loaded.track_key.clone());
                                this.loaded_subtitles.retain(|s| s.track_key != loaded.track_key);
                                this.loaded_subtitles.push(loaded);
                                this.panel = Some(Panel::Subtitles);
                                this.toast(cx, "Altyazı indirildi ve seçildi.");
                            }
                            Err(error) => this.toast(cx, format!("Altyazı kaydedilemedi: {error}")),
                        }
                    }
                    Err(error) => this.toast(cx, format!("İndirilemedi: {error}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_subtitle(&mut self, cx: &mut Context<Self>) {
        if self.importing_subtitle {
            return;
        }
        self.importing_subtitle = true;
        cx.notify();
        let file_id = self.file.id.clone();
        let dir = self.data_dir.clone();
        cx.spawn(async move |this, cx| {
            let picked = cx.background_executor().spawn(async { picker::pick_subtitle_file() }).await;
            let Some(source_path) = picked else {
                let _ = this.update(cx, |this, cx| {
                    if this.file.id == file_id {
                        this.importing_subtitle = false;
                        cx.notify();
                    }
                });
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move { read_imported_subtitle_file(std::path::Path::new(&source_path)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.file.id != file_id {
                    return;
                }
                this.importing_subtitle = false;
                match result {
                    Ok(imported) => {
                        let installed = this.app.update(cx, |app, cx| {
                            let Some(media_file) = app.store.file(&file_id).cloned() else {
                                return Err("Dosya kütüphanede bulunamadı.".to_string());
                            };
                            let loaded = persist_installed_subtitle(
                                &mut app.store,
                                &dir,
                                &media_file,
                                &imported.label,
                                &imported.language,
                                &imported.content,
                                "file",
                                Some("local"),
                                Some(&imported.file_name),
                            )?;
                            app.reload();
                            cx.notify();
                            Ok(loaded)
                        });
                        match installed {
                            Ok(loaded) => {
                                this.refresh_listing(cx);
                                this.selected_subtitle = Some(loaded.track_key.clone());
                                this.last_subtitle_key = Some(loaded.track_key.clone());
                                this.loaded_subtitles.retain(|s| s.track_key != loaded.track_key);
                                this.loaded_subtitles.push(loaded);
                                this.panel = Some(Panel::Subtitles);
                                this.toast(cx, "Altyazı dosyası eklendi.");
                            }
                            Err(error) => this.toast(cx, format!("Altyazı eklenemedi: {error}")),
                        }
                    }
                    Err(error) => this.toast(cx, format!("Altyazı eklenemedi: {error}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_installed(&mut self, installed_id: String, cx: &mut Context<Self>) {
        let mut store = self.app.read_with(cx, |app, _| app.store.clone());
        let dir = self.data_dir.clone();
        let removed = delete_installed_subtitle(&mut store, &dir, &installed_id);
        if removed {
            self.app.update(cx, |app, cx| {
                app.store = store;
                app.reload();
                cx.notify();
            });
            let key = format!("installed:{installed_id}");
            self.loaded_subtitles.retain(|s| s.track_key != key);
            if self.selected_subtitle.as_deref() == Some(key.as_str()) {
                self.selected_subtitle = None;
            }
            if self.last_subtitle_key.as_deref() == Some(key.as_str()) {
                self.last_subtitle_key = None;
            }
            self.refresh_listing(cx);
            self.toast(cx, "İndirilen altyazı kaldırıldı.");
        }
    }

    fn change_subtitle_style(&mut self, preset: Option<&str>, field: Option<(&str, &str)>, cx: &mut Context<Self>) {
        let preset_owned = preset.map(str::to_string);
        let field_owned = field.map(|(k, v)| (k.to_string(), v.to_string()));
        self.app.update(cx, |app, cx| {
            let current = app.store.data.settings.subtitles.clone();
            let next = apply_subtitle_change(
                &current,
                preset_owned.as_deref(),
                field_owned.as_ref().map(|(k, v)| (k.as_str(), v.as_str())),
            );
            app.store.data.settings.subtitles = next;
            app.store.save();
            cx.notify();
        });
        cx.notify();
    }

    fn toggle_setting(&mut self, which: &str, cx: &mut Context<Self>) {
        let which = which.to_string();
        self.app.update(cx, |app, cx| {
            match which.as_str() {
                "auto_skip" => app.store.data.settings.auto_skip_intro = !app.store.data.settings.auto_skip_intro,
                "auto_next" => app.store.data.settings.auto_next_episode = !app.store.data.settings.auto_next_episode,
                _ => {}
            }
            app.store.save();
            cx.notify();
        });
        cx.notify();
    }

    /// Oynatma bittiğinde çalışır: ilerlemeyi "tamamlandı" olarak kaydeder,
    /// otomatik sonraki bölüm açıksa sıradakine geçer, aksi halde kütüphaneye döner.
    fn finish_playback(&mut self, cx: &mut Context<Self>) {
        if self.ended {
            return;
        }
        self.ended = true;
        self.playing = false;
        self.controls_visible = true;
        self.panel = None;
        self.position_ms = self.duration_ms;
        self.skipped_starts.clear();
        let settings = self.settings(cx);
        self.persist_progress(true, cx);
        let next = if settings.auto_next_episode { self.collection_episode_nav(cx, true) } else { None };
        self.mpv = None;
        if let Some(ep) = next {
            let next_id = ep.file.id.clone();
            // Sıradaki bölüm açılamazsa kütüphaneye dönüş akışına düş.
            if self.goto_episode(&next_id, cx) {
                return;
            }
        }
        if self.library_hwnd != 0 {
            win::show_and_focus_window(self.library_hwnd);
        }
        self.app.update(cx, |app, cx| {
            app.reload();
            cx.notify();
        });
        if self.overlay_hwnd != 0 {
            win::post_close(self.overlay_hwnd);
        }
    }

    fn on_tick(&mut self, cx: &mut Context<Self>) {
        let now = unix_now();
        let mut changed = false;
        let mut status_snapshot = None;
        if let Some(mpv) = &self.mpv {
            if let Ok(status) = mpv.status.lock() {
                status_snapshot = Some(status.clone());
            }
        }
        if let Some(status) = status_snapshot {
            if let Some(error) = status.error.clone() {
                if self.error.as_deref() != Some(error.as_str()) {
                    self.error = Some(error);
                    self.playing = false;
                    self.buffering = false;
                    changed = true;
                }
            } else if self.error.is_some() {
                self.error = None;
            }
            let pos = (status.time_pos * 1000.0).round() as i64;
            if !self.ended && now >= self.seek_settle_until && !self.scrubbing && (pos - self.position_ms).abs() >= 15 {
                self.position_ms = pos.clamp(0, self.duration_ms);
                changed = true;
            }
            if !self.ended {
                let paused_now = status.paused;
                if !status.eof && self.playing == paused_now && self.position_ms > 0 && now >= self.seek_settle_until {
                    // mpv'nin gerçek duraklatma durumunu yansıt.
                    self.playing = !paused_now;
                    changed = true;
                }
            }
            if status.buffering != self.buffering && !status.eof && !self.ended {
                self.buffering = status.buffering || (status.time_pos < 0.05 && self.playing && status.duration <= 0.0);
                changed = true;
            }
            if status.loaded && self.buffering && status.time_pos > 0.01 {
                self.buffering = false;
                changed = true;
            }
            // mpv EOF'tan önce duraklama bildirse bile bitiş kararı EOF'u görür.
            if crate::core::playback::should_finish_playback(
                status.eof,
                self.playing,
                self.error.is_some(),
                self.ended,
                now >= self.seek_settle_until,
                self.duration_ms,
                pos,
            ) {
                self.finish_playback(cx);
                return;
            }
        }
        // Otomatik intro atlama
        if !self.ended && self.playing && now >= self.seek_settle_until {
            let settings = self.settings(cx);
            if settings.auto_skip_intro {
                if let Some(marker) = self.active_marker() {
                    if marker.kind == "intro" && !self.skipped_starts.contains(&marker.start_ms) && self.position_ms + 900 < marker.end_ms {
                        self.skipped_starts.push(marker.start_ms);
                        let end = marker.end_ms;
                        if let Some(mpv) = &self.mpv {
                            mpv.seek(end);
                        }
                        self.position_ms = end;
                        self.seek_settle_until = now + 300;
                        self.toast(cx, "İntro otomatik atlandı");
                        changed = true;
                    }
                }
            }
        }
        // Kontrolleri gizle
        if self.controls_visible && self.panel.is_none() && !self.ended && self.playing && now - self.last_activity_ms > 2800 {
            self.controls_visible = false;
            changed = true;
        }
        if let Some(toast) = &self.toast {
            if now >= toast.until {
                self.toast = None;
                changed = true;
            }
        }
        // 5 saniyede bir ilerlemeyi kaydet
        if !self.ended && self.playing && now - self.last_progress_save_ms >= 5000 {
            self.persist_progress(false, cx);
        }
        if changed {
            cx.notify();
        }
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.to_lowercase();
        let shift = event.keystroke.modifiers.shift;
        let handled = match key.as_str() {
            "escape" => {
                if self.panel.is_some() {
                    self.panel = None;
                    cx.notify();
                } else if self.fullscreen {
                    self.toggle_fullscreen(cx);
                } else {
                    self.exit_player(window, cx);
                    return;
                }
                true
            }
            "space" | "k" => {
                self.toggle_play(cx);
                true
            }
            "left" => {
                self.seek_relative(if shift { -30_000 } else { -5_000 }, cx);
                true
            }
            "right" => {
                self.seek_relative(if shift { 30_000 } else { 5_000 }, cx);
                true
            }
            "j" => {
                self.seek_relative(-10_000, cx);
                true
            }
            "l" => {
                self.seek_relative(10_000, cx);
                true
            }
            "up" => {
                self.note_activity();
                self.change_volume(0.05, cx);
                true
            }
            "down" => {
                self.note_activity();
                self.change_volume(-0.05, cx);
                true
            }
            "m" => {
                self.note_activity();
                self.toggle_mute(cx);
                true
            }
            "f" => {
                self.toggle_fullscreen(cx);
                true
            }
            "c" => {
                self.toggle_subtitles(cx);
                true
            }
            "v" => {
                self.cycle_subtitles(cx);
                true
            }
            "a" => {
                self.cycle_audio(cx);
                true
            }
            "i" => {
                self.skip_active_marker(cx);
                true
            }
            "n" => {
                self.next_episode(cx);
                true
            }
            "p" => {
                self.previous_episode(cx);
                true
            }
            "[" => {
                self.change_subtitle_delay(if shift { -1000 } else { -250 }, cx);
                true
            }
            "]" => {
                self.change_subtitle_delay(if shift { 1000 } else { 250 }, cx);
                true
            }
            "<" | "," => {
                self.change_speed(-1, cx);
                true
            }
            ">" | "." => {
                self.change_speed(1, cx);
                true
            }
            "?" => {
                self.panel = if self.panel == Some(Panel::Shortcuts) { None } else { Some(Panel::Shortcuts) };
                self.note_activity();
                cx.notify();
                true
            }
            d if d.len() == 1 && d.chars().all(|c| c.is_ascii_digit()) => {
                let digit: i64 = d.parse().unwrap_or(0);
                let target = (self.duration_ms as f64 * digit as f64 / 10.0).round() as i64;
                self.seek_to(target, cx);
                self.toast(cx, format!("%{} konumuna atlandı", digit * 10));
                true
            }
            _ => false,
        };
        if handled {
            self.last_activity_ms = unix_now();
        }
    }

    // ---------- Render yardımcıları ----------

    fn timeline_width(&self) -> f32 {
        (self.window_size.0 - 100.0).max(120.0)
    }

    fn subtitle_layer(&self, settings: &Settings) -> Option<AnyElement> {
        let key = self.selected_subtitle.as_ref()?;
        let style = &settings.subtitles;
        let (_, _, scale) = subtitle_text_style(style, self.window_size.0);
        let lift = if self.controls_visible && self.panel != Some(Panel::Shortcuts) { 108.0 * scale } else { 0.0 };
        let bottom = style.bottom_offset_px * scale + lift;

        // Altyazı (özellikle gömülü olan) arka planda hazırlanırken kullanıcıya
        // sessiz kalmayalım: seçili iz henüz yüklenmediyse küçük bir bilgi balonu göster.
        let Some(track) = self.loaded_subtitles.iter().find(|s| &s.track_key == key) else {
            return Some(
                div()
                    .absolute()
                    .left(px(30.))
                    .right(px(30.))
                    .bottom(px(bottom))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px(px(16.))
                            .py(px(8.))
                            .rounded_full()
                            .bg(a(0x070B12, 0.72))
                            .border_1()
                            .border_color(a(0xFFFFFF, 0.1))
                            .text_size(px(14.))
                            .text_color(col(TEXT_SOFT))
                            .child("Altyazı hazırlanıyor…"),
                    )
                    .into_any_element(),
            );
        };
        let t = if self.scrubbing { self.scrub_ms } else { self.position_ms };
        let cue = active_cue_at(&track.cues, t, self.subtitle_delay_ms)?;
        let max_width = self.window_size.0 * style.max_width_percent / 100.0;
        let cue_el = cue_text_element(&cue.text, style, self.window_size.0, max_width);
        Some(
            div()
                .absolute()
                .left(px(30.))
                .right(px(30.))
                .bottom(px(bottom))
                .flex()
                .justify_center()
                .child(cue_el)
                .into_any_element(),
        )
    }

    fn skip_pill(&self, marker: &SkipMarker, cx: &mut Context<Self>) -> AnyElement {
        let label = if marker.kind == "credits" { "Kapanışı atla" } else { "İntroyu atla" };
        let remaining = ((marker.end_ms - self.position_ms).max(0) as f64 / 1000.0).ceil() as i64;
        let bottom = if self.controls_visible { 146.0 } else { 46.0 };
        let right = if self.panel.is_some() { 448.0 } else { 34.0 };
        div()
            .id("skip-pill")
            .occlude()
            .absolute()
            .right(px(right))
            .bottom(px(bottom))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .pl(px(15.))
            .pr(px(18.))
            .py(px(11.))
            .rounded_full()
            .bg(a(0x0A1018, 0.88))
            .border_1()
            .border_color(a(ACCENT, 0.48))
            .shadow(shadow_float())
            .cursor_pointer()
            .hover(|s| s.bg(a(0x172232, 0.96)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.skip_active_marker(cx)))
            .child(div().size(px(26.)).rounded_full().bg(a(ACCENT, 0.18)).flex().items_center().justify_center().child(icon("skip-next", 14., ACCENT)))
            .child(div().flex().flex_col().gap(px(0.)).child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).text_color(col(0xFFFFFF)).child(label)).child(div().text_size(px(10.)).text_color(col(TEXT_MUTED)).child(format!("{remaining} sn · I tuşu"))))
            .into_any_element()
    }

    fn control_button(&self, id: &str, name: &str, size: f32, active: bool, cx: &mut Context<Self>, on_click: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> AnyElement {
        let on_click = on_click;
        div()
            .id(SharedString::from(format!("pc-{id}")))
            .flex()
            .items_center()
            .justify_center()
            .size(px(size))
            .rounded_full()
            .cursor_pointer()
            .bg(if active { a(ACCENT, 0.18) } else { a(0xFFFFFF, 0.06) })
            .border_1()
            .border_color(if active { a(ACCENT, 0.35) } else { a(0xFFFFFF, 0.06) })
            .hover(|s| s.bg(a(0xFFFFFF, 0.14)))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| {
                this.note_activity();
                on_click(this, cx);
            }))
            .child(icon(name, 18., if active { ACCENT } else { 0xEDF2F7 }))
            .into_any_element()
    }

    fn control_pill(&self, id: &str, icon_name: &str, label: String, active: bool, cx: &mut Context<Self>, on_click: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> AnyElement {
        let on_click = on_click;
        div()
            .id(SharedString::from(format!("pp-{id}")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(7.))
            .h(px(38.))
            .px(px(13.))
            .rounded_full()
            .cursor_pointer()
            .bg(if active { a(ACCENT, 0.16) } else { a(0xFFFFFF, 0.06) })
            .border_1()
            .border_color(if active { a(ACCENT, 0.32) } else { a(0xFFFFFF, 0.06) })
            .hover(|s| s.bg(a(0xFFFFFF, 0.13)))
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if active { col(0xE6FFD0) } else { col(0xE9EFF5) })
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| {
                this.note_activity();
                on_click(this, cx);
            }))
            .child(icon(icon_name, 16., if active { ACCENT } else { 0xE9EFF5 }))
            .child(label)
            .into_any_element()
    }

    fn render_top_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let subtitle_line = if self.episode_title.is_empty() {
            self.title.clone()
        } else if self.episode_code.is_empty() {
            format!("{} · {}", self.title, self.episode_title)
        } else {
            format!("{}  ·  {} · {}", self.title, self.episode_code, self.episode_title)
        };
        div()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .h(px(132.))
            .occlude()
            .flex()
            .flex_col()
            .justify_start()
            .bg(gpui::linear_gradient(180., gpui::linear_color_stop(a(0x020408, 0.8), 0.), gpui::linear_color_stop(a(0x020408, 0.0), 1.)))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(28.))
                    .pt(px(20.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(14.))
                            .child(
                                icon_button(42.)
                                    .bg(a(0x0B1119, 0.6))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| this.exit_player(window, cx)))
                                    .child(icon("back", 19., 0xFFFFFF)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(div().text_size(px(21.)).font_weight(FontWeight::BOLD).font_family("Segoe UI Variable Display").text_color(col(0xFFFFFF)).child(self.title.clone()))
                                    .child(div().text_size(px(12.5)).text_color(a(0xF0F4F8, 0.68)).child(subtitle_line)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(9.))
                            .when(self.panel.is_none(), |row| {
                                row.when(self.episode_count > 1, |row| {
                                    row.child(
                                        glass_pill()
                                            .bg(a(0x0B1119, 0.6))
                                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| { this.panel = if this.panel == Some(Panel::Episodes) { None } else { Some(Panel::Episodes) }; cx.notify(); }))
                                            .child(icon("list", 15., 0xFFFFFF))
                                            .child("Bölümler"),
                                    )
                                })
                                .child(
                                    glass_pill()
                                        .bg(a(0x0B1119, 0.6))
                                        .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| { this.panel = if this.panel == Some(Panel::Shortcuts) { None } else { Some(Panel::Shortcuts) }; cx.notify(); }))
                                        .child(icon("keyboard", 16., 0xFFFFFF))
                                        .child("Kısayollar"),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    fn render_center_state(&mut self, settings: &Settings, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(error) = &self.error {
            let msg = error.clone();
            let card = glass(26.)
                .w(px(480.))
                .p(px(24.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.))
                .text_center()
                .child(div().size(px(46.)).rounded_full().bg(a(DANGER, 0.16)).flex().items_center().justify_center().child(icon("info", 22., DANGER)))
                .child(div().text_size(px(18.)).font_weight(FontWeight::BOLD).text_color(col(0xFFFFFF)).child("Video açılamadı"))
                .child(div().text_size(px(12.5)).line_height(px(18.)).text_color(col(TEXT_SOFT)).child(msg))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.))
                        .child(glass_pill().on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| { let pos = this.position_ms; this.launch_engine(pos, cx); cx.notify(); })).child("Yeniden dene"))
                        .child(glass_pill().on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, window, cx| this.exit_player(window, cx))).child("Kütüphaneye dön")),
                );
            return Some(div().absolute().top(px(0.)).left(px(0.)).size_full().occlude().flex().items_center().justify_center().child(card).into_any_element());
        }
        if self.buffering {
            let hint = "Yükleniyor…";
            return Some(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .px(px(18.))
                            .py(px(11.))
                            .rounded_full()
                            .bg(a(0x070B12, 0.72))
                            .border_1()
                            .border_color(a(0xFFFFFF, 0.1))
                            .child(icon("loader", 18., ACCENT))
                            .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(col(0xEDF2F7)).child(hint)),
                    )
                    .into_any_element(),
            );
        }
        if !self.playing && self.controls_visible && !self.scrubbing {
            let _ = settings;
            return Some(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(86.))
                            .rounded_full()
                            .occlude()
                            .bg(a(0x0A1018, 0.62))
                            .border_1()
                            .border_color(a(0xFFFFFF, 0.22))
                            .shadow(shadow_float())
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(a(0x172232, 0.82)))
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.toggle_play(cx)))
                            .child(icon("play", 34., 0xFFFFFF)),
                    )
                    .into_any_element(),
            );
        }
        None
    }

    fn render_tray(&mut self, settings: &Settings, cx: &mut Context<Self>) -> AnyElement {
        let tl_w = self.timeline_width();
        let duration = self.duration_ms.max(1) as f32;
        let shown_pos = if self.scrubbing { self.scrub_ms } else { self.position_ms };
        let frac = (shown_pos as f32 / duration).clamp(0.0, 1.0);
        let hover_ms = self.hover_frac.map(|f| (f * duration) as i64);

        let mut track = div()
            .id("timeline")
            .relative()
            .w(px(tl_w))
            .h(px(22.))
            .flex()
            .items_center()
            .cursor_pointer();
        // chapter ve intro işaretleri
        for ch in &self.probe.chapters {
            if ch.kind == "chapter" {
                let left = tl_w * (ch.start_ms as f32 / duration).clamp(0.0, 1.0);
                track = track.child(div().absolute().left(px(left)).top(px(8.)).w(px(2.)).h(px(6.)).rounded_full().bg(a(0xFFFFFF, 0.32)));
            }
        }
        for marker in &self.markers {
            let left = tl_w * (marker.start_ms as f32 / duration).clamp(0.0, 1.0);
            let width = (tl_w * ((marker.end_ms - marker.start_ms) as f32 / duration)).max(4.0);
            let marker_color = if marker.kind == "credits" { 0x8FD3FF } else { ACCENT };
            track = track.child(div().absolute().left(px(left)).top(px(8.)).w(px(width)).h(px(6.)).rounded_full().bg(a(marker_color, 0.5)));
        }
        track = track
            .child(div().absolute().left(px(0.)).top(px(8.)).w(px(tl_w)).h(px(6.)).rounded_full().bg(a(0xFFFFFF, 0.14)))
            .child(div().absolute().left(px(0.)).top(px(8.)).w(px((tl_w * frac).max(6.0))).h(px(6.)).rounded_full().bg(gpui::linear_gradient(90., gpui::linear_color_stop(col(ACCENT), 0.), gpui::linear_color_stop(col(0xD9FFA0), 1.))))
            .child(div().absolute().left(px((tl_w * frac - 7.0).clamp(-2.0, tl_w - 12.0))).top(px(4.)).size(px(14.)).rounded_full().bg(col(0xFFFFFF)).shadow(shadow_float()));

        // fare ile zaman çizelgesi etkileşimi
        let tl_w_move = tl_w;
        track = track
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _w, cx| {
                    let x = (f32::from(event.position.x) - 50.0).clamp(0.0, tl_w_move) / tl_w_move;
                    this.scrubbing = true;
                    this.scrub_ms = (x * this.duration_ms as f32).round() as i64;
                    this.hover_frac = Some(x);
                    this.note_activity();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _w, cx| {
                let x = (f32::from(event.position.x) - 50.0).clamp(0.0, tl_w_move) / tl_w_move;
                this.hover_frac = Some(x);
                if this.scrubbing && event.pressed_button == Some(MouseButton::Left) {
                    this.scrub_ms = (x * this.duration_ms as f32).round() as i64;
                }
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _w, cx| {
                    if this.scrubbing {
                        let target = this.scrub_ms;
                        this.scrubbing = false;
                        this.seek_to(target, cx);
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _w, cx| {
                    if this.scrubbing {
                        let target = this.scrub_ms;
                        this.scrubbing = false;
                        this.seek_to(target, cx);
                    }
                }),
            )
            .on_hover(cx.listener(|this, hovered, _w, cx| {
                if !hovered && !this.scrubbing {
                    this.hover_frac = None;
                    cx.notify();
                }
            }));
        if let (Some(ms), Some(hf)) = (hover_ms, self.hover_frac) {
            let tx = (tl_w * hf).clamp(46.0, tl_w - 46.0);
            track = track.child(
                div()
                    .absolute()
                    .left(px(tx - 36.0))
                    .top(px(-26.))
                    .w(px(72.))
                    .py(px(4.))
                    .rounded(px(9.))
                    .bg(a(0x0B111A, 0.96))
                    .border_1()
                    .border_color(a(0xFFFFFF, 0.12))
                    .flex()
                    .justify_center()
                    .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).font_family("Consolas").text_color(col(0xFFFFFF)).child(format_clock(ms, duration >= 3_600_000.0))),
            );
        }

        let current_sub = self
            .selected_subtitle
            .as_ref()
            .map(|key| subtitle_track_short_label(&self.listing, key, &track_language_from_key(&self.listing, key)))
            .unwrap_or_else(|| "Kapalı".into());
        let audio_label = self.selected_audio_track().map(|t| audio_lang_only(&t)).unwrap_or_else(|| "—".into());
        let vol_steps: Vec<bool> = (0..5).map(|i| !self.muted && (i as f32 + 0.5) / 5.0 <= self.volume + 0.001).collect();
        let _ = settings;
        let mut time_label = format!("{} / {}", format_clock(shown_pos, false), format_clock(self.duration_ms, false));
        if self.subtitle_delay_ms != 0 {
            time_label.push_str(&format!("   ·   Altyazı {}", fmt_delay(self.subtitle_delay_ms)));
        }

        let mut tray = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(22.))
            .pt(px(12.))
            .pb(px(14.))
            .rounded(px(26.))
            .bg(a(0x080C13, 0.82))
            .border_1()
            .border_color(a(0xFFFFFF, 0.1))
            .shadow(shadow_glass())
            .child(div().flex().justify_center().w_full().child(track))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(7.))
                            .child(
                                div()
                                    .id("play-toggle")
                                    .size(px(44.))
                                    .rounded_full()
                                    .bg(gpui::linear_gradient(135., gpui::linear_color_stop(col(0xD4FF7A), 0.), gpui::linear_color_stop(col(0x9FF04A), 1.)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.9))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.toggle_play(cx)))
                                    .child(icon(if self.playing { "pause" } else { "play" }, 20., ACCENT_DARK)),
                            )
                            .child(self.control_button("back10", "rewind", 38., false, cx, |this, cx| this.seek_relative(-10_000, cx)))
                            .child(self.control_button("fwd10", "forward", 38., false, cx, |this, cx| this.seek_relative(10_000, cx)))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(7.))
                                    .ml(px(4.))
                                    .child(
                                        div()
                                            .id("mute-toggle")
                                            .cursor_pointer()
                                            .rounded_full()
                                            .p(px(5.))
                                            .hover(|s| s.bg(a(0xFFFFFF, 0.1)))
                                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.toggle_mute(cx)))
                                            .child(icon(if self.muted || self.volume <= 0.001 { "mute" } else { "volume" }, 19., 0xE9EFF5)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(3.))
                                            .children(vol_steps.into_iter().enumerate().map(|(i, on)| {
                                                div().w(px(if i == 4 { 4. } else { 3. })).h(px(8.0 + i as f32 * 2.2)).rounded_full().bg(if on { col(ACCENT) } else { a(0xFFFFFF, 0.2) })
                                            })),
                                    ),
                            )
                            .child(div().ml(px(6.)).text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(col(0xE3EAF2)).child(time_label)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(7.))
                            .child(self.control_pill("subs", "captions", current_sub, self.panel == Some(Panel::Subtitles) || self.panel == Some(Panel::SubtitleSearch), cx, |this, cx| {
                                this.panel = if this.panel == Some(Panel::Subtitles) || this.panel == Some(Panel::SubtitleSearch) { None } else { Some(Panel::Subtitles) };
                                cx.notify();
                            }))
                            .child(self.control_pill("audio", "audio", audio_label, self.panel == Some(Panel::Audio), cx, |this, cx| {
                                this.panel = if this.panel == Some(Panel::Audio) { None } else { Some(Panel::Audio) };
                                cx.notify();
                            }))
                            .child(self.control_pill("speed", "clock", format!("{}×", format_speed(self.speed)), false, cx, |this, cx| {
                                this.panel = if this.panel == Some(Panel::Settings) { None } else { Some(Panel::Settings) };
                                cx.notify();
                            }))
                            .child(self.control_button("settings", "settings", 38., self.panel == Some(Panel::Settings) || self.panel == Some(Panel::Episodes), cx, |this, cx| {
                                this.panel = if this.panel == Some(Panel::Settings) { None } else { Some(Panel::Settings) };
                                cx.notify();
                            }))
                            .child(self.control_button("fullscreen", if self.fullscreen { "shrink" } else { "fullscreen" }, 38., false, cx, |this, cx| this.toggle_fullscreen(cx))),
                    ),
            );
        tray = tray.flex_none();
        div()
            .absolute()
            .left(px(28.))
            .right(px(28.))
            .bottom(px(22.))
            .occlude()
            .flex()
            .justify_center()
            .when(self.hover_frac.is_some() || self.scrubbing, |c| c.pt(px(24.)))
            .child(tray)
            .into_any_element()
    }

    // ---------- Yan paneller ----------

    fn panel_header(&self, title: &str, back: bool, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px(px(18.))
            .pt(px(16.))
            .pb(px(12.))
            .border_b_1()
            .border_color(a(0xFFFFFF, 0.07))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(9.))
                    .when(back, |row| {
                        row.child(
                            icon_button(30.)
                                .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| { this.panel = Some(Panel::Subtitles); cx.notify(); }))
                                .child(icon("back", 14., 0xF0F4F8)),
                        )
                    })
                    .child(div().text_size(px(16.5)).font_weight(FontWeight::BOLD).text_color(col(0xFFFFFF)).child(title.to_string())),
            )
            .child(
                icon_button(30.)
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| { this.panel = None; cx.notify(); }))
                    .child(icon("close", 14., 0xF0F4F8)),
            )
    }

    fn render_subtitles_panel(&mut self, settings: &Settings, cx: &mut Context<Self>) -> AnyElement {
        let mut content = div().flex().flex_col().gap(px(5.)).px(px(14.)).py(px(12.));

        // Kapalı seçeneği
        let off_selected = self.selected_subtitle.is_none();
        content = content.child(
            div()
                .id("sub-off")
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .px(px(11.))
                .py(px(9.))
                .rounded(px(13.))
                .cursor_pointer()
                .bg(if off_selected { a(ACCENT, 0.12) } else { a(0xFFFFFF, 0.0) })
                .hover(|s| s.bg(a(0xFFFFFF, 0.07)))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.select_subtitle(None, cx)))
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(col(0xF0F4F8)).child("Kapalı"))
                .when(off_selected, |r| r.child(icon("check", 15., ACCENT))),
        );

        let mut track_rows: Vec<(String, String, String, String, bool, String)> = Vec::new();
        // (key, title, sub, badge, supported, source_kind)
        for s in &self.listing.installed {
            track_rows.push((
                format!("installed:{}", s.id),
                format!("{} · {}", language_label(&s.language), s.label.split(" · ").skip(1).collect::<Vec<_>>().join(" · ")),
                if s.provider.as_deref() == Some("opensubtitles") { "OpenSubtitles".into() } else if s.provider.as_deref() == Some("stremio") { "OpenSubtitles (Stremio)".into() } else { "Dosyadan".into() },
                "İNDİRİLEN".into(),
                true,
                "installed".into(),
            ));
        }
        for s in &self.listing.sidecars {
            track_rows.push((
                format!("sidecar:{}", s.id),
                format!("{} · {}{}", language_label(&s.language), s.file_name, if s.forced { " (zorunlu)" } else { "" }),
                "Yanında duran altyazı dosyası".into(),
                "DOSYA".into(),
                true,
                "sidecar".into(),
            ));
        }
        for s in &self.listing.embedded {
            let title = if let Some(extra) = s.title.as_deref().map(str::trim).filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case(&s.language_label) && normalize_language_code(t) != s.language) {
                format!("{} · {extra}", s.language_label)
            } else {
                s.language_label.clone()
            };
            track_rows.push((
                format!("embedded:{}", s.stream_index),
                title,
                if s.supported { format!("Gömülü · {}", codec_label(&s.codec)) } else { s.reason.clone().unwrap_or_else(|| "Bu altyazı metne çevrilemiyor.".into()) },
                "GÖMÜLÜ".into(),
                s.supported,
                "embedded".into(),
            ));
        }
        if track_rows.is_empty() {
            content = content.child(div().px(px(8.)).py(px(10.)).text_size(px(12.)).line_height(px(17.)).text_color(col(TEXT_MUTED)).child("Bu dosyada gömülü altyazı yok. Aşağıdan internetten arayabilir veya kendi altyazı dosyanı ekleyebilirsin."));
        }
        for (key, title, sub, badge, supported, kind) in track_rows {
            let selected = self.selected_subtitle.as_deref() == Some(key.as_str());
            let key_click = key.clone();
            let key_delete = key.clone();
            let installed_id = key.strip_prefix("installed:").map(str::to_string);
            let mut row = div()
                .id(SharedString::from(format!("sub-track-{key}")))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(9.))
                .px(px(11.))
                .py(px(9.))
                .rounded(px(13.))
                .when(supported, |r| r.cursor_pointer().hover(|s| s.bg(a(0xFFFFFF, 0.07))))
                .bg(if selected { a(ACCENT, 0.12) } else { a(0xFFFFFF, 0.0) })
                .when(supported, |r| r.on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.select_subtitle(Some(key_click.clone()), cx))));
            if !supported {
                row = row.opacity(0.5);
            }
            row = row
                .child(div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(2.)).child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(col(0xF0F4F8)).truncate().child(title)).child(div().text_size(px(10.5)).text_color(col(TEXT_MUTED)).truncate().child(sub)))
                .child(div().flex_none().px(px(7.)).py(px(3.)).rounded(px(7.)).bg(a(0xFFFFFF, 0.07)).text_size(px(8.5)).font_weight(FontWeight::BOLD).text_color(col(TEXT_SOFT)).child(badge));
            if selected {
                row = row.child(icon(if self.subtitle_loading { "loader" } else { "check" }, 15., ACCENT));
            }
            if let Some(id) = installed_id.filter(|_| kind == "installed") {
                let _ = key_delete;
                row = row.child(
                    div()
                        .id(SharedString::from(format!("sub-del-{id}")))
                        .size(px(26.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(a(DANGER, 0.2)))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| { cx.stop_propagation(); this.delete_installed(id.clone(), cx); }))
                        .child(icon("trash", 13., 0xD7B0B0)),
                );
            }
            content = content.child(row);
        }

        // Gecikme denetimi
        content = content.child(
            div()
                .mt(px(8.))
                .p(px(12.))
                .rounded(px(16.))
                .bg(a(0xFFFFFF, 0.04))
                .border_1()
                .border_color(a(0xFFFFFF, 0.06))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(col(0xF0F4F8)).child("Altyazı gecikmesi"))
                        .child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).font_family("Consolas").text_color(col(if self.subtitle_delay_ms == 0 { 0xF0F4F8 } else { ACCENT })).child(fmt_delay(self.subtitle_delay_ms))),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(5.))
                        .child(glass_pill().px(px(10.)).py(px(6.)).text_size(px(11.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.change_subtitle_delay(-5000, cx))).child("−5 sn"))
                        .child(glass_pill().px(px(10.)).py(px(6.)).text_size(px(11.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.change_subtitle_delay(-500, cx))).child("−0,5"))
                        .child(glass_pill().px(px(10.)).py(px(6.)).text_size(px(11.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.change_subtitle_delay(-100, cx))).child("−0,1"))
                        .child(glass_pill().px(px(10.)).py(px(6.)).text_size(px(11.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.change_subtitle_delay(100, cx))).child("+0,1"))
                        .child(glass_pill().px(px(10.)).py(px(6.)).text_size(px(11.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.change_subtitle_delay(500, cx))).child("+0,5"))
                        .child(glass_pill().px(px(10.)).py(px(6.)).text_size(px(11.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.change_subtitle_delay(5000, cx))).child("+5 sn")),
                )
                .child(div().text_size(px(10.5)).line_height(px(15.)).text_color(col(TEXT_MUTED)).child("− erken gösterir, + geç gösterir. Klavyede [ ve ] tuşları 0,25 sn, Shift ile 1 sn değiştirir. Örnek: +5 sn yazıyı 5 saniye geciktirir.")),
        );

        // Görünüm profilleri
        content = content.child(
            div()
                .mt(px(8.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(col(0xF0F4F8)).child("Görünüm"))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.))
                        .children(PRESETS.iter().map(|preset| {
                            let active = settings.subtitles.preset_id == preset.id;
                            let swatch = preset.swatch;
                            let id = preset.id.to_string();
                            let style = preset_style(preset.id).unwrap_or_default();
                            div()
                                .id(SharedString::from(format!("ppreset-{}", preset.id)))
                                .px(px(9.))
                                .py(px(6.))
                                .rounded(px(11.))
                                .cursor_pointer()
                                .bg(if active { a(ACCENT, 0.14) } else { a(0xFFFFFF, 0.05) })
                                .border_1()
                                .border_color(if active { a(ACCENT, 0.45) } else { a(0xFFFFFF, 0.06) })
                                .hover(|s| s.bg(a(0xFFFFFF, 0.1)))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.change_subtitle_style(Some(&id), None, cx)))
                                .child(div().size(px(9.)).rounded_full().bg(col(swatch.0)))
                                .child(div().text_size(px(12.)).font_family(font_family_css(&style.font_family)).font_weight(FontWeight::SEMIBOLD).text_color(col(if active { 0xF4FFE4 } else { 0xE3EAF2 })).child(preset.label))
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(div().text_size(px(11.5)).text_color(col(TEXT_MUTED)).child("Boyut"))
                        .child(glass_pill().px(px(9.)).py(px(4.)).text_size(px(11.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| { let v = format!("{:.1}", this.settings(cx).subtitles.font_size_px - 2.0); this.change_subtitle_style(None, Some(("font_size", &v)), cx); })).child("A−"))
                        .child(div().text_size(px(12.)).font_family("Consolas").text_color(col(TEXT)).child(format!("{} px", settings.subtitles.font_size_px as i32)))
                        .child(glass_pill().px(px(9.)).py(px(4.)).text_size(px(11.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| { let v = format!("{:.1}", this.settings(cx).subtitles.font_size_px + 2.0); this.change_subtitle_style(None, Some(("font_size", &v)), cx); })).child("A+"))
                        .child(div().w(px(8.)))
                        .children([("none", "Zemin yok"), ("soft", "Yumuşak"), ("box", "Kapsül")].into_iter().map(|(value, label)| {
                            let active = settings.subtitles.background_style == value;
                            chip(active)
                                .px(px(9.))
                                .py(px(4.))
                                .text_size(px(11.))
                                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.change_subtitle_style(None, Some(("background_style", value)), cx)))
                                .child(label)
                        })),
                ),
        );

        // Altyazı bulma ve dosya ekleme
        content = content.child(
            div()
                .mt(px(6.))
                .flex()
                .flex_row()
                .gap(px(8.))
                .child(
                    primary_button()
                        .flex_1()
                        .px(px(14.))
                        .py(px(10.))
                        .text_size(px(13.))
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| {
                            this.panel = Some(Panel::SubtitleSearch);
                            let include_all = this.search_include_all;
                            this.run_subtitle_search(include_all, cx);
                        }))
                        .child(icon("search", 16., ACCENT_DARK))
                        .child("İnternetten altyazı bul"),
                )
                .child(
                    glass_pill()
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.import_subtitle(cx)))
                        .child(icon("file", 15., 0xE9EFF5))
                        .child(if self.importing_subtitle { "Ekleniyor…" } else { "Dosyadan ekle" }),
                ),
        );

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.panel_header("Altyazı", false, cx))
            .child(
                div()
                    .id("panel-scroll-subs")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .scrollbar_width(px(5.))
                    .child(content),
            )
            .into_any_element()
    }

    fn render_subtitle_search_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let include_all = self.search_include_all;
        let mut content = div().flex().flex_col().gap(px(9.)).px(px(14.)).py(px(12.));
        content = content.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.))
                .child(chip(!include_all).px(px(11.)).py(px(5.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.run_subtitle_search(false, cx))).child("Türkçe + İngilizce"))
                .child(chip(include_all).px(px(11.)).py(px(5.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.run_subtitle_search(true, cx))).child("Tüm diller"))
                .child(div().flex_1())
                .child(icon_button(30.).on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.run_subtitle_search(include_all, cx))).child(icon("refresh", 14., 0xF0F4F8))),
        );
        content = content.child(div().text_size(px(11.5)).line_height(px(16.)).text_color(col(TEXT_MUTED)).child(format!("{} · OpenSubtitles kaynakları taranıyor. İndirdiğin altyazı kütüphanene kaydedilir.", self.title)));
        if self.searching {
            content = content.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(9.))
                    .p(px(14.))
                    .rounded(px(14.))
                    .bg(a(0xFFFFFF, 0.04))
                    .child(icon("loader", 18., ACCENT))
                    .child(div().text_size(px(12.5)).text_color(col(TEXT_SOFT)).child("Altyazılar aranıyor…")),
            );
        }
        if let Some(response) = &self.search_response {
            for notice in &response.notices {
                content = content.child(div().p(px(10.)).rounded(px(12.)).bg(a(WARM, 0.1)).border_1().border_color(a(WARM, 0.25)).text_size(px(11.5)).line_height(px(17.)).text_color(col(0xFFE0BC)).child(notice.clone()));
            }
            if !response.candidates.is_empty() {
                let providers = if response.providers.is_empty() { String::new() } else { format!(" · {}", response.providers.join(" + ")) };
                content = content.child(div().text_size(px(11.)).text_color(col(TEXT_MUTED)).child(format!("{} sonuç{providers}", response.candidates.len())));
            }
            if response.candidates.is_empty() && !self.searching {
                content = content.child(div().p(px(12.)).text_size(px(12.)).line_height(px(18.)).text_color(col(TEXT_MUTED)).child("Sonuç bulunamadı. Tüm dilleri deneyebilir veya yapımı ana ekranda Cinemeta ile eşleştirebilirsin."));
            }
            for candidate in &response.candidates {
                let cid = candidate.id.clone();
                let downloading = self.downloading_id.as_deref() == Some(candidate.id.as_str());
                let lang = candidate.language.clone();
                let lang_color = match lang.as_str() {
                    "tr" => (ACCENT, 0x15200A),
                    "en" => (0x8FD3FF, 0x0A1A28),
                    _ => (0xD8C7FF, 0x1C1430),
                };
                let provider_tag = if candidate.provider == "opensubtitles" { "OpenSubtitles" } else { "Stremio aynası" };
                let meta = match (candidate.downloads, candidate.hearing_impaired) {
                    (Some(d), true) => format!("{provider_tag} · {d} indirme · SDH"),
                    (Some(d), false) => format!("{provider_tag} · {d} indirme"),
                    (None, true) => format!("{provider_tag} · SDH"),
                    (None, false) => provider_tag.to_string(),
                };
                content = content.child(
                    div()
                        .id(SharedString::from(format!("cand-{}", candidate.id)))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(9.))
                        .p(px(10.))
                        .rounded(px(14.))
                        .bg(a(0xFFFFFF, 0.04))
                        .border_1()
                        .border_color(a(0xFFFFFF, 0.06))
                        .child(
                            div()
                                .flex_none()
                                .w(px(38.))
                                .py(px(5.))
                                .rounded(px(9.))
                                .bg(col(lang_color.0))
                                .flex()
                                .justify_center()
                                .child(div().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(col(lang_color.1)).child(language_label(&lang).chars().take(3).collect::<String>().to_uppercase())),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(col(0xF0F4F8)).truncate().child(candidate.title.clone()))
                                .child(div().text_size(px(10.5)).text_color(col(TEXT_MUTED)).truncate().child(meta)),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("dl-{}", candidate.id)))
                                .flex_none()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.))
                                .px(px(11.))
                                .py(px(7.))
                                .rounded_full()
                                .bg(if downloading { a(0xFFFFFF, 0.1) } else { a(ACCENT, 0.92) })
                                .text_color(if downloading { col(TEXT) } else { col(ACCENT_DARK) })
                                .text_size(px(11.5))
                                .font_weight(FontWeight::BOLD)
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.9))
                                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| {
                                    let _ = &cid;
                                    if let Some(resp) = this.search_response.clone() {
                                        if let Some(found) = resp.candidates.iter().find(|c| c.id == cid).cloned() {
                                            this.download_candidate(found, cx);
                                        }
                                    }
                                }))
                                .child(if downloading { "İniyor…" } else { "İndir" }),
                        ),
                );
            }
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.panel_header("Altyazı bul", true, cx))
            .child(
                div()
                    .id("panel-scroll-search")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .scrollbar_width(px(5.))
                    .child(content),
            )
            .into_any_element()
    }

    fn render_audio_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut content = div().flex().flex_col().gap(px(6.)).px(px(14.)).py(px(12.));
        if self.audio_tracks.is_empty() {
            content = content.child(div().p(px(12.)).text_size(px(12.5)).text_color(col(TEXT_MUTED)).child("Bu dosyada ses izi bulunamadı."));
        }
        for track in self.audio_tracks.clone() {
            let selected = track.stream_index == self.selected_audio;
            let idx = track.stream_index;
            content = content.child(
                div()
                    .id(SharedString::from(format!("audio-{}", idx)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(11.))
                    .p(px(12.))
                    .rounded(px(15.))
                    .cursor_pointer()
                    .bg(if selected { a(ACCENT, 0.12) } else { a(0xFFFFFF, 0.035) })
                    .border_1()
                    .border_color(if selected { a(ACCENT, 0.42) } else { a(0xFFFFFF, 0.06) })
                    .hover(|s| s.bg(a(0xFFFFFF, 0.08)))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.select_audio(idx, cx)))
                    .child(div().size(px(34.)).rounded_full().bg(if selected { a(ACCENT, 0.2) } else { a(0xFFFFFF, 0.07) }).flex().items_center().justify_center().child(icon("audio", 16., if selected { ACCENT } else { 0xDDE6EF })))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().flex().flex_row().items_center().gap(px(7.)).child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).text_color(col(0xF2F6FA)).child(audio_lang_only(&track))).when(track.default, |r| r.child(div().px(px(6.)).py(px(2.)).rounded(px(6.)).bg(a(0xFFFFFF, 0.1)).text_size(px(8.5)).font_weight(FontWeight::BOLD).text_color(col(TEXT_SOFT)).child("VARSAYILAN"))))
                            .child(div().text_size(px(11.)).text_color(col(TEXT_MUTED)).child(audio_track_label(&track))),
                    )
                    .when(selected, |r| r.child(icon("check", 16., ACCENT))),
            );
        }
        // Ses düzeyi
        content = content.child(
            div()
                .mt(px(8.))
                .p(px(13.))
                .rounded(px(16.))
                .bg(a(0xFFFFFF, 0.04))
                .border_1()
                .border_color(a(0xFFFFFF, 0.06))
                .flex()
                .flex_col()
                .gap(px(9.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(col(0xF0F4F8)).child("Ses düzeyi"))
                        .child(div().text_size(px(13.)).font_weight(FontWeight::BOLD).font_family("Consolas").text_color(col(ACCENT)).child(if self.muted { "Sessiz".to_string() } else { format!("%{}", (self.volume * 100.0).round() as i32) })),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(7.))
                        .child(glass_pill().px(px(12.)).py(px(7.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.change_volume(-0.05, cx))).child("−"))
                        .child(
                            div()
                                .flex_1()
                                .h(px(6.))
                                .rounded_full()
                                .bg(a(0xFFFFFF, 0.14))
                                .child(div().h_full().w(px(((self.window_size.0.min(392.0) - 152.0).max(60.0)) * if self.muted { 0.0 } else { self.volume })).rounded_full().bg(col(ACCENT))),
                        )
                        .child(glass_pill().px(px(12.)).py(px(7.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.change_volume(0.05, cx))).child("+"))
                        .child(glass_pill().px(px(11.)).py(px(7.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.toggle_mute(cx))).child(icon(if self.muted { "mute" } else { "volume" }, 15., 0xE9EFF5))),
                ),
        );
        content = content.child(div().text_size(px(11.)).line_height(px(16.)).text_color(col(TEXT_MUTED)).child("Ses parçası oynatma sırasında anında değişir. Klavyede ↑ / ↓ ses düzeyini, M sessizi, A ise sıradaki ses parçasını seçer. AC-3, DTS ve TrueHD gibi biçimler mpv tarafından doğrudan çalınır."));
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.panel_header("Ses parçaları", false, cx))
            .child(div().id("panel-scroll-audio").flex_1().min_h(px(0.)).overflow_y_scroll().scrollbar_width(px(5.)).child(content))
            .into_any_element()
    }

    fn render_settings_panel(&mut self, settings: &Settings, cx: &mut Context<Self>) -> AnyElement {
        let current_speed = self.speed;
        let current_volume = self.volume;
        let mut content = div().flex().flex_col().gap(px(10.)).px(px(16.)).py(px(14.));
        content = content.child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(col(0xF0F4F8)).child("Oynatma hızı"))
                .child(div().text_size(px(11.)).text_color(col(TEXT_MUTED)).child("Ses tonu bozulmadan hızlan ya da yavaşla.")),
        );
        content = content.child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.))
                .children(SPEEDS.iter().map(|speed| {
                    let s = *speed;
                    chip((current_speed - s).abs() < 0.01)
                        .px(px(12.))
                        .py(px(6.))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.set_speed(s, cx)))
                        .child(format!("{}×", format_speed(s)))
                })),
        );
        let auto_skip = settings.auto_skip_intro;
        let auto_next = settings.auto_next_episode;
        let toggle = |label: &'static str, desc: &'static str, active: bool, which: &'static str, cx: &mut Context<Self>| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(14.))
                .p(px(12.))
                .rounded(px(15.))
                .bg(a(0xFFFFFF, 0.04))
                .border_1()
                .border_color(a(0xFFFFFF, 0.06))
                .child(div().flex().flex_col().gap(px(2.)).child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(col(0xF0F4F8)).child(label)).child(div().text_size(px(11.)).line_height(px(16.)).text_color(col(TEXT_MUTED)).child(desc)))
                .child(
                    div()
                        .id(SharedString::from(format!("pset-{which}")))
                        .w(px(44.))
                        .h(px(25.))
                        .flex_none()
                        .rounded_full()
                        .bg(if active { col(ACCENT) } else { a(0xFFFFFF, 0.15) })
                        .px(px(3.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .when(active, |p| p.justify_end())
                        .when(!active, |p| p.justify_start())
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.toggle_setting(which, cx)))
                        .child(div().size(px(19.)).rounded_full().bg(if active { col(0x0B1606) } else { col(0xD9E2EC) })),
                )
        };
        content = content
            .child(toggle("İntroyu otomatik atla", "Intro başladığında kendiliğinden atlanır.", auto_skip, "auto_skip", cx))
            .child(toggle("Sonraki bölüme geç", "Bölüm bitince sıradaki bölüm hemen açılır.", auto_next, "auto_next", cx))
            .child(
                div()
                    .p(px(13.))
                    .rounded(px(15.))
                    .bg(a(0xFFFFFF, 0.03))
                    .border_1()
                    .border_color(a(0xFFFFFF, 0.06))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(col(0xF0F4F8)).child("Altyazı görünümü"))
                    .child(div().text_size(px(11.5)).line_height(px(17.)).text_color(col(TEXT_MUTED)).child(format!("Etkin profil: {}. Profilleri ve gecikmeyi Altyazı panelinden değiştirebilirsin. Altyazı gecikmesi: {}", PRESETS.iter().find(|p| p.id == settings.subtitles.preset_id).map(|p| p.label).unwrap_or("Özel"), fmt_delay(self.subtitle_delay_ms))))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(7.))
                            .flex_wrap()
                            .children(PRESETS.iter().take(3).map(|preset| {
                                let id = preset.id.to_string();
                                let active = settings.subtitles.preset_id == preset.id;
                                chip(active).px(px(11.)).py(px(5.)).on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.change_subtitle_style(Some(&id), None, cx))).child(preset.label)
                            })),
                    ),
            )
            .child(
                glass_pill()
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| { this.panel = Some(Panel::Subtitles); cx.notify(); }))
                    .child(icon("captions", 15., 0xE9EFF5))
                    .child("Tüm altyazı ayarları"),
            )
            .child(div().text_size(px(11.)).line_height(px(16.)).text_color(col(TEXT_MUTED)).child(format!("Ses: %{} · Hız: {}× · Motor: mpv (donanım hızlandırmalı) · Çözünürlük: {}", (current_volume * 100.0).round() as i32, format_speed(current_speed), format_resolution(self.probe.width, self.probe.height))));
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.panel_header("Oynatma ayarları", false, cx))
            .child(div().id("panel-scroll-settings").flex_1().min_h(px(0.)).overflow_y_scroll().scrollbar_width(px(5.)).child(content))
            .into_any_element()
    }

    fn render_episodes_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let cid = self.collection_id.clone();
        let episodes: Vec<EpisodeView> = self.app.read_with(cx, |app, _| {
            app.collections.iter().find(|c| c.id == cid).map(|c| c.episodes.clone()).unwrap_or_default()
        });
        let mut content = div().flex().flex_col().gap(px(6.)).px(px(14.)).py(px(12.));
        for ep in episodes {
            let selected = ep.file.id == self.file.id;
            let file_id = ep.file.id.clone();
            let progress = self.app.read_with(cx, |app, _| app.store.data.progress.get(&file_id).cloned());
            let pct = progress_percent(progress.as_ref(), ep.file.probe.as_ref().map(|p| p.duration_ms).unwrap_or(0));
            content = content.child(
                div()
                    .id(SharedString::from(format!("ep-{}", ep.file.id)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .p(px(10.))
                    .rounded(px(15.))
                    .cursor_pointer()
                    .bg(if selected { a(ACCENT, 0.12) } else { a(0xFFFFFF, 0.035) })
                    .border_1()
                    .border_color(if selected { a(ACCENT, 0.42) } else { a(0xFFFFFF, 0.06) })
                    .hover(|s| s.bg(a(0xFFFFFF, 0.08)))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| { if !selected { this.goto_episode(&file_id, cx); } }))
                    .child(div().size(px(38.)).rounded(px(11.)).bg(if selected { a(ACCENT, 0.2) } else { a(0xFFFFFF, 0.07) }).flex().items_center().justify_center().child(icon(if selected { "pause" } else { "play" }, 14., if selected { ACCENT } else { 0xE6EDF5 })))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(px(10.5)).font_weight(FontWeight::BOLD).text_color(col(ACCENT)).child(format!("{}{}", ep.code, if pct > 0.0 { format!(" · %{}", pct.round() as i32) } else { String::new() })))
                            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(col(0xF0F4F8)).truncate().child(ep.title)),
                    )
                    .when(selected, |r| r.child(icon("check", 15., ACCENT))),
            );
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.panel_header("Bölümler", false, cx))
            .child(div().id("panel-scroll-episodes").flex_1().min_h(px(0.)).overflow_y_scroll().scrollbar_width(px(5.)).child(content))
            .into_any_element()
    }

    fn render_shortcuts_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let shortcuts: Vec<(&str, &str)> = vec![
            ("Boşluk / K", "Oynat · duraklat"),
            ("← / →", "5 sn geri / ileri (Shift: 30 sn)"),
            ("J / L", "10 sn geri / ileri"),
            ("↑ / ↓", "Ses + / −"),
            ("M", "Sessiz"),
            ("F", "Tam ekran / pencere"),
            ("C", "Altyazıyı aç / kapat"),
            ("V", "Sıradaki altyazı"),
            ("A", "Sıradaki ses parçası"),
            ("[ / ]", "Altyazı −0,25 / +0,25 sn (Shift: 1 sn)"),
            ("I", "İntroyu / kapanışı atla"),
            ("N / P", "Sonraki / önceki bölüm"),
            (", / .", "Hızı azalt / artır"),
            ("0 – 9", "Videonun %0 – %90 konumu"),
            ("Esc", "Paneli kapat · pencere modu"),
            ("?", "Bu listeyi aç / kapat"),
        ];
        let content = div().flex().flex_col().gap(px(7.)).px(px(16.)).py(px(14.)).children(shortcuts.into_iter().map(|(key, desc)| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .child(div().px(px(8.)).py(px(4.)).rounded(px(8.)).bg(a(0xFFFFFF, 0.08)).border_1().border_color(a(0xFFFFFF, 0.1)).text_size(px(11.)).font_family("Consolas").text_color(col(0xEAF1F8)).child(key))
                .child(div().flex_1().text_right().text_size(px(12.)).text_color(col(TEXT_SOFT)).child(desc))
        }));
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.panel_header("Klavye kısayolları", false, cx))
            .child(div().id("panel-scroll-shortcuts").flex_1().min_h(px(0.)).overflow_y_scroll().scrollbar_width(px(5.)).child(content))
            .into_any_element()
    }

    fn render_panel(&mut self, settings: &Settings, cx: &mut Context<Self>) -> AnyElement {
        let panel_kind = self.panel.unwrap_or(Panel::Shortcuts);
        let body: AnyElement = match panel_kind {
            Panel::Subtitles => self.render_subtitles_panel(settings, cx),
            Panel::SubtitleSearch => self.render_subtitle_search_panel(cx),
            Panel::Audio => self.render_audio_panel(cx),
            Panel::Settings => self.render_settings_panel(settings, cx),
            Panel::Episodes => self.render_episodes_panel(cx),
            Panel::Shortcuts => self.render_shortcuts_panel(cx),
        };
        div()
            .absolute()
            .top(px(24.))
            .right(px(28.))
            .bottom(px(164.))
            .w(px(408.))
            .occlude()
            .rounded(px(26.))
            .overflow_hidden()
            .bg(a(0x080C13, 0.9))
            .border_1()
            .border_color(a(0xFFFFFF, 0.11))
            .shadow(shadow_glass())
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(body)
            .into_any_element()
    }

    fn render_toast(&self) -> Option<AnyElement> {
        let toast = self.toast.as_ref()?;
        Some(
            div()
                .absolute()
                .top(px(92.))
                .left(px(0.))
                .right(px(0.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .px(px(18.))
                        .py(px(10.))
                        .rounded_full()
                        .bg(a(0x080D15, 0.9))
                        .border_1()
                        .border_color(a(0xFFFFFF, 0.14))
                        .shadow(shadow_float())
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(col(0xF4F8FC))
                        .child(toast.message.clone()),
                )
                .into_any_element(),
        )
    }
}

fn audio_lang_only(track: &AudioTrack) -> String {
    language_label(&track.language)
}

fn normalized_audio_title(track: &AudioTrack) -> Option<String> {
    let title = track.title.as_deref()?.trim();
    if title.is_empty() {
        return None;
    }
    let lang_label = language_label(&track.language);
    if title.eq_ignore_ascii_case(&lang_label) || normalize_language_code(title) == track.language {
        return None;
    }
    Some(title.to_string())
}

fn audio_track_label(track: &AudioTrack) -> String {
    let mut parts = vec![language_label(&track.language)];
    if let Some(title) = normalized_audio_title(track) {
        parts.push(title);
    }
    parts.push(codec_label(&track.codec));
    parts.push(channel_label(track.channels, track.channel_layout.as_deref()));
    parts.join(" · ")
}

fn subtitle_track_short_label(listing: &SubtitleListing, key: &str, language: &str) -> String {
    let base = language_label(language);
    if listing.embedded.iter().any(|e| key == format!("embedded:{}", e.stream_index)) {
        format!("{base} · Gömülü")
    } else if listing.sidecars.iter().any(|e| key == format!("sidecar:{}", e.id)) {
        format!("{base} · Dosya")
    } else {
        base
    }
}

fn format_speed(speed: f64) -> String {
    if (speed - speed.round()).abs() < 0.001 {
        format!("{:.0}", speed)
    } else {
        format!("{:.2}", speed).trim_end_matches('0').to_string()
    }
}

impl Render for PlayerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        self.window_size = (f32::from(size.width), f32::from(size.height));
        // Yeni video yüzeyi oluşturulduğunda en üst sırayı alabilir; cam kontrol
        // katmanını mpv'nin üzerinde tut.
        if self.overlay_hwnd != 0 && self.mpv.is_some() {
            win::make_topmost(self.overlay_hwnd);
        }
        let settings = self.settings(cx);
        let active_marker = self.active_marker();
        let subtitle_layer = self.subtitle_layer(&settings);
        let center_state = self.render_center_state(&settings, cx);
        let top_bar = if self.controls_visible { Some(self.render_top_bar(cx)) } else { None };
        let tray = if self.controls_visible { Some(self.render_tray(&settings, cx)) } else { None };
        let panel = if self.panel.is_some() { Some(self.render_panel(&settings, cx)) } else { None };
        let toast = self.render_toast();

        let mut root = div()
            .relative()
            .size_full()
            .track_focus(&self.focus_handle)
            .font_family("Segoe UI Variable Text")
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.handle_key(event, window, cx)))
            .on_mouse_move(cx.listener(|this, _event: &MouseMoveEvent, _w, cx| {
                if !this.controls_visible || unix_now() - this.last_activity_ms > 120 {
                    this.note_activity();
                    cx.notify();
                }
            }));

        if let Some(layer) = subtitle_layer {
            root = root.child(layer);
        }
        // Tıklama katmanı: altyazının üstünde, kontrollerin altında, şeffaf.
        root = root.child(
            div()
                .id("video-click-layer")
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .size_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        this.focus_handle.focus(window, cx);
                        this.note_activity();
                        if event.click_count >= 2 {
                            this.toggle_fullscreen(cx);
                        } else if this.panel.is_some() {
                            this.panel = None;
                            cx.notify();
                        } else if this.controls_visible {
                            this.toggle_play(cx);
                        } else {
                            cx.notify();
                        }
                    }),
                ),
        );
        if let Some(state) = center_state {
            root = root.child(state);
        }
        if let Some(marker) = active_marker {
            root = root.child(self.skip_pill(&marker, cx));
        }
        if let Some(bar) = top_bar {
            root = root.child(bar);
        }
        if let Some(tray) = tray {
            root = root.child(tray);
        }
        if let Some(panel) = panel {
            root = root.child(panel);
        }
        if let Some(toast) = toast {
            root = root.child(toast);
        }
        root
    }
}
