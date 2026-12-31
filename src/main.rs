#![windows_subsystem = "windows"]
mod audio;
mod capture;
mod chat;
mod destinations;
mod diagnostics;
mod effects;
mod hotkeys;
mod layers;
mod mixer;
mod obs;
mod performance;
mod placement;
mod preview;
mod recording;
mod relay;
mod scenes;
mod source;
mod workspace;
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Record,
    Rehearse,
    Live,
}
use eframe::egui::{self, Color32, RichText, Vec2};
use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

const SERVICES: [&str; 4] = ["YouTube", "Twitch", "TikTok", "Kick"];
const SERVERS: [&str; 4] = [
    "rtmps://a.rtmps.youtube.com/live2",
    "rtmps://live.twitch.tv/app",
    "",
    "",
];
const GREEN: Color32 = Color32::from_rgb(83, 229, 181);
fn ff() -> Command {
    let mut c = Command::new(if cfg!(test) {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/release/ffmpeg.exe")
    } else {
        std::env::current_exe()
            .unwrap()
            .with_file_name("ffmpeg.exe")
    });
    c.creation_flags(0x08000000)
        .arg("-hide_banner")
        .env_remove("FFREPORT");
    c
}
fn devices(kind: &str) -> Vec<String> {
    let mut a = vec![if kind == "video" {
        "Sin cámara".into()
    } else {
        "Sin micrófono".into()
    }];
    if kind == "video" {
        a.push("Cámara de prueba · patrón de color".into());
    }
    if let Ok(o) = ff()
        .args(["-list_devices", "true", "-f", "dshow", "-i", "dummy"])
        .output()
    {
        for l in String::from_utf8_lossy(&o.stderr)
            .lines()
            .filter(|l| l.ends_with(&format!("({kind})")))
        {
            if let Some(name) = l.split('"').nth(1) {
                a.push(name.into())
            }
        }
    }
    a
}
fn endpoint(server: &str, key: &str) -> Option<String> {
    let s = server.trim();
    let host = s
        .strip_prefix("rtmps://")
        .or_else(|| s.strip_prefix("rtmp://"))?
        .split('/')
        .next()?;
    if host.is_empty()
        || key.trim().is_empty()
        || s.contains(char::is_whitespace)
        || key.trim().contains(char::is_whitespace)
    {
        return None;
    }
    Some(format!(
        "{}/{}",
        s.trim_end_matches('/'),
        key.trim().trim_start_matches('/')
    ))
}
struct Session {
    relay: Option<relay::Relay>,
    live: bool,
    recording_bytes: u64,
    checked_file: Option<Instant>,
    highlight: Option<chat::Highlight>,
    mixer: Option<mixer::Mixer>,
    _capture: Option<capture::Capture>,
    _camera: Option<capture::Capture>,
    dual: bool,
    rehearsal: bool,
    image: preview::Picture,
    child: Child,
    audio: Option<audio::AudioHandle>,
    level: Arc<AtomicU64>,
    frames: Arc<AtomicU64>,
    actual_fps: Arc<AtomicU64>,
    dropped: Arc<AtomicU64>,
    failed: Arc<AtomicU64>,
    stop: Option<Instant>,
    file: Option<String>,
}
impl Session {
    fn finish(&mut self) {
        if self.stop.is_none() {
            self.stop = Some(Instant::now());
            self.audio.take();
            if let Some(mut input) = self.child.stdin.take() {
                let _ = input.write_all(b"q\n");
            }
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.finish();
        for _ in 0..30 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(100))
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
#[derive(Default)]
struct Studio {
    log: diagnostics::Log,
    watch: diagnostics::Watch,
    show_log: bool,
    hotkeys: hotkeys::Hotkeys,
    confirm_stop: Option<bool>,
    exit_after_stop: bool,
    apps: [Option<source::Source>; 3],
    performance: performance::Performance,
    fixed_rate: bool,
    selected_layer: usize,
    mix: Arc<audio::Mix>,
    space: recording::Space,
    record_live: bool,
    record_portrait: bool,
    hide_preview: bool,
    import: Option<obs::Import>,
    deck: scenes::Deck,
    tab: usize,
    review: bool,
    dark_since: Option<Instant>,
    meter: u64,
    meter_time: Option<Instant>,
    editing: bool,
    placement: placement::Placement,
    portrait_placement: placement::Placement,
    fps_index: usize,
    monitor: Option<preview::Monitor>,
    texture: Option<egui::TextureHandle>,
    want_preview: bool,
    settings: (bool, bool, bool, usize, usize, isize, usize),
    preview_width: usize,
    full_preview: bool,
    source: source::Source,
    legacy: bool,
    preview_error: String,
    repaint: Option<egui::Context>,
    cameras: Vec<String>,
    camera: usize,
    routes: destinations::Destinations,
    chat: chat::Chat,
    vertical: bool,
    hd: bool,
    desktop: bool,
    nvenc: bool,
    crop: bool,
    mics: Vec<String>,
    mic: usize,
    session: Option<Session>,
    message: String,
}
impl Studio {
    fn fps(&self) -> u64 {
        [30, 15, 24, 25, 48, 50, 60][self.fps_index]
    }
    fn bitrate(&self) -> u32 {
        match (self.hd, self.fps() > 30) {
            (true, true) => 6000,
            (true, false) => 5500,
            (false, true) => 4500,
            _ => 3000,
        }
    }
    fn filter(&self, vertical: bool) -> String {
        let (mut w, mut h) = if self.hd { (1920, 1080) } else { (1280, 720) };
        if vertical {
            std::mem::swap(&mut w, &mut h)
        }
        if self.deck.current().card {
            return self.deck.current().card_filter(w, h);
        }
        if vertical && self.crop {
            format!("crop=w='min(iw,ih*9/16)':h='min(ih,iw*16/9)',scale={w}:{h}:flags=lanczos,setsar=1,format=yuv420p")
        } else {
            format!("scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=lanczos,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,format=yuv420p")
        }
    }
    fn channels(&self) -> [bool; 6] {
        [
            self.desktop,
            self.mic != 0,
            self.deck.list.iter().any(|s| s.audio_video().is_some()),
            self.apps[0].is_some(),
            self.apps[1].is_some(),
            self.apps[2].is_some(),
        ]
    }
    fn mixed_audio(&self) -> bool {
        self.channels().into_iter().any(|v| v)
    }
    fn scene_silent(&self) -> bool {
        let mut channels = self.channels();
        channels[2] = self.deck.current().audio_video().is_some();
        self.mix.silent(channels)
    }
    fn start(&self, mode: Mode) -> Result<Session, &'static str> {
        self.deck.current().validate_layers()?;
        let local = mode == Mode::Record;
        let rehearsal = mode == Mode::Rehearse;
        let dual = self.routes.dual && !local;
        let backup = mode == Mode::Live && self.record_live;
        let file = (local || backup).then(|| recording::name(backup));
        let mut relay = if mode == Mode::Live {
            Some(relay::Relay::new(self, file.as_deref())?)
        } else {
            None
        };
        let dest = match mode {
            Mode::Record => recording::path(file.as_deref().unwrap())?
                .to_string_lossy()
                .into_owned(),
            Mode::Rehearse => "NUL".to_string(),
            Mode::Live => relay.as_ref().unwrap().output.clone(),
        };
        let mut c = ff();
        c.args([
            if local { "-n" } else { "-y" },
            "-loglevel",
            "error",
            "-progress",
            "pipe:2",
            "-nostats",
            "-filter_threads",
            "2",
            "-threads",
            "1",
            "-thread_queue_size",
            "2",
        ]);
        let mixer = if mode == Mode::Live
            || self.deck.list.len() > 1
            || (self.camera > 1 && self.cameras.get(self.camera).is_some())
            || self.source.hwnd != 0
        {
            Some(mixer::Mixer::start(self, &mut c, dual)?)
        } else {
            None
        };
        let capture = if mixer.is_some() {
            None
        } else if cfg!(test) && local && !self.deck.current().card {
            c.args([
                "-re",
                "-f",
                "lavfi",
                "-i",
                if self.hd {
                    "testsrc2=size=1920x1080:rate=30"
                } else {
                    "testsrc2=size=1280x720:rate=30"
                },
            ]);
            None
        } else {
            self.capture_input(&mut c)?
        };
        let inputs = if self.mixed_audio() {
            let d = audio::Inputs::open(self)?;
            c.args([
                "-nostdin",
                "-probesize",
                "32",
                "-analyzeduration",
                "1",
                "-f",
                "f32le",
                "-ar",
                "48000",
                "-ac",
                "2",
                "-i",
                "pipe:0",
            ]);
            Some(d)
        } else {
            None
        };
        if inputs.is_none() {
            c.args(["-re", "-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"]);
        }
        let rate = format!("{}k", self.bitrate());
        let highlight = chat::Highlight::open(&mut c).ok();
        let camera = if mixer.is_some() {
            self.program(&mut c, dual);
            None
        } else {
            self.video(&mut c, false, dual, false)?
        };
        if inputs.is_some() {
            c.arg("-shortest");
        }
        c.args(["-map", "[main]"]);
        if dual {
            c.args(["-map", "[portrait]"]);
        }
        let meter = r"astats=metadata=1:reset=1:measure_perchannel=none:measure_overall=Peak_level,ametadata=print:key=lavfi.astats.Overall.Peak_level:file='pipe\:2':direct=1";
        c.args(["-map", "1:a", "-af", meter]);
        c.args(["-fps_mode", "cfr"]);
        if self.nvenc {
            c.args([
                "-c:v",
                "h264_nvenc",
                "-preset",
                if local { "p5" } else { "p3" },
                "-tune",
                "ll",
                "-zerolatency",
                "1",
                "-delay",
                "0",
                "-rc",
                if local { "constqp" } else { "cbr" },
                "-bf",
                "0",
            ]);
        } else {
            c.args([
                "-c:v",
                "libx264",
                "-threads",
                if !local && self.fps() >= 48 { "5" } else { "3" },
                "-preset",
                if !local && self.fps() >= 48 {
                    "superfast"
                } else {
                    "veryfast"
                },
                "-tune",
                "zerolatency",
            ]);
        }
        let multi = mode == Mode::Live;
        if multi || dual && rehearsal {
            c.args(["-flags:v", "+global_header", "-flags:a", "+global_header"]);
        }
        if local {
            c.args(["-movflags", recording::FLAGS, "-flush_packets", "1"]);
            if self.nvenc {
                c.args(["-qp", "18"]);
            } else {
                c.args(["-crf", "18"]);
            }
        } else {
            c.args(["-b:v", &rate, "-maxrate", &rate, "-bufsize", &rate]);
        }
        c.args([
            "-g",
            &(self.fps() * 2).to_string(),
            "-c:a",
            "aac",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-b:a",
            "128k",
            "-f",
            if local {
                "mp4"
            } else if dual && rehearsal {
                "null"
            } else if multi {
                "tee"
            } else {
                "flv"
            },
            &dest,
        ]);
        Self::output(&mut c);
        let level = Arc::new(AtomicU64::new(0));
        let peak = level.clone();
        let mut child = c
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|_| "No se pudo iniciar ffmpeg.exe. Debe estar junto al programa.")?;
        if let Some(r) = &mut relay {
            r.start(child.id(), &self.routes);
        }
        if let Some(window) = &capture {
            let _ = window.client.send(child.id());
        }
        if let Some(cam) = &camera {
            let _ = cam.client.send(child.id());
        }
        if let Some(m) = &mixer {
            let _ = m.client.send(child.id());
        }
        let audio = inputs.map(|d| d.feed(child.stdin.take().unwrap(), self));
        let image = preview::read(&mut child, self.layout(false, dual), self.repaint.clone());
        let out = child.stderr.take().unwrap();
        let frames = Arc::new(AtomicU64::new(0));
        let count = frames.clone();
        let actual_fps = Arc::new(AtomicU64::new(0));
        let measured = actual_fps.clone();
        let dropped = Arc::new(AtomicU64::new(0));
        let discarded = dropped.clone();
        let failed = Arc::new(AtomicU64::new(0));
        let failures = failed.clone();
        let log = self.log.clone();
        thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if line.starts_with('[') {
                    if let Some(msg) = diagnostics::classify(&line) {
                        log.add("Motor", msg);
                    }
                }
                if let Some(n) = line
                    .strip_prefix("drop_frames=")
                    .and_then(|s| s.trim().parse().ok())
                {
                    discarded.store(n, Ordering::Relaxed);
                }
                if multi && line.contains("failed") {
                    if let Some(i) = recording::failed_output(&line) {
                        failures.fetch_or(1 << i, Ordering::Relaxed);
                    }
                }
                if let Some(v) = line
                    .strip_prefix("fps=")
                    .and_then(|s| s.trim().parse::<f64>().ok())
                {
                    measured.store((v * 10.).round() as u64, Ordering::Relaxed);
                }
                if let Some(db) = line
                    .strip_prefix("lavfi.astats.Overall.Peak_level=")
                    .and_then(|v| v.parse::<f32>().ok())
                {
                    peak.fetch_max((60.0 + db).clamp(0., 60.) as u64, Ordering::Relaxed);
                }
                if let Some(n) = line
                    .strip_prefix("frame=")
                    .and_then(|s| s.trim().parse().ok())
                {
                    count.store(n, Ordering::Relaxed)
                }
            }
        });
        Ok(Session {
            relay,
            live: mode == Mode::Live,
            recording_bytes: 0,
            checked_file: None,
            highlight,
            mixer,
            _capture: capture,
            _camera: camera,
            dual,
            rehearsal,
            image,
            audio,
            level,
            child,
            frames,
            actual_fps,
            dropped,
            failed,
            stop: None,
            file,
        })
    }
}
impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && self.session.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.ask_stop(true);
        }
        let fps = self.fps();
        let mut status = "En espera".to_owned();
        if let Some(s) = &mut self.session {
            s.check_file();
            self.watch.poll(s, &self.mix, &self.log);
            if let Some(audio) = &mut s.audio {
                audio.recover(&self.mix);
            }
            ctx.request_repaint_after(Duration::from_millis(500));
            let n = s.frames.load(Ordering::Relaxed);
            status = if let Some(t) = s.stop {
                if t.elapsed().as_secs() > 6 {
                    let _ = s.child.kill();
                }
                "Cerrando…".into()
            } else if n == 0 {
                "Iniciando…".into()
            } else {
                format!(
                    "{} · {:02}:{:02}",
                    if s.rehearsal {
                        "Ensayo local"
                    } else if !s.live {
                        "Grabando"
                    } else if s.relay.as_ref().is_some_and(|r| !r.online()) {
                        "Sin envío"
                    } else if s.file.is_some() && !s.copy_failed() {
                        "Directo + MP4"
                    } else {
                        "Enviando"
                    },
                    n / fps / 60,
                    n / fps % 60
                )
            };
            if let Ok(Some(code)) = s.child.try_wait() {
                self.log.add(
                    "Sesión",
                    if s.stop.is_some() && code.success() {
                        "Finalizada"
                    } else {
                        "Interrumpida. Revisa el codificador y las fuentes."
                    },
                );
                self.message = if code.success() && n > 0 && s.stop.is_some() {
                    match &s.file {
                        Some(_) if s.copy_failed() => "El directo terminó con un error en la copia local. Revisa el archivo.".into(),
                        Some(name) if recording::has_fragment(name) => format!("Guardado junto al programa como {name}"),
                        Some(_) => "No se pudo confirmar la grabación. Revisa el archivo y el espacio disponible.".into(),
                        None if s.rehearsal => {
                            "Ensayo finalizado. No se publicó ni se guardó vídeo.".into()
                        }
                        None => "Transmisión finalizada.".into(),
                    }
                } else if self.nvenc && n == 0 {
                    "No arrancó. Prueba CPU · x264 y revisa el audio y el destino.".into()
                } else if s.rehearsal {
                    "No se pudo completar el ensayo. Comprueba la cámara, el audio y el codificador.".into()
                } else if !s.live {
                    "Falló la grabación. Revisa la captura, el micrófono y el espacio disponible."
                        .into()
                } else {
                    "No se pudo mantener el directo. Revisa servidor, clave, red y micrófono."
                        .into()
                };
                self.session = None;
                self.texture = None;
                status = "En espera".into();
            }
        }
        if self.session.is_none() {
            self.confirm_stop = None;
            if self.exit_after_stop {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }
        self.workspace(ctx, &status);
        self.log.ui(ctx, &mut self.show_log);
        self.global_keys(ctx);
        self.stop_dialog(ctx);
    }
}
fn main() -> eframe::Result {
    eframe::run_native(
        "Rust Studio",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_drag_and_drop(true)
                .with_inner_size([1160., 750.])
                .with_min_inner_size([830., 590.]),
            ..Default::default()
        },
        Box::new(|cc| {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            #[link(name = "user32")]
            extern "system" {
                fn SetWindowDisplayAffinity(hwnd: isize, affinity: u32) -> i32;
            }
            if let Ok(handle) = cc.window_handle() {
                if let RawWindowHandle::Win32(win) = handle.as_raw() {
                    // Exclude the studio from supported Windows desktop captures to avoid recursion.
                    unsafe {
                        SetWindowDisplayAffinity(win.hwnd.get(), 0x11);
                    }
                }
            }
            workspace::style(&cc.egui_ctx);
            let demo = std::env::args().any(|arg| arg == "--ensayo");
            let mut app = Studio {
                repaint: Some(cc.egui_ctx.clone()),
                hotkeys: hotkeys::Hotkeys::load(&cc.egui_ctx),
                camera: usize::from(demo),
                want_preview: demo,
                editing: demo,

                mics: audio::microphones(),
                cameras: devices("video"),
                nvenc: true,
                ..Default::default()
            };
            if !demo {
                if let Some(deck) = scenes::Deck::load() {
                    app.deck = deck;
                    app.apply_scene(app.deck.active);
                }
            }
            if std::env::args().any(|arg| arg == "--escenas") {
                app.tab = 3;
                if app.deck.list.len() == 1 {
                    app.deck.list.push(scenes::Scene {
                        name: "Pausa".into(),
                        card: true,
                        ..Default::default()
                    });
                }
            }
            if std::env::args().any(|arg| arg == "--cuentas") {
                app.tab = 2;
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Captures desktop to memory only"]
    fn preview_rates() {
        let mut app = Studio {
            camera: 1,
            ..Default::default()
        };
        for index in [0, 6] {
            app.fps_index = index;
            let monitor = app.monitor().unwrap();
            let start = Instant::now();
            while monitor.image.lock().unwrap().is_none() {
                assert!(start.elapsed() < Duration::from_secs(8), "no preview");
                thread::sleep(Duration::from_millis(5));
            }
            thread::sleep(Duration::from_secs(1));
            let start = Instant::now();
            let initial = monitor.image.frames.load(Ordering::Relaxed);
            thread::sleep(Duration::from_secs(3));
            let n = monitor.image.frames.load(Ordering::Relaxed) - initial;
            let measured = n as f64 / start.elapsed().as_secs_f64();
            eprintln!("Requested {} FPS, received {:.1} FPS", app.fps(), measured);
            assert!((measured - app.fps() as f64).abs() < app.fps() as f64 * 0.15);
        }
    }
    #[test]
    #[ignore = "Captures desktop to memory only"]
    fn before_stream() {
        let app = Studio {
            camera: 2,
            vertical: true,
            ..Default::default()
        };
        let m = app.monitor().unwrap();
        thread::sleep(Duration::from_secs(3));
        assert_eq!(m.image.lock().unwrap().as_ref().unwrap().size, [540, 1264]);
    }
    #[test]
    #[ignore = "Uses desktop and test camera without publishing"]
    fn rehearsal() {
        let app = Studio {
            camera: 1,
            fps_index: 6,
            routes: {
                let mut r = destinations::Destinations::default();
                r.dual = true;
                r
            },
            nvenc: true,
            ..Default::default()
        };
        let mut s = app.start(Mode::Rehearse).unwrap();
        thread::sleep(Duration::from_secs(6));
        let frames = s.frames.load(Ordering::Relaxed);
        let delivered = s.image.frames.load(Ordering::Relaxed);
        assert_eq!(s.image.lock().unwrap().as_ref().unwrap().size, [1264, 540]);
        eprintln!("Ensayo a 60 FPS: {delivered} en vista previa y {frames} en el último informe del codificador");
        assert!(delivered > 180 && delivered.abs_diff(frames) < 90);
        assert!(
            s.rehearsal && s.file.is_none() && frames > 60 && s.image.lock().unwrap().is_some(),
            "frames {frames}"
        );
        s.finish();
    }
    #[test]
    fn addresses() {
        assert_eq!(
            endpoint("rtmps://example.org/app/", " abc ").unwrap(),
            "rtmps://example.org/app/abc"
        );
        assert!(endpoint("file:///test", "abc").is_none());
        assert!(endpoint(SERVERS[0], "").is_none());
    }
    #[test]
    #[ignore = "Captures desktop to a local discard sink for a few seconds"]
    fn loopback() {
        let mut listeners = (19485..=19488)
            .map(|port| {
                let server = format!("rtmp://127.0.0.1:{port}/live");
                ff().args([
                    "-loglevel",
                    "info",
                    "-nostats",
                    "-listen",
                    "1",
                    "-i",
                    &format!("{server}/test"),
                    "-map",
                    "0:v",
                    "-map",
                    "0:a",
                    "-f",
                    "null",
                    "-",
                ])
                .stdin(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
            })
            .collect::<Vec<_>>();
        thread::sleep(Duration::from_millis(700));
        let mut app = Studio {
            routes: {
                let mut r = destinations::Destinations::test_routes(4);
                r.dual = true;
                r
            },
            camera: 2,
            vertical: true,
            desktop: true,
            nvenc: true,
            crop: true,
            ..Default::default()
        };
        app.cameras = vec!["Sin cámara".into(), "Demo".into(), "Roja".into()];
        app.store_scene();
        app.deck.list.push(scenes::Scene {
            card: true,
            color: [0, 190, 30],
            text: "Regreso pronto".into(),
            ..Default::default()
        });
        app.session = Some(app.start(Mode::Live).unwrap());
        let pid = app.session.as_ref().unwrap().child.id();
        thread::sleep(Duration::from_secs(4));
        app.switch_scene(1);
        thread::sleep(Duration::from_secs(3));
        let green = app
            .session
            .as_ref()
            .unwrap()
            .image
            .lock()
            .unwrap()
            .as_ref()
            .map(|im| (im[(10, 10)], im[(im.size[0] - 10, 10)]));
        app.deck.effect = scenes::Effect::Cut;
        app.switch_scene(0);
        thread::sleep(Duration::from_secs(4));
        let mut s = app.session.take().unwrap();
        let same_pid = pid == s.child.id();
        let restored = s
            .image
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|im| im[(im.size[0] - 35, im.size[1] - 30)].r() > 160);
        let frames = s.frames.load(Ordering::Relaxed);
        s.finish();
        drop(s);
        thread::sleep(Duration::from_millis(600));
        for (i, listener) in listeners.iter_mut().enumerate() {
            let result = listener.try_wait().unwrap();
            if result.is_none() {
                let _ = listener.kill();
                let _ = listener.wait();
            }
            let mut log = String::new();
            std::io::Read::read_to_string(&mut listener.stderr.take().unwrap(), &mut log).unwrap();
            let resolution = if i == 2 { "720x1280" } else { "1280x720" };
            assert!(
                log.contains(resolution) && log.contains("Audio: aac"),
                "Destino {i} sin {resolution} o audio AAC: {log}"
            );
            assert!(
                frames > 150 && result.is_some_and(|r| r.success()),
                "{frames} frames, {result:?}"
            );
        }
        assert!(
            same_pid && restored && green.is_some_and(|(a, b)| a.g() > 150 && b.g() > 150),
            "restored {restored} green {green:?}"
        );
    }
    #[test]
    #[ignore = "Requires NVENC and FFmpeg, uses a synthetic Full HD test pattern"]
    fn full_hd_recording() {
        let app = Studio {
            hd: true,
            full_preview: true,
            nvenc: true,
            ..Default::default()
        };
        let mut app = app;
        app.session = Some(app.start(Mode::Record).unwrap());
        app.ask_stop(false);
        assert_eq!(app.confirm_stop, Some(false));
        app.ask_stop(true);
        assert_eq!(app.confirm_stop, Some(true));
        assert!(app.session.as_ref().unwrap().stop.is_none());
        app.confirm_stop = None;
        let mut session = app.session.take().unwrap();
        let file = std::env::current_exe()
            .unwrap()
            .with_file_name(session.file.as_ref().unwrap());
        thread::sleep(Duration::from_secs(4));
        let dimensions = session.image.lock().unwrap().as_ref().map(|img| img.size);
        let count = session.image.frames.load(Ordering::Relaxed);
        session.finish();
        drop(session);
        let probe = ff()
            .arg("-i")
            .arg(&file)
            .args(["-frames:v", "1", "-f", "null", "-"])
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&probe.stderr);
        eprintln!(
            "Preview {dimensions:?}, {count} frames. {}",
            log.lines()
                .find(|line| line.contains("Video: h264"))
                .unwrap_or("missing H264")
        );
        if probe.status.success() {
            std::fs::remove_file(file).unwrap();
        }
        assert!(
            probe.status.success() && log.contains("1920x1080") && log.contains("Video: h264"),
            "{log}"
        );
        assert_eq!(dimensions, Some([1920, 1080]));
        assert!(count > 30);
    }
    #[test]
    #[ignore = "Requires WASAPI output device"]
    fn recording() {
        let app = Studio {
            desktop: true,
            mic: 1,
            camera: 2,
            placement: placement::Placement {
                x: 0.1,
                y: 0.1,
                width: 0.4,
            },
            fps_index: 6,
            ..Default::default()
        };
        let mut s = app.start(Mode::Record).unwrap();
        let file = std::env::current_exe()
            .unwrap()
            .with_file_name(s.file.as_ref().unwrap());
        thread::sleep(Duration::from_secs(4));
        let has_image = s
            .image
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|im| im[(244, 131)].r() > 200 && im[(244, 131)].g() < 40);
        let peak = s.level.load(Ordering::Relaxed);
        s.finish();
        drop(s);
        let ok = ff()
            .args(["-v", "error", "-xerror", "-i"])
            .arg(&file)
            .args(["-map", "0:v", "-map", "0:a", "-f", "null", "-"])
            .status()
            .unwrap()
            .success();
        let probe = ff()
            .args(["-hide_banner", "-i"])
            .arg(&file)
            .output()
            .unwrap();
        let meta = String::from_utf8_lossy(&probe.stderr);
        let frame = ff()
            .args(["-v", "error", "-i"])
            .arg(&file)
            .args([
                "-vf",
                "crop=4:4:324:174,format=rgb24",
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .output()
            .unwrap();
        assert!(
            meta.contains("60 fps") && frame.stdout[0] > 200 && frame.stdout[1] < 40,
            "{meta}"
        );
        if ok {
            std::fs::remove_file(file).unwrap();
        }
        assert!(has_image && ok && peak > 20, "peak {peak}");
    }
}
