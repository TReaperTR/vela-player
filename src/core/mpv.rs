//! mpv tabanlı oynatma motoru. Video, kendi oluşturduğumuz en üstte duran bir
//! Windows yüzeyine mpv tarafından çizilir; GPUI katmanı şeffaf bir pencereyle
//! üzerine kontrolleri, altyazıları ve cam panelleri çizer. Kontrol, adlandırılmış
//! boru (JSON IPC) üzerinden mpv'ye iletilir.

use crate::core::models::{AudioTrack, MediaFile};
use crate::core::win::{self, ScreenRect};
use serde_json::{json, Value};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[derive(Clone, Debug, Default)]
pub struct MpvStatus {
    pub time_pos: f64,
    pub duration: f64,
    pub paused: bool,
    pub eof: bool,
    pub buffering: bool,
    pub idle: bool,
    pub loaded: bool,
    pub error: Option<String>,
}

pub struct LaunchOptions {
    pub mpv_path: String,
    pub file: MediaFile,
    pub start_ms: i64,
    pub audio: Option<AudioTrack>,
    pub volume: f32,
    pub muted: bool,
    pub speed: f64,
    pub rect: ScreenRect,
}

pub struct MpvController {
    pub status: Arc<Mutex<MpvStatus>>,
    cmd_tx: mpsc::Sender<String>,
    child: Child,
    host_hwnd: isize,
    quit: Arc<AtomicBool>,
}

impl MpvController {
    pub fn launch(options: LaunchOptions) -> Result<Self, String> {
        if !Path::new(&options.mpv_path).exists() {
            return Err(format!(
                "Oynatma motoru bulunamadı: {}. resources/bin/mpv.exe dosyasının yerinde olduğundan emin olun.",
                options.mpv_path
            ));
        }
        let host_hwnd = win::create_video_host(options.rect)?;
        let pipe_name = format!(r"\\.\pipe\vela-mpv-{}", uuid::Uuid::new_v4().simple());
        let start_seconds = (options.start_ms.max(0) as f64) / 1000.0;
        let mut args: Vec<String> = vec![
            "--no-config".into(),
            "--osc=no".into(),
            "--osd-level=0".into(),
            "--force-window=yes".into(),
            "--keep-open=yes".into(),
            "--idle=no".into(),
            "--hwdec=auto-safe".into(),
            "--vo=gpu-next".into(),
            "--input-default-bindings=no".into(),
            "--input-vo-keyboard=no".into(),
            "--input-builtin-bindings=no".into(),
            "--no-input-terminal".into(),
            "--sid=no".into(),
            "--sub-auto=no".into(),
            "--cache=yes".into(),
            "--demuxer-max-bytes=512MiB".into(),
            "--demuxer-readahead-secs=30".into(),
            format!("--wid={host_hwnd}"),
            format!("--input-ipc-server={pipe_name}"),
            format!("--start={start_seconds:.3}"),
            format!("--volume={:.1}", (options.volume.clamp(0.0, 1.0) * 100.0)),
            format!("--mute={}", if options.muted { "yes" } else { "no" }),
            format!("--speed={:.2}", options.speed.clamp(0.25, 3.0)),
            "--pause=no".into(),
        ];
        if let Some(audio) = &options.audio {
            args.push(format!("--aid={}", audio.stream_index));
        }
        args.push("--".into());
        args.push(options.file.file_path.clone());

        let mut command = Command::new(&options.mpv_path);
        command.args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                win::destroy_video_host(host_hwnd);
                return Err(format!("mpv başlatılamadı: {error}"));
            }
        };

        let status = Arc::new(Mutex::new(MpvStatus { paused: false, loaded: true, ..Default::default() }));
        let (cmd_tx, cmd_rx) = mpsc::channel::<String>();
        let quit = Arc::new(AtomicBool::new(false));

        // Boru yazıcı + okuyucu
        {
            let pipe = pipe_name.clone();
            let quit_writer = quit.clone();
            let quit_reader = quit.clone();
            let status_reader = status.clone();
            let init_tx = cmd_tx.clone();
            thread::spawn(move || {
                let mut file = None;
                for _ in 0..80 {
                    if quit_writer.load(Ordering::Relaxed) {
                        return;
                    }
                    match OpenOptions::new().read(true).write(true).open(&pipe) {
                        Ok(opened) => {
                            file = Some(opened);
                            break;
                        }
                        Err(_) => thread::sleep(Duration::from_millis(100)),
                    }
                }
                let Some(file) = file else { return };
                let Ok(file_writer) = file.try_clone() else { return };
                let Ok(file_reader) = file.try_clone() else { return };
                let mut writer = file_writer;
                let mut reader = BufReader::new(file_reader);
                // Gözlemlenecek özellikler
                for (id, name) in [
                    (1, "time-pos"),
                    (2, "duration"),
                    (3, "pause"),
                    (4, "eof-reached"),
                    (5, "paused-for-cache"),
                    (6, "core-idle"),
                    (7, "idle-active"),
                    (8, "path"),
                ] {
                    let _ = init_tx.send(json!({"command": ["observe_property", id, name]}).to_string());
                }
                let _ = init_tx.send(json!({"command": ["set_property", "pause", false]}).to_string());

                // Okuyucu iş parçacığı
                thread::spawn(move || {
                    let mut line = String::new();
                    loop {
                        if quit_reader.load(Ordering::Relaxed) {
                            break;
                        }
                        line.clear();
                        match reader.read_line(&mut line) {
                            Ok(0) => break,
                            Ok(_) => {
                                if let Ok(value) = serde_json::from_str::<Value>(line.trim()) {
                                    handle_mpv_event(&value, &status_reader);
                                }
                            }
                            Err(_) => break,
                        }
                    }
                });

                while !quit_writer.load(Ordering::Relaxed) {
                    match cmd_rx.recv_timeout(Duration::from_millis(120)) {
                        Ok(line) => {
                            if writeln!(writer, "{line}").is_err() || writer.flush().is_err() {
                                break;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        }

        Ok(Self { status, cmd_tx, child, host_hwnd, quit })
    }

    fn send(&self, value: Value) {
        let _ = self.cmd_tx.send(value.to_string());
    }

    pub fn host_hwnd(&self) -> isize {
        self.host_hwnd
    }

    pub fn set_pause(&self, paused: bool) {
        if let Ok(mut status) = self.status.lock() {
            status.paused = paused;
        }
        self.send(json!({"command": ["set_property", "pause", paused]}));
    }

    pub fn seek(&self, position_ms: i64) {
        let target = (position_ms.max(0) as f64) / 1000.0;
        if let Ok(mut status) = self.status.lock() {
            status.time_pos = target;
            status.eof = false;
        }
        self.send(json!({"command": ["seek", target, "absolute+exact"]}));
    }

    pub fn set_audio(&self, stream_index: u32) {
        self.send(json!({"command": ["set_property", "aid", stream_index]}));
    }

    pub fn set_volume(&self, volume: f32) {
        self.send(json!({"command": ["set_property", "volume", (volume.clamp(0.0, 1.5) * 100.0)]}));
    }

    pub fn set_mute(&self, muted: bool) {
        self.send(json!({"command": ["set_property", "mute", muted]}));
    }

    pub fn set_speed(&self, speed: f64) {
        self.send(json!({"command": ["set_property", "speed", speed.clamp(0.25, 3.0)]}));
    }

    pub fn set_rect(&self, rect: ScreenRect) {
        win::move_host_window(self.host_hwnd, rect);
    }

    pub fn raise(&self) {
        win::make_topmost(self.host_hwnd);
    }

    pub fn stop(&mut self) {
        self.quit.store(true, Ordering::Relaxed);
        self.send(json!({"command": ["quit"]}));
        thread::sleep(Duration::from_millis(80));
        let _ = self.child.kill();
        let _ = self.child.wait();
        win::destroy_video_host(self.host_hwnd);
        self.host_hwnd = 0;
    }
}

impl Drop for MpvController {
    fn drop(&mut self) {
        if self.host_hwnd != 0 {
            self.stop();
        }
    }
}

fn handle_mpv_event(value: &Value, status: &Arc<Mutex<MpvStatus>>) {
    let event = value.get("event").and_then(|v| v.as_str()).unwrap_or("");
    match event {
        "property-change" => {
            let name = value.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let data = value.get("data");
            if let Ok(mut st) = status.lock() {
                match name {
                    "time-pos" => {
                        if let Some(t) = data.and_then(|d| d.as_f64()) {
                            st.time_pos = t.max(0.0);
                        }
                    }
                    "duration" => {
                        if let Some(d) = data.and_then(|d| d.as_f64()) {
                            st.duration = d.max(0.0);
                        }
                    }
                    "pause" => st.paused = data.and_then(|d| d.as_bool()).unwrap_or(false),
                    "eof-reached" => st.eof = data.and_then(|d| d.as_bool()).unwrap_or(false),
                    "paused-for-cache" => st.buffering = data.and_then(|d| d.as_bool()).unwrap_or(false),
                    "core-idle" | "idle-active" => {
                        if name == "idle-active" {
                            st.idle = data.and_then(|d| d.as_bool()).unwrap_or(false);
                        }
                    }
                    _ => {}
                }
            }
        }
        "start-file" => {
            if let Ok(mut st) = status.lock() {
                st.error = None;
                st.eof = false;
                st.loaded = true;
            }
        }
        "end-file" => {
            let reason = value.get("reason").and_then(|v| v.as_str()).unwrap_or("");
            if reason == "error" {
                let detail = value.get("file_error").and_then(|v| v.as_str()).unwrap_or("Bilinmeyen oynatma hatası");
                if let Ok(mut st) = status.lock() {
                    st.error = Some(format!("Video açılamadı: {detail}"));
                }
            }
        }
        "playback-restart" => {
            if let Ok(mut st) = status.lock() {
                st.loaded = true;
                st.buffering = false;
            }
        }
        _ => {}
    }
}
