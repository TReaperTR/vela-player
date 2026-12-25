//! Vela ana penceresi: ana sayfa, kütüphane, ayarlar, detay ve eşleştirme.

use crate::core::filename::*;
use crate::core::languages::{language_label, COMMON_LANGUAGES};
use crate::core::library::*;
use crate::core::metadata::{fetch_cinemeta_meta, search_cinemeta};
use crate::core::models::*;
use crate::core::picker;
use crate::core::store::{apply_subtitle_change, bin_path, data_dir, Store};
use crate::core::subtitles::test_open_subtitles_key;
use crate::core::subtitle_styles::{font_family_css, parse_hex, preset_style, PRESETS};
use crate::core::win;
use crate::ui::player::{LaunchData, PlayerView};
use crate::ui::theme::*;
use gpui::prelude::*;
use gpui::{
    div, img, linear_gradient, px, size, AnyElement, Bounds, Context, FontWeight, MouseButton,
    MouseDownEvent, ObjectFit, SharedString, TitlebarOptions, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions,
};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Home,
    Library,
    Settings,
}

#[derive(Clone)]
pub enum Modal {
    None,
    Details { collection_id: String, confirm_remove: bool },
    Match { collection_id: String, media_type: String },
}

pub struct ToastState {
    pub message: String,
    pub until: i64,
}

pub struct VelaApp {
    pub store: Store,
    pub data_dir: PathBuf,
    pub ffmpeg_path: String,
    pub ffprobe_path: String,
    pub mpv_path: String,
    pub collections: Vec<CollectionView>,
    pub continue_watching: Vec<ContinueEntry>,
    pub nav: Nav,
    pub filter: Option<MediaKind>,
    pub modal: Modal,
    pub match_results: Vec<MetadataSearchResult>,
    pub match_loading: bool,
    pub match_error: Option<String>,
    pub matching_candidate: Option<String>,
    pub toast: Option<ToastState>,
    pub scanning: bool,
    pub osd_testing: bool,
    pub osd_message: Option<(bool, String)>,
    pub now: i64,
}

impl VelaApp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let dir = data_dir();
        let mut store = Store::open(&dir);
        let ffmpeg_path = bin_path("ffmpeg");
        let ffprobe_path = bin_path("ffprobe");
        let mpv_path = bin_path("mpv");
        if !store.data.demo_seeded {
            seed_demo(&mut store, &demo_dir(), &ffprobe_path, true);
        }
        let mut app = Self {
            store,
            data_dir: dir,
            ffmpeg_path,
            ffprobe_path,
            mpv_path,
            collections: Vec::new(),
            continue_watching: Vec::new(),
            nav: Nav::Home,
            filter: None,
            modal: Modal::None,
            match_results: Vec::new(),
            match_loading: false,
            match_error: None,
            matching_candidate: None,
            toast: None,
            scanning: false,
            osd_testing: false,
            osd_message: None,
            now: unix_now(),
        };
        app.reload();
        let _ = cx;
        app
    }

    pub fn reload(&mut self) {
        self.now = unix_now();
        self.collections = build_collections(&self.store.data);
        self.continue_watching = build_continue(&self.store.data, &self.collections);
    }

    pub fn collection(&self, id: &str) -> Option<&CollectionView> {
        self.collections.iter().find(|c| c.id == id)
    }

    pub fn toast(&mut self, cx: &mut Context<Self>, message: impl Into<String>) {
        let until = unix_now() + 2600;
        self.toast = Some(ToastState { message: message.into(), until });
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2750)).await;
            let _ = this.update(cx, |this, cx| {
                if this.toast.as_ref().map(|t| t.until <= unix_now() + 80).unwrap_or(false) {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ---------- Oynatma başlatma ----------

    pub fn start_file(&mut self, file_id: &str, window: &mut Window, cx: &mut Context<Self>, restart: bool) {
        let Some(file) = self.store.file(file_id).cloned() else {
            self.toast(cx, "Dosya kütüphanede bulunamadı.");
            return;
        };
        if file.probe.is_none() {
            self.toast(cx, file.probe_error.clone().unwrap_or_else(|| "Bu dosya çözümlenemedi.".into()));
            return;
        }
        let progress = self.store.data.progress.get(file_id);
        let duration = file.probe.as_ref().map(|p| p.duration_ms).unwrap_or(0);
        let start_ms = if restart {
            0
        } else if let Some(p) = progress {
            if is_in_progress(Some(p), duration) { p.position_ms } else { 0 }
        } else {
            0
        };
        self.open_player(file, start_ms, window, cx);
    }

    pub fn start_collection(&mut self, collection_id: &str, window: &mut Window, cx: &mut Context<Self>, restart: bool) {
        let Some(collection) = self.collection(collection_id).cloned() else { return };
        // Seride: yarım kalan bölüm varsa oradan, yoksa ilk izlenmemiş bölümden başla.
        let mut chosen: Option<&EpisodeView> = None;
        for ep in &collection.episodes {
            let progress = self.store.data.progress.get(&ep.file.id);
            let duration = ep.file.probe.as_ref().map(|p| p.duration_ms).unwrap_or(0);
            if is_in_progress(progress, duration) {
                chosen = Some(ep);
                break;
            }
        }
        let chosen = chosen.or_else(|| {
            collection.episodes.iter().find(|ep| {
                let p = self.store.data.progress.get(&ep.file.id);
                !p.map(|x| x.finished).unwrap_or(false)
            })
        });
        let chosen = chosen.or_else(|| collection.episodes.first());
        if let Some(ep) = chosen {
            self.start_file(&ep.file.id, window, cx, restart);
        }
    }

    fn open_player(&mut self, file: MediaFile, start_ms: i64, window: &mut Window, cx: &mut Context<Self>) {
        let library_hwnd = win::hwnd_from_gpui(window).unwrap_or(0);
        let app = cx.entity();
        let launch = LaunchData {
            app,
            library_hwnd,
            file_id: file.id.clone(),
            start_ms,
            fullscreen: true,
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1400.), px(860.)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("Vela Oynatıcı".into()), appears_transparent: true, traffic_light_position: None }),
            focus: true,
            show: true,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let task = cx.open_window(options, move |window, cx| {
            let player = cx.new(|cx| PlayerView::new(cx, window, launch));
            let weak_player = player.downgrade();
            window.on_window_should_close(cx, move |_window, cx| {
                let _ = weak_player.update(cx, |player, cx| player.on_external_close(cx));
                true
            });
            player
        });
        task.detach_and_log_err(cx);
        if library_hwnd != 0 {
            win::hide_window(library_hwnd);
        }
    }

    // ---------- Kütüphane işlemleri ----------

    fn add_folder(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        cx.notify();
        let ffprobe = self.ffprobe_path.clone();
        let existing = self.store.data.files.clone();
        cx.spawn(async move |this, cx| {
            let picked = cx.background_executor().spawn(async { picker::pick_folder() }).await;
            let Some(folder) = picked else {
                let _ = this.update(cx, |this, cx| { this.scanning = false; cx.notify(); });
                return;
            };
            // Arka plan yalnızca tarar; diske yazmaz. Birleştirme canlı kayıt üzerinde yapılır.
            let folder_for_scan = folder.clone();
            let outcome = cx
                .background_executor()
                .spawn(async move { scan_media_paths(&[folder_for_scan], &existing, &ffprobe) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if std::path::Path::new(&folder).is_dir() {
                    let resolved = std::fs::canonicalize(&folder).unwrap_or_else(|_| PathBuf::from(&folder));
                    let resolved = resolved.to_string_lossy().to_string();
                    if !this.store.data.folders.contains(&resolved) {
                        this.store.data.folders.push(resolved);
                    }
                }
                merge_files(&mut this.store.data.files, outcome.files.clone());
                this.store.save();
                this.scanning = false;
                this.reload();
                if outcome.added > 0 {
                    this.toast(cx, format!("{} yapım kütüphaneye eklendi.", outcome.added));
                } else if !outcome.errors.is_empty() {
                    this.toast(cx, outcome.errors[0].clone());
                } else {
                    this.toast(cx, "Yeni video bulunamadı; mevcut kayıtlar güncel.");
                }
                cx.notify();
            });
        }).detach();
    }

    fn add_files(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        cx.notify();
        let ffprobe = self.ffprobe_path.clone();
        let existing = self.store.data.files.clone();
        cx.spawn(async move |this, cx| {
            let picked = cx.background_executor().spawn(async { picker::pick_video_files() }).await;
            if picked.is_empty() {
                let _ = this.update(cx, |this, cx| { this.scanning = false; cx.notify(); });
                return;
            }
            let outcome = cx
                .background_executor()
                .spawn(async move { scan_media_paths(&picked, &existing, &ffprobe) })
                .await;
            let _ = this.update(cx, |this, cx| {
                merge_files(&mut this.store.data.files, outcome.files.clone());
                this.store.save();
                this.scanning = false;
                this.reload();
                if outcome.added > 0 {
                    this.toast(cx, format!("{} video eklendi.", outcome.added));
                } else if !outcome.errors.is_empty() {
                    this.toast(cx, outcome.errors[0].clone());
                } else {
                    this.toast(cx, "Seçilen dosyalar zaten kütüphanede.");
                }
                cx.notify();
            });
        }).detach();
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        cx.notify();
        let ffprobe = self.ffprobe_path.clone();
        let folders = self.store.data.folders.clone();
        let existing = self.store.data.files.clone();
        cx.spawn(async move |this, cx| {
            let (outcome, missing_ids) = cx.background_executor().spawn(async move {
                let outcome = if folders.is_empty() {
                    ScanOutcome::default()
                } else {
                    scan_media_paths(&folders, &existing, &ffprobe)
                };
                let missing_ids: Vec<String> = existing
                    .iter()
                    .filter(|file| !std::path::Path::new(&file.file_path).exists())
                    .map(|file| file.id.clone())
                    .collect();
                (outcome, missing_ids)
            }).await;
            let _ = this.update(cx, |this, cx| {
                merge_files(&mut this.store.data.files, outcome.files.clone());
                let mut removed = 0usize;
                for id in &missing_ids {
                    let Some(target) = this.store.data.files.iter().find(|f| &f.id == id).cloned() else { continue };
                    this.store.data.files.retain(|f| &f.id != id);
                    this.store.data.progress.remove(id);
                    this.store.data.installed_subtitles.remove(id);
                    if !this.store.data.files.iter().any(|f| f.collection_id == target.collection_id) {
                        this.store.data.matches.remove(&target.collection_id);
                    }
                    removed += 1;
                }
                this.store.save();
                this.scanning = false;
                this.reload();
                let added = outcome.added;
                let msg = if added > 0 || removed > 0 {
                    format!("Tarama tamamlandı: {added} yeni, {removed} kaldırılan kayıt.")
                } else if !outcome.errors.is_empty() {
                    outcome.errors[0].clone()
                } else {
                    "Kütüphane güncel.".into()
                };
                this.toast(cx, msg);
                cx.notify();
            });
        }).detach();
    }

    fn restore_demo(&mut self, cx: &mut Context<Self>) {
        let ffprobe = self.ffprobe_path.clone();
        let mut store = self.store.clone();
        let added = seed_demo(&mut store, &demo_dir(), &ffprobe, false);
        self.store = store;
        self.reload();
        self.toast(cx, if added > 0 { format!("Örnek koleksiyon geri yüklendi ({added} dosya).") } else { "Örnek koleksiyon zaten kütüphanede.".into() });
        cx.notify();
    }

    #[allow(dead_code)]
    fn remove_file(&mut self, file_id: &str, cx: &mut Context<Self>) {
        let mut store = self.store.clone();
        remove_file_from_store(&mut store, file_id);
        self.store = store;
        self.reload();
        if let Modal::Details { collection_id, .. } = self.modal.clone() {
            if self.collection(&collection_id).is_none() {
                self.modal = Modal::None;
            }
        }
        self.toast(cx, "Kayıt kütüphaneden kaldırıldı. Disk dosyanız silinmedi.");
        cx.notify();
    }

    fn remove_collection(&mut self, collection_id: &str, cx: &mut Context<Self>) {
        let mut store = self.store.clone();
        remove_collection_from_store(&mut store, collection_id);
        self.store = store;
        self.modal = Modal::None;
        self.reload();
        self.toast(cx, "Yapım kütüphaneden kaldırıldı. Disk dosyalarınız silinmedi.");
        cx.notify();
    }

    // ---------- Meta veri eşleştirme ----------

    fn open_details(&mut self, collection_id: &str, cx: &mut Context<Self>) {
        self.modal = Modal::Details { collection_id: collection_id.to_string(), confirm_remove: false };
        cx.notify();
    }

    fn open_match(&mut self, collection_id: &str, media_type: &str, cx: &mut Context<Self>) {
        let Some(collection) = self.collection(collection_id).cloned() else { return };
        let initial_type = if media_type == "series" { "series" } else { "movie" };
        self.modal = Modal::Match { collection_id: collection_id.to_string(), media_type: initial_type.to_string() };
        self.match_results.clear();
        self.match_error = None;
        self.matching_candidate = None;
        self.run_match_search(collection_id, collection.first_title(), initial_type, cx);
    }

    fn run_match_search(&mut self, _collection_id: &str, query: String, media_type: &str, cx: &mut Context<Self>) {
        self.match_loading = true;
        self.match_error = None;
        self.match_results.clear();
        cx.notify();
        let media_type_owned = media_type.to_string();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { search_cinemeta(&query, &media_type_owned) }).await;
            let _ = this.update(cx, |this, cx| {
                this.match_loading = false;
                match result {
                    Ok(results) => {
                        if results.is_empty() {
                            this.match_error = Some("Cinemeta kataloğunda bu adla bir yapım bulunamadı. Diğer sekmeyi deneyebilirsiniz.".into());
                        }
                        this.match_results = results;
                    }
                    Err(error) => this.match_error = Some(error),
                }
                cx.notify();
            });
        }).detach();
    }

    fn apply_match(&mut self, collection_id: &str, candidate: MetadataSearchResult, cx: &mut Context<Self>) {
        if self.matching_candidate.is_some() {
            return;
        }
        self.matching_candidate = Some(candidate.id.clone());
        cx.notify();
        let collection_id = collection_id.to_string();
        let candidate_id = candidate.id.clone();
        let media_type = candidate.media_type.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { fetch_cinemeta_meta(&candidate_id, &media_type) }).await;
            let _ = this.update(cx, |this, cx| {
                this.matching_candidate = None;
                match result {
                    Ok(meta) => {
                        this.store.data.matches.insert(collection_id.clone(), meta.clone());
                        this.store.save();
                        this.modal = Modal::Details { collection_id, confirm_remove: false };
                        this.reload();
                        this.toast(cx, format!("{} Cinemeta ile eşleştirildi. Intro ve altyazı verileri hazır.", meta.name));
                    }
                    Err(error) => {
                        this.toast(cx, format!("Eşleştirme yapılamadı: {error}"));
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    fn unmatch(&mut self, collection_id: &str, cx: &mut Context<Self>) {
        self.store.data.matches.remove(collection_id);
        self.store.save();
        self.reload();
        self.toast(cx, "Eşleştirme kaldırıldı.");
        cx.notify();
    }

    // ---------- Ayarlar ----------

    fn change_subtitle_style(&mut self, cx: &mut Context<Self>, preset: Option<&str>, field: Option<(&str, &str)>) {
        let current = self.store.data.settings.subtitles.clone();
        let next = apply_subtitle_change(&current, preset, field);
        self.store.data.settings.subtitles = next;
        self.store.save();
        self.reload();
        cx.notify();
    }

    fn toggle_preferred_language(&mut self, code: &str, cx: &mut Context<Self>) {
        let code = code.to_string();
        let settings = &mut self.store.data.settings;
        for list in [&mut settings.preferred_subtitle_languages, &mut settings.preferred_audio_languages] {
            if let Some(index) = list.iter().position(|c| c == &code) {
                if list.len() > 1 {
                    list.remove(index);
                }
            } else {
                list.insert(0, code.clone());
                list.truncate(6);
            }
        }
        self.store.save();
        self.reload();
        cx.notify();
    }

    fn test_osd(&mut self, cx: &mut Context<Self>) {
        if self.osd_testing {
            return;
        }
        self.osd_testing = true;
        self.osd_message = None;
        cx.notify();
        let key = self.store.data.settings.effective_api_key();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { test_open_subtitles_key(&key) }).await;
            let _ = this.update(cx, |this, cx| {
                this.osd_testing = false;
                this.osd_message = Some(result);
                cx.notify();
            });
        }).detach();
    }

    // ---------- Render ----------

    fn nav_button(&self, nav: Nav, label: &'static str, icon_name: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let active = self.nav == nav;
        div()
            .id(SharedString::from(format!("nav-{label}")))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(5.))
            .w(px(64.))
            .h(px(62.))
            .rounded(px(20.))
            .cursor_pointer()
            .bg(if active { a(ACCENT, 0.14) } else { a(0xFFFFFF, 0.0) })
            .text_color(if active { col(ACCENT) } else { col(TEXT_MUTED) })
            .hover(move |style| style.bg(if active { a(ACCENT, 0.17) } else { a(0xFFFFFF, 0.07) }).text_color(if active { col(ACCENT) } else { col(TEXT) }))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _window, cx| {
                this.nav = nav;
                cx.notify();
            }))
            .child(icon(icon_name, 21., if active { ACCENT } else { 0xA7B2C0 }))
            .child(div().text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).child(label))
            .into_any_element()
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .items_center()
            .w(px(88.))
            .py(px(16.))
            .rounded(px(30.))
            .bg(a(0x0A0F17, 0.78))
            .border_1()
            .border_color(a(0xFFFFFF, 0.08))
            .shadow(shadow_glass())
            .child(
                // Logo: yelkenli hilal + oynatma ışığı
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(50.))
                    .rounded(px(18.))
                    .bg(gpui::linear_gradient(140., gpui::linear_color_stop(col(0xD7FF88), 0.), gpui::linear_color_stop(col(0x6CF2D0), 1.)))
                    .shadow(vec![glow(ACCENT, 0.28, 26.0, 8.0)])
                    .child(icon("play", 23., 0x07120A)),
            )
            .child(div().h(px(22.)))
            .child(self.nav_button(Nav::Home, "Ana Sayfa", "home", cx))
            .child(div().h(px(8.)))
            .child(self.nav_button(Nav::Library, "Kütüphane", "library", cx))
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.))
                    .child(div().text_size(px(10.)).text_color(col(TEXT_MUTED)).child(format!("v{}", APP_VERSION)))
                    .child(div().w(px(26.)).h(px(1.)).bg(a(0xFFFFFF, 0.08))),
            )
            .child(div().h(px(10.)))
            .child(self.nav_button(Nav::Settings, "Ayarlar", "settings", cx))
            .into_any_element()
    }

    fn render_header(&self, title: &str, subtitle: String, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .h(px(58.))
            .flex_none()
            .pr(px(130.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(25.)).font_weight(FontWeight::BOLD).font_family("Segoe UI Variable Display").text_color(col(TEXT)).child(title.to_string()))
                    .child(div().text_size(px(12.5)).text_color(col(TEXT_MUTED)).child(subtitle)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        glass_pill()
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _window, cx| this.add_files(cx)))
                            .child(icon("file", 16., 0xDCE5EF))
                            .child("Dosya ekle"),
                    )
                    .child(
                        glass_pill()
                            .bg(a(ACCENT, 0.16))
                            .border_color(a(ACCENT, 0.34))
                            .text_color(col(0xE8FFD0))
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _window, cx| this.add_folder(cx)))
                            .child(icon(if self.scanning { "loader" } else { "folder" }, 16., ACCENT))
                            .child(if self.scanning { "Taranıyor…" } else { "Klasör ekle" }),
                    ),
            )
            .into_any_element()
    }

    fn hero(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let featured = self
            .collections
            .iter()
            .find(|c| c.id == "series:aurora-protokolu")
            .or_else(|| self.collections.first())?;
        let collection = featured.clone();
        let accent = collection.accent;
        let title = collection.title.clone();
        let desc = collection
            .description
            .clone()
            .unwrap_or_else(|| "Yerel kütüphanenizden bir yapım seçin; Vela gerisini sinema keyfine bırakır.".into());
        let year = collection.year.clone().unwrap_or_default();
        let kind_label = if collection.kind == MediaKind::Episode { "DİZİ" } else { "FİLM" };
        let rating = collection.rating.clone().unwrap_or_default();
        let genres = if collection.genres.is_empty() { String::new() } else { format!(" · {}", collection.genres.join(" · ")) };
        let episode_count = collection.episodes.len();
        let ep_label = if collection.kind == MediaKind::Episode {
            format!("{} bölüm", episode_count)
        } else {
            format_clock(collection.total_duration_ms(), false)
        };

        let progress_entry = collection.episodes.iter().find_map(|ep| {
            let p = self.store.data.progress.get(&ep.file.id)?;
            let duration = ep.file.probe.as_ref().map(|p| p.duration_ms).unwrap_or(0);
            if is_in_progress(Some(p), duration) { Some((ep.clone(), p.position_ms, duration)) } else { None }
        });
        let first_ep = collection.episodes.first().cloned();
        let play_label = if let Some((ep, _, _)) = &progress_entry {
            format!("Devam et · {}", ep.code)
        } else if collection.kind == MediaKind::Episode {
            format!("Oynat · {}", first_ep.as_ref().map(|e| e.code.clone()).unwrap_or_default())
        } else {
            "Oynat".into()
        };

        let bg_key = collection.background.as_deref().map(art_key_for);
        let backdrop = match bg_key.clone() {
            Some(src) => div().absolute().top(px(0.)).left(px(0.)).size_full().child(img(SharedString::from(src)).size_full().object_fit(ObjectFit::Cover)),
            None => div(),
        };
        let play_cid = collection.id.clone();
        let details_cid = collection.id.clone();

        // Sağdaki cam bilgi kartı
        let info_probe = collection.files.first().and_then(|f| f.probe.clone());
        let mut info_rows: Vec<(String, String)> = Vec::new();
        if let Some(p) = &info_probe {
            info_rows.push(("Görüntü".into(), format!("{} · {}", format_resolution(p.width, p.height), codec_label(p.video_codec.as_deref().unwrap_or("")))));
            let audio_langs: Vec<String> = {
                let mut langs: Vec<String> = p.audio.iter().map(|t| language_label(&t.language)).collect();
                langs.dedup();
                langs
            };
            info_rows.push(("Ses".into(), if audio_langs.is_empty() { "—".into() } else { format!("{} parça · {}", p.audio.len(), audio_langs.join(", ")) }));
            info_rows.push(("Altyazı".into(), format!("{} gömülü · dış dosyalar", p.subtitles.len())));
            info_rows.push(("Boyut".into(), format!("{} · {}", format_bytes(p.size_bytes), format_bitrate(p.bitrate))));
        }

        Some(
            div()
                .relative()
                .w_full()
                .h(px(338.))
                .flex_none()
                .rounded(px(30.))
                .overflow_hidden()
                .border_1()
                .border_color(a(0xFFFFFF, 0.09))
                .bg(linear_gradient(130., gpui::linear_color_stop(col(accent.1), 0.), gpui::linear_color_stop(col(0x070A10), 1.)))
                .shadow(shadow_glass())
                .child(backdrop)
                .child(div().absolute().top(px(0.)).left(px(0.)).size_full().bg(linear_gradient(90., gpui::linear_color_stop(a(0x030509, 0.94), 0.), gpui::linear_color_stop(a(0x030509, 0.1), 1.))))
                .child(div().absolute().top(px(0.)).left(px(0.)).size_full().bg(linear_gradient(180., gpui::linear_color_stop(a(0x030509, 0.0), 0.45), gpui::linear_color_stop(a(0x030509, 0.7), 1.))))
                .child(
                    div()
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .size_full()
                        .flex()
                        .flex_col()
                        .justify_end()
                        .p(px(34.))
                        .gap(px(9.))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.))
                                        .rounded_full()
                                        .bg(a(ACCENT, 0.18))
                                        .border_1()
                                        .border_color(a(ACCENT, 0.35))
                                        .px(px(11.))
                                        .py(px(5.))
                                        .child(icon("sparkle", 12., ACCENT))
                                        .child(div().text_size(px(10.5)).font_weight(FontWeight::BOLD).text_color(col(0xD9FF9A)).child("VELA SEÇKİSİ")),
                                )
                                .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(a(0xFFFFFF, 0.72)).child(format!("{kind_label}  ·  {year}  ·  {ep_label}{genres}"))),
                        )
                        .child(
                            div()
                                .max_w(px(650.))
                                .text_size(px(54.))
                                .line_height(px(58.))
                                .font_weight(FontWeight::BOLD)
                                .font_family("Segoe UI Variable Display")
                                .text_color(col(0xFFFFFF))
                                .child(title),
                        )
                        .child(
                            div()
                                .max_w(px(570.))
                                .text_size(px(14.))
                                .line_height(px(21.))
                                .text_color(a(0xE8EEF5, 0.82))
                                .line_clamp(2)
                                .child(desc),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(11.))
                                .mt(px(6.))
                                .child(
                                    primary_button()
                                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, window, cx| this.start_collection(&play_cid, window, cx, false)))
                                        .child(icon("play", 17., ACCENT_DARK))
                                        .child(play_label),
                                )
                                .child(
                                    glass_pill()
                                        .bg(a(0x0B1018, 0.62))
                                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _window, cx| this.open_details(&details_cid, cx)))
                                        .child(icon("info", 16., 0xE5EDF5))
                                        .child("Detaylar"),
                                )
                                .when(!rating.is_empty(), |row| {
                                    row.child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(5.))
                                            .ml(px(4.))
                                            .child(icon("star", 13., 0xFFD66B))
                                            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(a(0xFFFFFF, 0.86)).child(rating)),
                                    )
                                }),
                        ),
                )
                .when(!info_rows.is_empty(), |hero| {
                    hero.child(
                        div()
                            .absolute()
                            .right(px(26.))
                            .bottom(px(26.))
                            .w(px(248.))
                            .p(px(16.))
                            .rounded(px(22.))
                            .bg(a(0x080C14, 0.62))
                            .border_1()
                            .border_color(a(0xFFFFFF, 0.12))
                            .shadow(shadow_float())
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(div().flex().flex_row().items_center().gap(px(7.)).child(icon("film", 14., ACCENT)).child(div().text_size(px(11.5)).font_weight(FontWeight::BOLD).text_color(col(0xE9FFD2)).child("SEANS BİLGİSİ")))
                            .children(info_rows.into_iter().map(|(k, v)| {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(div().text_size(px(10.5)).text_color(col(TEXT_MUTED)).child(k))
                                    .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(col(0xF1F5F9)).child(v))
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    fn poster_card(&self, collection: &CollectionView, width: f32, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let cid = collection.id.clone();
        let title = collection.title.clone();
        let year = collection.year.clone().unwrap_or_default();
        let kind_label = if collection.kind == MediaKind::Episode { format!("Dizi · {} bölüm", collection.episodes.len()) } else { "Film".into() };
        let poster_key = collection.poster.as_deref().map(art_key_for);
        let accent = collection.accent;
        let progress = collection.episodes.iter().find_map(|ep| {
            let p = self.store.data.progress.get(&ep.file.id)?;
            let d = ep.file.probe.as_ref().map(|p| p.duration_ms).unwrap_or(0);
            if is_in_progress(Some(p), d) { Some(progress_percent(Some(p), d)) } else { None }
        });
        let matched = collection.matched;

        let mut art = div()
            .relative()
            .w(px(width))
            .h(px(height))
            .rounded(px(24.))
            .overflow_hidden()
            .bg(linear_gradient(150., gpui::linear_color_stop(col(accent.0), 0.), gpui::linear_color_stop(col(0x0A0F18), 1.)))
            .border_1()
            .border_color(a(0xFFFFFF, 0.08));
        art = art.child(
            div()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(div().text_size(px(64.)).font_weight(FontWeight::BOLD).text_color(a(0xFFFFFF, 0.16)).child(title_initial(&title))),
        );
        if let Some(src) = poster_key {
            art = art.child(div().absolute().top(px(0.)).left(px(0.)).size_full().child(img(SharedString::from(src)).size_full().object_fit(ObjectFit::Cover)));
        }
        art = art.child(div().absolute().top(px(0.)).left(px(0.)).size_full().bg(linear_gradient(180., gpui::linear_color_stop(a(0x020408, 0.0), 0.42), gpui::linear_color_stop(a(0x020408, 0.88), 1.))));
        if let Some(percent) = progress {
            let line = div().absolute().bottom(px(0.)).left(px(0.)).h(px(4.)).w(px(width)).bg(a(0xFFFFFF, 0.16));
            art = art.child(line.child(div().h_full().w(px(width * percent / 100.0)).rounded_full().bg(col(ACCENT))));
        }
        art = art.child(
            div()
                .absolute()
                .left(px(16.))
                .right(px(16.))
                .bottom(px(15.))
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_size(px(17.)).font_weight(FontWeight::BOLD).font_family("Segoe UI Variable Display").text_color(col(0xFFFFFF)).truncate().child(title))
                .child(div().text_size(px(11.5)).text_color(a(0xFFFFFF, 0.62)).child(format!("{kind_label}{}", if year.is_empty() { String::new() } else { format!(" · {year}") }))),
        );
        // Sağ üst rozet
        art = art.child(
            div()
                .absolute()
                .top(px(12.))
                .right(px(12.))
                .px(px(9.))
                .py(px(4.))
                .rounded_full()
                .bg(a(0x070B12, 0.62))
                .border_1()
                .border_color(a(0xFFFFFF, 0.12))
                .text_size(px(9.5))
                .font_weight(FontWeight::BOLD)
                .text_color(if matched { col(0xDFFFB0) } else { col(0xFFD9A6) })
                .child(if matched { "EŞLEŞTİ" } else { "YEREL" }),
        );

        div()
            .id(SharedString::from(format!("card-{}", collection.id)))
            .cursor_pointer()
            .flex_none()
            .hover(|style| style.opacity(0.93))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _window, cx| this.open_details(&cid, cx)))
            .child(art)
            .into_any_element()
    }

    fn render_continue_card(&self, entry: &ContinueEntry, cx: &mut Context<Self>) -> AnyElement {
        let file_id = entry.file_id.clone();
        let cid = entry.collection_id.clone();
        let bg = entry
            .background
            .as_deref()
            .or(entry.poster.as_deref())
            .map(art_key_for);
        let title = entry.episode_title.clone();
        let code = entry.episode_code.clone();
        let collection_title = entry.collection_title.clone();
        let percent = entry.percent;
        let remaining = format!("{} kaldı", format_clock((entry.duration_ms - entry.position_ms).max(0), false));
        let mut card = div()
            .relative()
            .w(px(288.))
            .h(px(162.))
            .flex_none()
            .rounded(px(22.))
            .overflow_hidden()
            .bg(a(0x101722, 1.0))
            .border_1()
            .border_color(a(0xFFFFFF, 0.08));
        if let Some(src) = bg {
            card = card.child(div().absolute().top(px(0.)).left(px(0.)).size_full().child(img(SharedString::from(src)).size_full().object_fit(ObjectFit::Cover)));
        }
        card = card
            .child(div().absolute().top(px(0.)).left(px(0.)).size_full().bg(linear_gradient(180., gpui::linear_color_stop(a(0x020408, 0.05), 0.2), gpui::linear_color_stop(a(0x020408, 0.9), 1.))))
            .child(
                div()
                    .absolute()
                    .left(px(14.))
                    .right(px(14.))
                    .bottom(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(10.5)).font_weight(FontWeight::BOLD).text_color(col(ACCENT)).child(format!("{code}  ·  {remaining}")))
                    .child(div().text_size(px(15.5)).font_weight(FontWeight::BOLD).text_color(col(0xFFFFFF)).truncate().child(title))
                    .child(div().text_size(px(11.5)).text_color(a(0xFFFFFF, 0.62)).truncate().child(collection_title)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(12.))
                    .left(px(12.))
                    .size(px(34.))
                    .rounded_full()
                    .bg(a(0x070B12, 0.66))
                    .border_1()
                    .border_color(a(0xFFFFFF, 0.18))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("play", 15., 0xFFFFFF)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .bottom(px(0.))
                    .h(px(4.))
                    .bg(a(0xFFFFFF, 0.14))
                    .child(div().h_full().w(px(288.0 * percent / 100.0)).rounded_full().bg(col(ACCENT))),
            );
        let _ = cid;
        div()
            .id(SharedString::from(format!("continue-{}", entry.file_id)))
            .cursor_pointer()
            .flex_none()
            .hover(|style| style.opacity(0.93))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, window, cx| this.start_file(&file_id, window, cx, false)))
            .child(card)
            .into_any_element()
    }

    fn render_home(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut content = div().flex().flex_col().gap(px(18.)).w_full();

        if self.collections.is_empty() {
            content = content.child(
                glass(30.)
                    .w_full()
                    .p(px(44.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .child(icon("folder", 42., ACCENT))
                    .child(div().text_size(px(23.)).font_weight(FontWeight::BOLD).child("Kütüphanen şimdilik sessiz"))
                    .child(div().text_size(px(14.)).text_color(col(TEXT_SOFT)).child("Dizi veya film klasörünü ekle; Vela kalan her şeyi kendisi halleder."))
                    .child(primary_button().mt(px(8.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.add_folder(cx))).child(icon("plus", 17., ACCENT_DARK)).child("Klasör ekle")),
            );
        } else if let Some(hero) = self.hero(cx) {
            content = content.child(hero);
        }

        if !self.continue_watching.is_empty() {
            content = content.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(11.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(section_title("İzlemeye devam et"))
                            .child(div().text_size(px(12.)).text_color(col(TEXT_MUTED)).child(format!("{} kayıt", self.continue_watching.len()))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(15.))
                            .overflow_hidden()
                            .children(self.continue_watching.iter().take(4).map(|entry| self.render_continue_card(entry, cx)).collect::<Vec<_>>()),
                    ),
            );
        }

        let mut grid = div().flex().flex_row().flex_wrap().gap(px(17.));
        for collection in &self.collections {
            grid = grid.child(self.poster_card(collection, 202., 292., cx));
        }
        // "+" ekleme kartı
        grid = grid.child(
            div()
                .id("add-folder-card")
                .w(px(202.))
                .h(px(292.))
                .flex_none()
                .rounded(px(24.))
                .border_1()
                .border_color(a(0xFFFFFF, 0.12))
                .bg(a(0xFFFFFF, 0.035))
                .cursor_pointer()
                .hover(|style| style.bg(a(0xFFFFFF, 0.07)).border_color(a(ACCENT, 0.45)))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.add_folder(cx)))
                .child(div().size(px(48.)).rounded_full().bg(a(ACCENT, 0.14)).flex().items_center().justify_center().child(icon("plus", 22., ACCENT)))
                .child(div().text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD).text_color(col(TEXT)).child("Klasör ekle"))
                .child(div().text_size(px(11.5)).text_color(col(TEXT_MUTED)).child("Dizi ve filmlerini tara")),
        );

        content = content.child(
            div()
                .flex()
                .flex_col()
                .gap(px(11.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_baseline()
                                .gap(px(9.))
                                .child(section_title("Kütüphanen"))
                                .child(div().text_size(px(12.)).text_color(col(TEXT_MUTED)).child(format!("{} yapım", self.collections.len()))),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(col(TEXT_SOFT))
                                .cursor_pointer()
                                .hover(|style| style.text_color(col(ACCENT)))
                                .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| { this.nav = Nav::Library; cx.notify(); }))
                                .child("Tümünü gör  →"),
                        ),
                )
                .child(grid),
        );

        div()
            .id("home-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .scrollbar_width(px(6.))
            .pr(px(4.))
            .child(content)
            .into_any_element()
    }

    fn render_library(&self, cx: &mut Context<Self>) -> AnyElement {
        let filtered: Vec<&CollectionView> = self
            .collections
            .iter()
            .filter(|c| match self.filter {
                None => true,
                Some(MediaKind::Episode) => c.kind == MediaKind::Episode,
                Some(MediaKind::Movie) => c.kind == MediaKind::Movie,
            })
            .collect();

        let chip_button = |label: &'static str, value: Option<MediaKind>, cx: &mut Context<Self>| {
            let active = self.filter == value;
            chip(active)
                .id(SharedString::from(format!("filter-{label}")))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| { this.filter = value; cx.notify(); }))
                .child(label)
        };

        let mut grid = div().flex().flex_row().flex_wrap().gap(px(20.));
        for collection in &filtered {
            grid = grid.child(self.poster_card(collection, 224., 322., cx));
        }
        if filtered.is_empty() {
            grid = grid.child(
                glass_soft(24.)
                    .w_full()
                    .p(px(44.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child("Bu türde henüz bir yapım yok"))
                    .child(div().text_size(px(13.)).text_color(col(TEXT_MUTED)).child("Klasör ekleyerek kütüphaneni büyütebilirsin.")),
            );
        }

        div()
            .id("library-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .scrollbar_width(px(6.))
            .pr(px(4.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(chip_button("Tümü", None, cx))
                            .child(chip_button("Diziler", Some(MediaKind::Episode), cx))
                            .child(chip_button("Filmler", Some(MediaKind::Movie), cx)),
                    )
                    .child(div().text_size(px(12.)).text_color(col(TEXT_MUTED)).child(format!("{} yapım gösteriliyor", filtered.len()))),
            )
            .child(grid)
            .into_any_element()
    }

    fn stepper(&self, label: &'static str, value: String, field_dec: (&'static str, String), field_inc: (&'static str, String), cx: &mut Context<Self>) -> AnyElement {
        let (dk, dv) = field_dec;
        let (ik, iv) = field_inc;
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .gap(px(10.))
            .child(div().text_size(px(13.)).text_color(col(TEXT_SOFT)).child(label))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        icon_button(30.)
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.change_subtitle_style(cx, None, Some((dk, &dv)))))
                            .child(icon("minus", 14., 0xE5EDF5)),
                    )
                    .child(div().min_w(px(66.)).text_center().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(col(TEXT)).child(value))
                    .child(
                        icon_button(30.)
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.change_subtitle_style(cx, None, Some((ik, &iv)))))
                            .child(icon("plus", 14., 0xE5EDF5)),
                    ),
            )
            .into_any_element()
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let style = self.store.data.settings.subtitles.clone();
        let settings = self.store.data.settings.clone();

        // --- Altyazı görünümü kartı
        let mut preset_cards = div().flex().flex_row().flex_wrap().gap(px(10.));
        for preset in PRESETS {
            let active = style.preset_id == preset.id;
            let swatch = preset.swatch;
            let preview_style = preset_style(preset.id).unwrap_or_else(SubtitleStyle::default);
            let id = preset.id.to_string();
            preset_cards = preset_cards.child(
                div()
                    .id(SharedString::from(format!("preset-{}", preset.id)))
                    .w(px(194.))
                    .p(px(12.))
                    .rounded(px(18.))
                    .bg(if active { a(ACCENT, 0.12) } else { a(0xFFFFFF, 0.035) })
                    .border_1()
                    .border_color(if active { a(ACCENT, 0.55) } else { a(0xFFFFFF, 0.07) })
                    .cursor_pointer()
                    .hover(|s| s.bg(a(0xFFFFFF, 0.07)))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.change_subtitle_style(cx, Some(&id), None)))
                    .child(
                        div()
                            .relative()
                            .h(px(56.))
                            .w_full()
                            .rounded(px(12.))
                            .overflow_hidden()
                            .bg(linear_gradient(120., gpui::linear_color_stop(col(swatch.1), 0.), gpui::linear_color_stop(col(0x141B26), 1.)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_family(font_family_css(&preview_style.font_family))
                                    .font_weight(match preview_style.font_weight { w if w >= 700 => FontWeight::BOLD, w if w >= 600 => FontWeight::SEMIBOLD, w if w >= 500 => FontWeight::MEDIUM, _ => FontWeight::NORMAL })
                                    .text_color(col(parse_hex(&preview_style.color)))
                                    .px(px(10.))
                                    .py(px(4.))
                                    .rounded(px(preview_style.background_radius_px.min(12.0)))
                                    .bg(if preview_style.background_style == "none" { a(0x000000, 0.0) } else { a(0x000000, preview_style.background_opacity) })
                                    .child("Örnek altyazı"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(div().text_size(px(13.5)).font_weight(FontWeight::BOLD).text_color(col(TEXT)).child(preset.label))
                            .when(active, |row| row.child(icon("check", 15., ACCENT))),
                    )
                    .child(div().text_size(px(10.5)).text_color(col(TEXT_MUTED)).child(preset.tagline)),
            );
        }

        let size_val = format!("{} px", style.font_size_px as i32);
        let outline_val = format!("{:.1}", style.outline_width);
        let shadow_val = format!("{:.1}", style.shadow_strength);
        let opacity_val = format!("%{}", (style.background_opacity * 100.0).round() as i32);
        let bottom_val = format!("{} px", style.bottom_offset_px as i32);
        let width_val = format!("%{}", style.max_width_percent as i32);
        let dec = |value: f32, delta: f32| format!("{:.3}", (value + delta).max(0.0)).trim_end_matches('0').trim_end_matches('.').to_string();

        let subtitle_card = glass(26.)
            .flex_1()
            .p(px(22.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(px(16.5)).font_weight(FontWeight::BOLD).child("Altyazı görünümü"))
                            .child(div().text_size(px(12.)).text_color(col(TEXT_MUTED)).child("Netflix, Prime Video ve Apple TV+ tarzı hazır profiller ya da kendi ayarın.")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(col(if style.preset_id == "custom" { ACCENT } else { TEXT_SOFT }))
                            .child(if style.preset_id == "custom" { "Özel görünüm".to_string() } else { PRESETS.iter().find(|p| p.id == style.preset_id).map(|p| format!("Profil: {}", p.label)).unwrap_or_else(|| "Profil".into()) }),
                    ),
            )
            .child(preset_cards)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(18.))
                    .items_start()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(9.))
                            .child(self.stepper("Yazı boyutu", size_val, ("font_size", dec(style.font_size_px, -2.0)), ("font_size", dec(style.font_size_px, 2.0)), cx))
                            .child(self.stepper("Kontur kalınlığı", outline_val, ("outline_width", dec(style.outline_width, -0.2)), ("outline_width", dec(style.outline_width, 0.2)), cx))
                            .child(self.stepper("Gölge", shadow_val, ("shadow_strength", dec(style.shadow_strength, -0.2)), ("shadow_strength", dec(style.shadow_strength, 0.2)), cx))
                            .child(self.stepper("Zemin saydamlığı", opacity_val, ("background_opacity", dec(style.background_opacity, -0.06)), ("background_opacity", dec(style.background_opacity, 0.06)), cx))
                            .child(self.stepper("Ekranın altından uzaklık", bottom_val, ("bottom_offset", dec(style.bottom_offset_px, -6.0)), ("bottom_offset", dec(style.bottom_offset_px, 6.0)), cx))
                            .child(self.stepper("Maksimum genişlik", width_val, ("max_width", dec(style.max_width_percent, -3.0)), ("max_width", dec(style.max_width_percent, 3.0)), cx)),
                    )
                    .child(
                        div()
                            .w(px(310.))
                            .flex()
                            .flex_col()
                            .gap(px(11.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(col(TEXT_MUTED))
                                    .child("Canlı önizleme"),
                            )
                            .child(
                                div()
                                    .relative()
                                    .h(px(174.))
                                    .w_full()
                                    .rounded(px(20.))
                                    .overflow_hidden()
                                    .border_1()
                                    .border_color(a(0xFFFFFF, 0.08))
                                    .bg(linear_gradient(140., gpui::linear_color_stop(col(0x0C3344), 0.), gpui::linear_color_stop(col(0x24143F), 1.)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .max_w(px(270.))
                                            .text_center()
                                            .text_size(px(style.font_size_px * 0.62))
                                            .line_height(px(style.font_size_px * 0.62 * 1.35))
                                            .font_family(font_family_css(&style.font_family))
                                            .font_weight(match style.font_weight { w if w >= 700 => FontWeight::BOLD, w if w >= 600 => FontWeight::SEMIBOLD, w if w >= 500 => FontWeight::MEDIUM, _ => FontWeight::NORMAL })
                                            .text_color(col(parse_hex(&style.color)))
                                            .px(px(12.))
                                            .py(px(5.))
                                            .rounded(px(style.background_radius_px.min(18.0)))
                                            .bg(if style.background_style == "none" { a(0x000000, 0.0) } else { a(0x000000, style.background_opacity) })
                                            .child("Gökyüzü bu gece\nbizim için parlıyor."),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .flex_wrap()
                                    .child(div().text_size(px(12.)).text_color(col(TEXT_MUTED)).child("Zemin:"))
                                    .children([("none", "Yok"), ("soft", "Yumuşak"), ("box", "Kapsül")].into_iter().map(|(value, label)| {
                                        chip(style.background_style == value)
                                            .px(px(11.))
                                            .py(px(4.))
                                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.change_subtitle_style(cx, None, Some(("background_style", value)))))
                                            .child(label)
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().text_size(px(12.)).text_color(col(TEXT_MUTED)).child("Renk:"))
                                    .children([("#FFFFFF", "Beyaz"), ("#FFE45E", "Sarı"), ("#FFF2D6", "Sıcak"), ("#B8FF5A", "Lime"), ("#8FD3FF", "Buz")].into_iter().map(|(hex, _label)| {
                                        let selected = style.color.eq_ignore_ascii_case(hex);
                                        div()
                                            .id(SharedString::from(format!("color-{hex}")))
                                            .size(px(22.))
                                            .rounded_full()
                                            .bg(col(parse_hex(hex)))
                                            .border_2()
                                            .border_color(if selected { col(ACCENT) } else { a(0xFFFFFF, 0.18) })
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.change_subtitle_style(cx, None, Some(("color", hex)))))
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(chip(style.uppercase).px(px(11.)).py(px(4.)).on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.change_subtitle_style(cx, None, Some(("uppercase", if style.uppercase { "false" } else { "true" }))))).child("BÜYÜK HARF"))
                                    .child(chip(style.preset_id != "netflix").px(px(11.)).py(px(4.)).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.change_subtitle_style(cx, Some("netflix"), None))).child("Netflix'e sıfırla")),
                            ),
                    ),
            );

        // --- Oynatma kartı
        let toggle_row = |label: &'static str, description: &'static str, active: bool, action: ToggleAction, cx: &mut Context<Self>| {
            let pill = div()
                .id(SharedString::from(format!("toggle-{label}")))
                .w(px(46.))
                .h(px(26.))
                .rounded_full()
                .bg(if active { col(ACCENT) } else { a(0xFFFFFF, 0.14) })
                .cursor_pointer()
                .flex()
                .items_center()
                .px(px(3.))
                .when(active, |p| p.justify_end())
                .when(!active, |p| p.justify_start())
                .child(div().size(px(20.)).rounded_full().bg(if active { col(0x0B1606) } else { col(0xD9E2EC) }));
            let pill = match action {
                ToggleAction::AutoSkip => pill.on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| {
                    this.store.data.settings.auto_skip_intro = !this.store.data.settings.auto_skip_intro;
                    this.store.save();
                    this.reload();
                    cx.notify();
                })),
                ToggleAction::AutoNext => pill.on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| {
                    this.store.data.settings.auto_next_episode = !this.store.data.settings.auto_next_episode;
                    this.store.save();
                    this.reload();
                    cx.notify();
                })),
            };
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(16.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).text_color(col(TEXT)).child(label))
                        .child(div().text_size(px(11.5)).text_color(col(TEXT_MUTED)).child(description)),
                )
                .child(pill)
        };

        let playback_card = glass(26.)
            .w(px(374.))
            .p(px(22.))
            .flex()
            .flex_col()
            .gap(px(15.))
            .child(div().text_size(px(16.5)).font_weight(FontWeight::BOLD).child("Oynatma"))
            .child(toggle_row("İntroyu otomatik atla", "Intro algılandığında kendiliğinden atlanır.", settings.auto_skip_intro, ToggleAction::AutoSkip, cx))
            .child(toggle_row("Sonraki bölüme geç", "Bölüm bitince sıradaki bölüm hemen açılır.", settings.auto_next_episode, ToggleAction::AutoNext, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .child(div().text_size(px(13.)).text_color(col(TEXT_SOFT)).child("Tercih edilen diller"))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(6.))
                            .flex_wrap()
                            .children(COMMON_LANGUAGES.iter().take(7).map(|(code, label)| {
                                let selected = settings.preferred_subtitle_languages.contains(&code.to_string());
                                let code_owned = code.to_string();
                                chip(selected)
                                    .id(SharedString::from(format!("lang-{code}")))
                                    .px(px(10.))
                                    .py(px(4.))
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.toggle_preferred_language(&code_owned, cx)))
                                    .child(*label)
                            })),
                    )
                    .child(div().text_size(px(11.)).line_height(px(16.)).text_color(col(TEXT_MUTED)).child("Seçtiğin diller hem altyazı hem ses parçası seçiminde öncelik kazanır. Gömülü altyazılar, dış dosyalar ve indirilenler tek listede toplanır.")),
            );

        // --- Altyazı kaynağı kartı
        let key_status = if settings.api_configured() {
            format!("OpenSubtitles API anahtarı tanımlı (…{})", if settings.open_subtitles_api_key.chars().count() >= 4 { settings.open_subtitles_api_key.chars().rev().take(4).collect::<String>().chars().rev().collect::<String>() } else { "env".into() })
        } else {
            "OpenSubtitles API anahtarı tanımlı değil — Stremio aynası anahtarsız çalışır.".into()
        };
        let source_card = glass(26.)
            .w(px(374.))
            .p(px(22.))
            .flex()
            .flex_col()
            .gap(px(11.))
            .child(div().text_size(px(16.5)).font_weight(FontWeight::BOLD).child("Altyazı kaynağı"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(div().size(px(8.)).rounded_full().bg(col(if settings.api_configured() { ACCENT } else { WARM })))
                    .child(div().flex_1().text_size(px(12.)).line_height(px(17.)).text_color(col(TEXT_SOFT)).child(key_status)),
            )
            .child(div().text_size(px(11.5)).line_height(px(17.)).text_color(col(TEXT_MUTED)).child("Varsayılan olarak OpenSubtitles'ın Stremio aynası kullanılır: eşleştirilmiş her dizi/film için tek tıkla Türkçe ve İngilizce altyazı bulur. Kendi OpenSubtitles API anahtarınızı OPENSUBTITLES_API_KEY ortam değişkeniyle ya da kayıt dosyasındaki open_subtitles_api_key alanıyla ekleyebilirsiniz."))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        glass_pill()
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.test_osd(cx)))
                            .child(icon(if self.osd_testing { "loader" } else { "link" }, 15., 0xE5EDF5))
                            .child(if self.osd_testing { "Sınanıyor…" } else { "Bağlantıyı sına" }),
                    )
                    .when_some(self.osd_message.clone(), |row, (ok, message)| {
                        row.child(div().flex_1().text_size(px(11.5)).text_color(col(if ok { ACCENT } else { DANGER })).child(message))
                    }),
            );

        // --- Kütüphane kartı
        let library_card = glass(26.)
            .w(px(374.))
            .p(px(22.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().text_size(px(16.5)).font_weight(FontWeight::BOLD).child("Kütüphane"))
            .child(div().text_size(px(11.5)).line_height(px(17.)).text_color(col(TEXT_MUTED)).child(format!("{} dosya · {} klasör · Kayıt: {}", self.store.data.files.len(), self.store.data.folders.len(), self.data_dir.display())))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .flex_wrap()
                    .child(glass_pill().on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.rescan(cx))).child(icon("refresh", 15., 0xE5EDF5)).child("Yeniden tara"))
                    .child(glass_pill().on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| this.restore_demo(cx))).child(icon("sparkle", 15., 0xE5EDF5)).child("Örnekleri geri yükle")),
            )
            .child(div().text_size(px(11.5)).line_height(px(17.)).text_color(col(TEXT_MUTED)).child("Kütüphaneden kaldırmak diskteki videolarınızı silmez. 70 GB'lık MKV dosyaları dahil tüm videolar doğrudan yerinden, dönüştürme yapmadan mpv motoruyla oynatılır."));

        let shortcuts: Vec<(&str, &str)> = vec![
            ("Boşluk / K", "Oynat · duraklat"),
            ("← / →", "5 saniye geri / ileri"),
            ("J / L", "10 saniye geri / ileri"),
            ("↑ / ↓", "Ses aç / kıs"),
            ("M", "Sesi kapat / aç"),
            ("F", "Tam ekran"),
            ("C / V", "Altyazıyı kapat-aç / sıradaki altyazı"),
            ("A", "Sonraki ses parçası"),
            ("[ / ]", "Altyazıyı 0,25 sn erken / geç göster"),
            ("I", "İntroyu atla"),
            ("N / P", "Sonraki / önceki bölüm"),
            ("0 – 9", "Videonun %0 – %90'ına atla"),
            ("? / Esc", "Kısayollar / panelleri kapat"),
        ];
        let shortcut_card = glass(26.)
            .flex_1()
            .p(px(22.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().text_size(px(16.5)).font_weight(FontWeight::BOLD).child("Klavye kısayolları"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(8.))
                    .children(shortcuts.into_iter().map(|(key, desc)| {
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .w(px(216.))
                            .child(
                                div()
                                    .px(px(8.))
                                    .py(px(4.))
                                    .rounded(px(8.))
                                    .bg(a(0xFFFFFF, 0.08))
                                    .border_1()
                                    .border_color(a(0xFFFFFF, 0.1))
                                    .text_size(px(11.))
                                    .font_family("Consolas")
                                    .text_color(col(0xE7EEF6))
                                    .child(key),
                            )
                            .child(div().text_size(px(11.5)).text_color(col(TEXT_SOFT)).child(desc))
                    })),
            );

        div()
            .id("settings-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .scrollbar_width(px(6.))
            .pr(px(4.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(subtitle_card)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(16.))
                    .child(playback_card)
                    .child(source_card)
                    .child(library_card),
            )
            .child(shortcut_card)
            .into_any_element()
    }

    // ---------- Modallar ----------

    fn render_details_modal(&self, collection_id: &str, confirm_remove: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let collection = self.collection(collection_id)?.clone();
        let close_backdrop = cx.listener(|this, _: &MouseDownEvent, _w, cx| { this.modal = Modal::None; cx.notify(); });
        let cid_play = collection.id.clone();
        let cid_restart = collection.id.clone();
        let cid_match = collection.id.clone();
        let cid_unmatch = collection.id.clone();
        let cid_remove = collection.id.clone();
        let cid_remove2 = collection.id.clone();
        let cid_close = collection.id.clone();
        let title = collection.title.clone();
        let bg = collection.background.as_deref().map(art_key_for);
        let backdrop = match bg {
            Some(src) => div().absolute().top(px(0.)).left(px(0.)).size_full().child(img(SharedString::from(src)).size_full().object_fit(ObjectFit::Cover)),
            None => div(),
        };
        let accent = collection.accent;
        let year = collection.year.clone().unwrap_or_default();
        let kind = if collection.kind == MediaKind::Episode { "Dizi" } else { "Film" };
        let meta_line = {
            let mut parts = vec![kind.to_string()];
            if !year.is_empty() { parts.push(year); }
            if !collection.genres.is_empty() { parts.push(collection.genres.join(" · ")); }
            let dur = collection.total_duration_ms();
            if collection.kind == MediaKind::Movie && dur > 0 { parts.push(format_clock(dur, false)); }
            parts.join("  ·  ")
        };
        let desc = collection.description.clone().unwrap_or_else(|| "Bu yapım henüz bir katalogla eşleştirilmedi. Özet, afiş, bölüm adları, intro verisi ve çevrim içi altyazı araması için Cinemeta ile eşleştirebilirsin.".into());
        let first_probe = collection.files.first().and_then(|f| f.probe.clone());

        let match_buttons = if collection.matched {
            div()
                .flex()
                .flex_row()
                .gap(px(8.))
                .child(glass_pill().on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.unmatch(&cid_unmatch, cx))).child(icon("link", 15., 0xE5EDF5)).child("Eşleştirmeyi kaldır"))
                .child(glass_pill().on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.open_match(&cid_match, if collection.kind == MediaKind::Episode { "series" } else { "movie" }, cx))).child(icon("refresh", 15., 0xE5EDF5)).child("Değiştir"))
        } else {
            div()
                .flex()
                .flex_row()
                .gap(px(8.))
                .child(glass_pill().bg(a(ACCENT, 0.15)).border_color(a(ACCENT, 0.35)).on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.open_match(&cid_match, if collection.kind == MediaKind::Episode { "series" } else { "movie" }, cx))).child(icon("link", 15., ACCENT)).child("Cinemeta ile eşleştir"))
        };

        // Bölüm listesi
        let mut episodes_block = div().flex().flex_col().gap(px(8.));
        for ep in &collection.episodes {
            let file_id = ep.file.id.clone();
            let ep_title = ep.title.clone();
            let ep_code = ep.code.clone();
            let ep_overview = ep.overview.clone().unwrap_or_else(|| ep.file.file_name.clone());
            let is_current = collection.kind == MediaKind::Movie;
            let ep_thumb = ep.thumbnail.as_deref().or(ep.file.probe.as_ref().map(|_| "")).map(|s| if s.is_empty() { String::new() } else { art_key_for(s) }).filter(|s| !s.is_empty());
            let progress = self.store.data.progress.get(&ep.file.id);
            let pct = progress_percent(progress, ep.file.probe.as_ref().map(|p| p.duration_ms).unwrap_or(0));
            let mut row = glass_soft(18.)
                .w_full()
                .p(px(10.))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(13.))
                .cursor_pointer()
                .hover(|s| s.bg(a(0xFFFFFF, 0.08)))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.modal = Modal::None;
                    this.start_file(&file_id, window, cx, false);
                }));
            let mut thumb = div()
                .relative()
                .w(px(112.))
                .h(px(66.))
                .flex_none()
                .rounded(px(12.))
                .overflow_hidden()
                .bg(linear_gradient(140., gpui::linear_color_stop(col(accent.0), 0.), gpui::linear_color_stop(col(0x0D121B), 1.)));
            if let Some(src) = ep_thumb {
                thumb = thumb.child(div().absolute().top(px(0.)).left(px(0.)).size_full().child(img(SharedString::from(src)).size_full().object_fit(ObjectFit::Cover)));
            }
            thumb = thumb.child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(30.)).rounded_full().bg(a(0x05080D, 0.6)).flex().items_center().justify_center().child(icon("play", 13., 0xFFFFFF))),
            );
            if pct > 0.0 {
                thumb = thumb.child(div().absolute().bottom(px(0.)).left(px(0.)).h(px(3.)).w(px(112.0 * pct / 100.0)).bg(col(ACCENT)));
            }
            row = row
                .child(thumb)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().flex().flex_row().items_center().gap(px(8.)).child(div().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(col(ACCENT)).child(ep_code)).when(pct > 0.0, |r| r.child(div().text_size(px(10.5)).text_color(col(TEXT_MUTED)).child(format!("%{} izlendi", pct.round() as i32)))))
                        .child(div().text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD).text_color(col(TEXT)).truncate().child(ep_title))
                        .child(div().text_size(px(11.5)).text_color(col(TEXT_MUTED)).line_clamp(1).child(ep_overview)),
                )
                .child(icon("play", 15., 0xD9E2EC));
            let _ = is_current;
            episodes_block = episodes_block.child(row);
        }
        if collection.kind == MediaKind::Movie {
            // Filmlerde tek "bölüm" satırı yerine dosya bilgisi göster.
            episodes_block = div();
        }

        let modal = div()
            .id("details-backdrop")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .bg(a(0x020408, 0.72))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, close_backdrop)
            .child(
                glass(30.)
                    .id("details-panel")
                    .w(px(1010.))
                    .max_h(px(850.))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .relative()
                            .h(px(240.))
                            .w_full()
                            .flex_none()
                            .overflow_hidden()
                            .bg(linear_gradient(125., gpui::linear_color_stop(col(accent.1), 0.), gpui::linear_color_stop(col(0x080C13), 1.)))
                            .child(backdrop)
                            .child(div().absolute().top(px(0.)).left(px(0.)).size_full().bg(linear_gradient(90., gpui::linear_color_stop(a(0x030509, 0.55), 0.), gpui::linear_color_stop(a(0x030509, 0.9), 1.))))
                            .child(div().absolute().top(px(0.)).left(px(0.)).size_full().bg(linear_gradient(180., gpui::linear_color_stop(a(0x030509, 0.0), 0.3), gpui::linear_color_stop(a(0x080C13, 0.98), 1.))))
                            .child(
                                div()
                                    .absolute()
                                    .right(px(18.))
                                    .top(px(18.))
                                    .size(px(38.))
                                    .rounded_full()
                                    .bg(a(0x070B12, 0.62))
                                    .border_1()
                                    .border_color(a(0xFFFFFF, 0.14))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(a(0xFFFFFF, 0.16)))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| { this.modal = Modal::None; cx.notify(); }))
                                    .child(icon("close", 18., 0xFFFFFF)),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .left(px(30.))
                                    .right(px(30.))
                                    .bottom(px(22.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(div().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(col(ACCENT)).child("VELA KÜTÜPHANESİ"))
                                            .child(div().text_size(px(11.5)).text_color(a(0xFFFFFF, 0.65)).child(meta_line.clone())),
                                    )
                                    .child(div().text_size(px(38.)).font_weight(FontWeight::BOLD).font_family("Segoe UI Variable Display").text_color(col(0xFFFFFF)).child(title.clone())),
                            ),
                    )
                    .child(
                        div()
                            .id("details-scroll")
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .scrollbar_width(px(6.))
                            .p(px(26.))
                            .flex()
                            .flex_col()
                            .gap(px(16.))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(16.))
                                    .items_start()
                                    .child({
                                        let mut mini = div()
                                            .w(px(160.))
                                            .h(px(232.))
                                            .flex_none()
                                            .rounded(px(20.))
                                            .overflow_hidden()
                                            .bg(linear_gradient(150., gpui::linear_color_stop(col(accent.0), 0.), gpui::linear_color_stop(col(0x0A0F18), 1.)))
                                            .border_1()
                                            .border_color(a(0xFFFFFF, 0.09));
                                        if let Some(poster) = collection.poster.as_deref().map(art_key_for) {
                                            mini = mini.child(div().absolute().top(px(0.)).left(px(0.)).size_full().child(img(SharedString::from(poster)).size_full().object_fit(ObjectFit::Cover)));
                                        }
                                        mini
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .flex()
                                            .flex_col()
                                            .gap(px(12.))
                                            .child(div().text_size(px(13.5)).line_height(px(21.)).text_color(col(TEXT_SOFT)).child(desc))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(10.))
                                                    .flex_wrap()
                                                    .child(
                                                        primary_button()
                                                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, window, cx| { this.modal = Modal::None; this.start_collection(&cid_play, window, cx, false); }))
                                                            .child(icon("play", 16., ACCENT_DARK))
                                                            .child(if collection.kind == MediaKind::Episode { "Kaldığın yerden oynat" } else { "Oynat" }),
                                                    )
                                                    .child(
                                                        glass_pill()
                                                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, window, cx| { this.modal = Modal::None; this.start_collection(&cid_restart, window, cx, true); }))
                                                            .child(icon("refresh", 15., 0xE5EDF5))
                                                            .child("Baştan başlat"),
                                                    )
                                                    .child(match_buttons),
                                            )
                                            .child({
                                                let mut chips = div().flex().flex_row().flex_wrap().gap(px(7.));
                                                let mut meta = Vec::new();
                                                if !collection.cast.is_empty() { meta.push(("Oyuncular", collection.cast.join(", "))); }
                                                if let Some(p) = &first_probe {
                                                    meta.push(("Kap", format!("{} · {} · {}", format_resolution(p.width, p.height), codec_label(p.video_codec.as_deref().unwrap_or("")), format_bytes(p.size_bytes))));
                                                    meta.push(("Ses", if p.audio.is_empty() { "—".into() } else { p.audio.iter().map(|t| format!("{} ({})", language_label(&t.language), channel_label(t.channels, t.channel_layout.as_deref()))).collect::<Vec<_>>().join(" · ") }));
                                                    meta.push(("Altyazı", format!("{} gömülü iz", p.subtitles.len())));
                                                    for ch in p.chapters.iter().filter(|c| c.kind != "chapter") {
                                                        meta.push(("İşaret", format!("{}: {} – {}", ch.title, format_clock(ch.start_ms, false), format_clock(ch.end_ms, false))));
                                                    }
                                                }
                                                for (label, value) in meta {
                                                    chips = chips.child(
                                                        div()
                                                            .rounded(px(12.))
                                                            .bg(a(0xFFFFFF, 0.045))
                                                            .border_1()
                                                            .border_color(a(0xFFFFFF, 0.06))
                                                            .px(px(11.))
                                                            .py(px(7.))
                                                            .flex()
                                                            .flex_col()
                                                            .gap(px(1.))
                                                            .max_w(px(420.))
                                                            .child(div().text_size(px(9.5)).font_weight(FontWeight::BOLD).text_color(col(TEXT_MUTED)).child(label.to_uppercase()))
                                                            .child(div().text_size(px(11.5)).text_color(col(TEXT_SOFT)).child(value)),
                                                    );
                                                }
                                                chips
                                            }),
                                    ),
                            )
                            .when(collection.kind == MediaKind::Episode, |body| {
                                body.child(div().h(px(1.)).w_full().bg(a(0xFFFFFF, 0.07))).child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(9.))
                                        .child(div().flex().flex_row().items_center().justify_between().child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child("Bölümler")).child(div().text_size(px(11.5)).text_color(col(TEXT_MUTED)).child(format!("{} bölüm", collection.episodes.len()))))
                                        .child(episodes_block),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.))
                                    .pt(px(6.))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.))
                                            .child(div().text_size(px(11.5)).text_color(col(TEXT_MUTED)).child("Dosya konumu"))
                                            .child(div().text_size(px(11.5)).text_color(col(TEXT_SOFT)).child(collection.files.first().map(|f| f.folder_path.clone()).unwrap_or_default())),
                                    )
                                    .child(if confirm_remove {
                                        div()
                                            .flex()
                                            .flex_row()
                                            .gap(px(8.))
                                            .child(glass_pill().on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| { if let Modal::Details { collection_id, .. } = this.modal.clone() { this.modal = Modal::Details { collection_id, confirm_remove: false }; cx.notify(); } })).child("Vazgeç"))
                                            .child(glass_pill().bg(a(DANGER, 0.22)).border_color(a(DANGER, 0.5)).text_color(col(0xFFD5D5)).on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.remove_collection(&cid_remove2, cx))).child(icon("trash", 15., DANGER)).child("Evet, kaldır"))
                                    } else {
                                        glass_pill().on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| { if let Modal::Details { collection_id, .. } = this.modal.clone() { this.modal = Modal::Details { collection_id, confirm_remove: true }; cx.notify(); } let _ = &cid_remove; })).child(icon("trash", 15., 0xE5B5B5)).child("Kütüphaneden kaldır")
                                    }),
                            ),
                    ),
            );
        let _ = cid_close;
        Some(modal.into_any_element())
    }

    fn render_match_modal(&self, collection_id: &str, media_type: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let collection = self.collection(collection_id)?.clone();
        let other_type = if media_type == "series" { "movie" } else { "series" };
        let other_label = if other_type == "movie" { "Film olarak ara" } else { "Dizi olarak ara" };
        let cid_other = collection_id.to_string();
        let cid_retry = collection_id.to_string();
        let query = collection.first_title();
        let query_other = query.clone();
        let match_type_owned = other_type.to_string();

        let mut list = div().flex().flex_col().gap(px(7.));
        if self.match_loading {
            list = list.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .p(px(22.))
                    .text_size(px(13.))
                    .text_color(col(TEXT_SOFT))
                    .child(icon("loader", 18., ACCENT))
                    .child("Cinemeta kataloğu taranıyor…"),
            );
        } else if let Some(error) = &self.match_error {
            list = list.child(div().p(px(18.)).text_size(px(13.)).line_height(px(19.)).text_color(col(WARM)).child(error.clone()));
        }
        for candidate in &self.match_results {
            let candidate_owned = candidate.clone();
            let cid_apply = collection_id.to_string();
            let applying = self.matching_candidate.as_deref() == Some(candidate.id.as_str());
            let poster = candidate.poster.as_deref().map(art_key_for);
            let mut thumb = div()
                .relative()
                .w(px(58.))
                .h(px(86.))
                .flex_none()
                .rounded(px(11.))
                .overflow_hidden()
                .bg(linear_gradient(150., gpui::linear_color_stop(col(0x263A55), 0.), gpui::linear_color_stop(col(0x0D121B), 1.)))
                .child(div().absolute().top(px(0.)).left(px(0.)).size_full().flex().items_center().justify_center().child(div().text_size(px(22.)).font_weight(FontWeight::BOLD).text_color(a(0xFFFFFF, 0.4)).child(title_initial(&candidate.name))));
            if let Some(src) = poster {
                thumb = thumb.child(div().absolute().top(px(0.)).left(px(0.)).size_full().child(img(SharedString::from(src)).size_full().object_fit(ObjectFit::Cover)));
            }
            list = list.child(
                div()
                    .id(SharedString::from(format!("match-{}", candidate.id)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(13.))
                    .p(px(10.))
                    .rounded(px(16.))
                    .bg(a(0xFFFFFF, 0.035))
                    .border_1()
                    .border_color(a(0xFFFFFF, 0.06))
                    .cursor_pointer()
                    .hover(|s| s.bg(a(0xFFFFFF, 0.08)).border_color(a(ACCENT, 0.35)))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| this.apply_match(&cid_apply, candidate_owned.clone(), cx)))
                    .child(thumb)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(div().flex().flex_row().items_center().gap(px(8.)).child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(col(TEXT)).child(candidate.name.clone())).child(div().text_size(px(11.5)).text_color(col(TEXT_MUTED)).child(candidate.release_info.clone().unwrap_or_default())))
                            .child(div().text_size(px(11.5)).text_color(col(TEXT_MUTED)).line_clamp(2).child(candidate.description.clone().unwrap_or_else(|| candidate.id.clone()))),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px(px(13.))
                            .py(px(7.))
                            .rounded_full()
                            .bg(if applying { a(0xFFFFFF, 0.12) } else { a(ACCENT, 0.95) })
                            .text_color(if applying { col(TEXT) } else { col(ACCENT_DARK) })
                            .text_size(px(12.))
                            .font_weight(FontWeight::BOLD)
                            .child(if applying { "Eşleştiriliyor…" } else { "Bu yapım" }),
                    ),
            );
        }

        let modal = div()
            .id("match-backdrop")
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full()
            .bg(a(0x020408, 0.74))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| { this.modal = Modal::None; cx.notify(); }))
            .child(
                glass(30.)
                    .id("match-panel")
                    .w(px(740.))
                    .max_h(px(780.))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .p(px(24.))
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .border_b_1()
                            .border_color(a(0xFFFFFF, 0.07))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(div().text_size(px(21.)).font_weight(FontWeight::BOLD).child(format!("Cinemeta ile eşleştir · {}", collection.title)))
                                    .child(div().size(px(34.)).rounded_full().bg(a(0xFFFFFF, 0.07)).cursor_pointer().flex().items_center().justify_center().hover(|s| s.bg(a(0xFFFFFF, 0.14))).on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _w, cx| { this.modal = Modal::None; cx.notify(); })).child(icon("close", 16., 0xFFFFFF))),
                            )
                            .child(div().text_size(px(12.5)).text_color(col(TEXT_MUTED)).child(format!("Aranan: “{query}” · {} · Stremio'nun açık kataloğundan afiş, özet, bölüm adları ve intro verisi gelir.", if media_type == "series" { "Dizi" } else { "Film" }))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .px(px(24.))
                            .py(px(14.))
                            .child(chip(media_type == "series").on_mouse_down(MouseButton::Left, cx.listener({ let q = query.clone(); move |this, _: &MouseDownEvent, _w, cx| { if let Modal::Match { collection_id, .. } = this.modal.clone() { this.modal = Modal::Match { collection_id: collection_id.clone(), media_type: "series".into() }; } this.run_match_search("", q.clone(), "series", cx); } })).child("Dizi"))
                            .child(chip(media_type == "movie").on_mouse_down(MouseButton::Left, cx.listener({ let q = query.clone(); move |this, _: &MouseDownEvent, _w, cx| { if let Modal::Match { collection_id, .. } = this.modal.clone() { this.modal = Modal::Match { collection_id: collection_id.clone(), media_type: "movie".into() }; } this.run_match_search("", q.clone(), "movie", cx); } })).child("Film"))
                            .child(div().flex_1())
                            .child(glass_pill().on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, _w, cx| { if let Modal::Match { collection_id, .. } = this.modal.clone() { this.run_match_search(&collection_id, query_other.clone(), &match_type_owned, cx); } })).child(icon("refresh", 14., 0xE5EDF5)).child(other_label)),
                    )
                    .child(
                        div()
                            .id("match-scroll")
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .scrollbar_width(px(6.))
                            .px(px(24.))
                            .pb(px(22.))
                            .child(list),
                    ),
            );
        let _ = (cid_other, cid_retry);
        Some(modal.into_any_element())
    }

    fn render_toast(&self) -> Option<AnyElement> {
        let toast = self.toast.as_ref()?;
        Some(
            div()
                .absolute()
                .top(px(18.))
                .left(px(0.))
                .right(px(0.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(9.))
                        .px(px(18.))
                        .py(px(11.))
                        .rounded_full()
                        .bg(a(0x0B1119, 0.94))
                        .border_1()
                        .border_color(a(ACCENT, 0.35))
                        .shadow(shadow_float())
                        .child(div().size(px(7.)).rounded_full().bg(col(ACCENT)))
                        .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(col(0xF2F7FC)).child(toast.message.clone())),
                )
                .into_any_element(),
        )
    }

    fn render_window_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let btn = |name: &'static str, hover_bg: u32, action: WindowAction, cx: &mut Context<Self>| {
            let id = SharedString::from(format!("win-{name}"));
            div()
                .id(id)
                .size(px(32.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(a(hover_bg, 0.95)))
                .on_mouse_down(MouseButton::Left, cx.listener(move |_this, _: &MouseDownEvent, window, cx| match action {
                    WindowAction::Minimize => window.minimize_window(),
                    WindowAction::Maximize => window.zoom_window(),
                    WindowAction::Close => {
                        cx.quit();
                    }
                }))
                .child(icon(name, 13., 0xDCE5EF))
        };
        div()
            .absolute()
            .top(px(12.))
            .right(px(14.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .child(btn("window-min", 0xFFFFFF, WindowAction::Minimize, cx))
            .child(btn("window-max", 0xFFFFFF, WindowAction::Maximize, cx))
            .child(btn("close", 0xE5484D, WindowAction::Close, cx))
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
enum WindowAction {
    Minimize,
    Maximize,
    Close,
}

#[derive(Clone, Copy)]
enum ToggleAction {
    AutoSkip,
    AutoNext,
}

impl CollectionView {
    pub fn first_title(&self) -> String {
        self.files.first().map(|f| f.parsed_title.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| self.title.clone())
    }
}

impl VelaApp {
    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let (title, subtitle): (&str, String) = match self.nav {
            Nav::Home => ("Akşam seansı", format!("{} yapım · {} izlemeye hazır", self.collections.len(), self.continue_watching.len())),
            Nav::Library => ("Kütüphane", format!("{} yapım · {} dosya · {} GB", self.collections.len(), self.store.data.files.len(), format!("{:.1}", self.store.data.files.iter().map(|f| f.size_bytes).sum::<u64>() as f64 / 1_073_741_824.0).replace('.', ","))),
            Nav::Settings => ("Ayarlar", "Altyazı görünümü, oynatma ve kaynaklar".into()),
        };
        let header = self.render_header(title, subtitle, cx);
        let body = match self.nav {
            Nav::Home => self.render_home(cx),
            Nav::Library => self.render_library(cx),
            Nav::Settings => self.render_settings(cx),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .gap(px(8.))
            .pt(px(8.))
            .child(header)
            .child(body)
            .into_any_element()
    }
}

impl Render for VelaApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar = self.render_sidebar(cx);
        let content = self.render_content(cx);
        let modal: Option<AnyElement> = match self.modal.clone() {
            Modal::None => None,
            Modal::Details { collection_id, confirm_remove } => self.render_details_modal(&collection_id, confirm_remove, cx),
            Modal::Match { collection_id, media_type } => self.render_match_modal(&collection_id, &media_type, cx),
        };
        let toast = self.render_toast();
        let controls = self.render_window_controls(cx);

        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(linear_gradient(160., gpui::linear_color_stop(col(0x06090F), 0.), gpui::linear_color_stop(col(0x070B12), 1.)))
            .font_family("Segoe UI Variable Text")
            .text_color(col(TEXT))
            .child(div().absolute().top(px(0.)).left(px(0.)).size_full().child(img("ui/app-bg.png").size_full().object_fit(ObjectFit::Cover)))
            // sürükleme alanı
            .child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .right(px(140.))
                    .h(px(34.))
                    .on_mouse_down(gpui::MouseButton::Left, |_, window, _| window.start_window_move()),
            )
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_row()
                    .gap(px(18.))
                    .p(px(16.))
                    .pt(px(42.))
                    .child(sidebar)
                    .child(div().flex().flex_col().flex_1().min_w(px(0.)).h_full().pr(px(12.)).child(content)),
            )
            .child(controls);

        if let Some(modal) = modal {
            root = root.child(modal);
        }
        if let Some(toast) = toast {
            root = root.child(toast);
        }
        root
    }
}

// test_open_subtitles_key'i metadata modülünden köprülemek yerine burada yeniden dışa aktar.
#[allow(dead_code)]
fn _keep_imports() {}
