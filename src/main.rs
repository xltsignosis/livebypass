#![windows_subsystem = "windows"]
mod audio;
mod chat;
mod destinations;
mod placement;
mod preview;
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
    rehearsal: bool,
    image: preview::Picture,
    child: Child,
    audio: Option<audio::AudioHandle>,
    level: Arc<AtomicU64>,
    frames: Arc<AtomicU64>,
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
    editing: bool,
    placement: placement::Placement,
    fps_index: usize,
    monitor: Option<preview::Monitor>,
    texture: Option<egui::TextureHandle>,
    want_preview: bool,
    settings: (bool, bool, bool, usize, usize),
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
    fn filter(&self) -> String {
        let (mut w, mut h) = if self.hd { (1920, 1080) } else { (1280, 720) };
        if self.vertical {
            std::mem::swap(&mut w, &mut h)
        }
        if self.vertical && self.crop {
            format!("crop=w='min(iw,ih*9/16)':h='min(ih,iw*16/9)',scale={w}:{h}:flags=fast_bilinear,setsar=1,format=yuv420p")
        } else {
            format!("scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=fast_bilinear,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,format=yuv420p")
        }
    }
    fn start(&self, mode: Mode) -> Result<Session, &'static str> {
        let local = mode == Mode::Record;
        let rehearsal = mode == Mode::Rehearse;
        let file = local.then(|| {
            format!(
                "Prueba-{}.mp4",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs()
            )
        });
        let dest = match &file {
            Some(f) => std::env::current_exe()
                .unwrap()
                .with_file_name(f)
                .to_string_lossy()
                .into_owned(),
            None if rehearsal => "NUL".to_string(),
            None => self.routes.url()?,
        };
        let mut c = ff();
        c.args([
            if rehearsal { "-y" } else { "-n" },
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
        if cfg!(test) && local {
            c.args(["-re", "-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=30"]);
        } else {
            c.args([
                "-f",
                "gdigrab",
                "-framerate",
                &self.fps().to_string(),
                "-i",
                "desktop",
            ]);
        }
        let desktop = if self.desktop {
            let d = audio::Desktop::open()?;
            c.args([
                "-nostdin",
                "-probesize",
                "32",
                "-analyzeduration",
                "1",
                "-f",
                "f32le",
                "-ar",
                &d.rate.to_string(),
                "-ac",
                &d.channels.to_string(),
                "-i",
                "pipe:0",
            ]);
            Some(d)
        } else {
            None
        };
        if self.mic == 0 {
            if !self.desktop {
                c.args(["-re", "-f", "lavfi", "-i", "anullsrc=r=44100:cl=stereo"]);
            }
        } else if cfg!(test) {
            c.args(["-re", "-f", "lavfi", "-i", "sine=frequency=440"]);
        } else {
            c.args([
                "-f",
                "dshow",
                "-i",
                &format!("audio={}", self.mics[self.mic]),
            ]);
        }
        let rate = match (self.hd, self.fps() > 30) {
            (true, true) => "6000k",
            (true, false) => "5500k",
            (false, true) => "4500k",
            _ => "3000k",
        };
        self.video(&mut c, &self.filter(), false);
        if self.desktop {
            c.arg("-shortest");
        }
        c.args(["-map", "[main]"]);
        let meter = r"astats=metadata=1:reset=1:measure_perchannel=none:measure_overall=Peak_level,ametadata=print:key=lavfi.astats.Overall.Peak_level:file='pipe\:2':direct=1";
        if self.desktop && self.mic != 0 {
            c.args([
                "-filter_complex",
                &format!("[1:a][2:a]amix=inputs=2:duration=first,{meter}[mix]"),
                "-map",
                "[mix]",
            ]);
        } else {
            c.args(["-map", "1:a", "-af", meter]);
        }
        c.args(["-fps_mode", "cfr"]);
        if self.nvenc {
            c.args([
                "-c:v",
                "h264_nvenc",
                "-preset",
                "p3",
                "-tune",
                "ll",
                "-zerolatency",
                "1",
                "-delay",
                "0",
                "-rc",
                "cbr",
                "-bf",
                "0",
            ]);
        } else {
            c.args([
                "-c:v",
                "libx264",
                "-threads",
                "3",
                "-preset",
                "veryfast",
                "-tune",
                "zerolatency",
            ]);
        }
        let multi = mode == Mode::Live && self.routes.count() > 1;
        if multi {
            c.args([
                "-flags:v",
                "+global_header",
                "-flags:a",
                "+global_header",
                "-use_fifo",
                "1",
                "-fifo_options",
                "queue_size=90:drop_pkts_on_overflow=1",
            ]);
        }
        c.args([
            "-g",
            &(self.fps() * 2).to_string(),
            "-b:v",
            rate,
            "-maxrate",
            rate,
            "-bufsize",
            rate,
            "-c:a",
            "aac",
            "-ar",
            "44100",
            "-ac",
            "2",
            "-b:a",
            "128k",
            "-f",
            if local {
                "mp4"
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
        let audio = desktop.map(|d| d.feed(child.stdin.take().unwrap()));
        let image = preview::read(&mut child, self.vertical, false, self.repaint.clone());
        let out = child.stderr.take().unwrap();
        let frames = Arc::new(AtomicU64::new(0));
        let count = frames.clone();
        let failed = Arc::new(AtomicU64::new(0));
        let failures = failed.clone();
        thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if multi && line.contains("failed") {
                    if let Some(i) = line
                        .split_once("Slave muxer #")
                        .and_then(|(_, s)| s.split_whitespace().next())
                        .and_then(|s| s.parse::<u32>().ok())
                        .filter(|i| *i < 4)
                    {
                        failures.fetch_or(1 << i, Ordering::Relaxed);
                    }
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
            rehearsal,
            image,
            audio,
            level,
            child,
            frames,
            failed,
            stop: None,
            file,
        })
    }
}
impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let fps = self.fps();
        let mut status = "En espera".to_owned();
        if let Some(s) = &mut self.session {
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
                    } else if s.file.is_some() {
                        "Grabando"
                    } else {
                        "Enviando"
                    },
                    n / fps / 60,
                    n / fps % 60
                )
            };
            if let Ok(Some(code)) = s.child.try_wait() {
                self.message = if code.success() && n > 0 && s.stop.is_some() {
                    match &s.file {
                        Some(name) => format!("Guardado junto al programa como {name}"),
                        None if s.rehearsal => {
                            "Ensayo finalizado. No se publicó ni se guardó vídeo.".into()
                        }
                        None => "Transmisión finalizada.".into(),
                    }
                } else if self.nvenc && n == 0 {
                    "No arrancó. Prueba CPU · x264 y revisa el audio y el destino.".into()
                } else if s.rehearsal {
                    "No se pudo completar el ensayo. Comprueba la cámara, el audio y el codificador.".into()
                } else if s.file.is_some() {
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
        self.panel(ctx);
        egui::CentralPanel::default().frame(egui::Frame::none().fill(Color32::from_rgb(17,21,31)).inner_margin(24.)).show(ctx,|ui|{
 egui::ScrollArea::vertical().show(ui,|ui|{
 ui.spacing_mut().item_spacing=Vec2::new(8.,10.);
 ui.spacing_mut().button_padding=Vec2::new(12.,8.);
 ui.visuals_mut().selection.bg_fill=Color32::from_rgb(24,106,97);
 ui.horizontal(|ui|{ui.heading(RichText::new("Rust Studio").size(26.).strong().color(Color32::WHITE));ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{ui.colored_label(GREEN,status);});});
 ui.label(format!("Escritorio completo  /  {} FPS  /  H.264",self.fps()));
 ui.separator();
 if self.session.is_none(){
 self.routes.ui(ui);
 ui.separator();
 ui.horizontal_wrapped(|ui|{
 ui.selectable_value(&mut self.hd,false,"720p");ui.selectable_value(&mut self.hd,true,"1080p");ui.separator();
 ui.selectable_value(&mut self.vertical,false,"Horizontal");ui.selectable_value(&mut self.vertical,true,"Vertical");
 });
 ui.horizontal_wrapped(|ui|{ui.label("FPS");for i in [1,2,3,0,4,5,6]{ui.selectable_value(&mut self.fps_index,i,[30,15,24,25,48,50,60][i].to_string());}});
 if self.vertical{ui.checkbox(&mut self.crop,"Rellenar pantalla vertical recortando los lados");}
 ui.horizontal_wrapped(|ui|{
 ui.selectable_value(&mut self.nvenc,false,"CPU · x264");
 ui.selectable_value(&mut self.nvenc,true,"GPU · NVIDIA NVENC");
 });
 ui.horizontal(|ui|{ui.checkbox(&mut self.desktop,"Audio del escritorio");if ui.button("Actualizar micrófonos").clicked(){self.mics=devices("audio");self.mic=0;}});

 egui::ComboBox::from_id_salt("mic").width(ui.available_width()).selected_text(&self.mics[self.mic]).show_ui(ui,|ui|{for (i,m) in self.mics.iter().enumerate(){ui.selectable_value(&mut self.mic,i,m);}});
 ui.collapsing("Chat unificado",|ui|self.chat.ui(ui));
 }else{
 if self.session.as_ref().is_some_and(|s|!s.rehearsal && s.file.is_none()){ui.label(format!("Destinos · {}",self.routes.names()));
 let failed=self.routes.failed_names(self.session.as_ref().unwrap().failed.load(Ordering::Relaxed));
 if !failed.is_empty(){ui.colored_label(Color32::LIGHT_RED,format!("Error de envío · {failed}"));}}
 self.chat.ui(ui);
 }
 if let Some(s)=&self.session{
 ctx.request_repaint_after(Duration::from_millis(150));
 let peak=s.level.swap(0,Ordering::Relaxed);
 ui.add(egui::ProgressBar::new(peak as f32/60.).fill(if peak>=58{Color32::LIGHT_RED}else{GREEN}).text(if peak==0{"Sin señal".into()}else{format!("Audio  {} dBFS",peak as i64-60)}));
 }else if !self.desktop && self.mic==0 {ui.colored_label(Color32::GOLD,"Sin audio. Activa el escritorio o elige un micrófono.");}

 if self.session.as_ref().is_some_and(|s|s.rehearsal){ui.colored_label(GREEN,"ENSAYO LOCAL · Sin publicar ni guardar vídeo");}else{ui.label("Se captura todo el escritorio. Cierra los datos privados antes de emitir.");}
 let w=ui.available_width();
 if let Some(s)=&mut self.session{
 if ui.add_sized([w,42.],egui::Button::new("Detener").fill(Color32::from_rgb(168,48,67))).clicked(){s.finish()}
 }else{
 let mut action=None;
 if ui.add_sized([w,38.],egui::Button::new("Ensayar directo · sin publicar").fill(Color32::from_rgb(43,75,119))).clicked(){action=Some(Mode::Rehearse)}
 ui.horizontal(|ui|{
 if ui.add_sized([w*0.4,42.],egui::Button::new("Grabar prueba")).clicked(){action=Some(Mode::Record)}
 if ui.add_sized([w*0.6-8.,42.],egui::Button::new(RichText::new(format!("Iniciar directo ({})",self.routes.count())).strong().color(Color32::BLACK)).fill(GREEN)).clicked(){action=Some(Mode::Live)}
 });
 if let Some(local)=action{self.monitor=None; self.want_preview=false;self.texture=None;match self.start(local){Ok(s)=>{if s.rehearsal{self.chat.demo()}else if self.chat.demo{self.chat.disconnect()}self.session=Some(s);self.message.clear();ctx.request_repaint()},Err(msg)=>self.message=msg.into()}}
 }
 ui.label(&self.message);
 });
 });
    }
}
fn main() -> eframe::Result {
    eframe::run_native(
        "Rust Studio",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1050., 775.])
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
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            let demo = std::env::args().any(|arg| arg == "--ensayo");
            Ok(Box::new(Studio {
                repaint: Some(cc.egui_ctx.clone()),
                camera: usize::from(demo),
                want_preview: demo,
                editing: demo,

                mics: devices("audio"),
                cameras: devices("video"),
                nvenc: true,
                ..Default::default()
            }))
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
        assert_eq!(m.image.lock().unwrap().as_ref().unwrap().size, [288, 674]);
    }
    #[test]
    #[ignore = "Uses desktop and test camera without publishing"]
    fn rehearsal() {
        let app = Studio {
            camera: 1,
            fps_index: 6,

            nvenc: true,
            ..Default::default()
        };
        let mut s = app.start(Mode::Rehearse).unwrap();
        thread::sleep(Duration::from_secs(6));
        let frames = s.frames.load(Ordering::Relaxed);
        let delivered = s.image.frames.load(Ordering::Relaxed);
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
                    "error",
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
                .spawn()
                .unwrap()
            })
            .collect::<Vec<_>>();
        thread::sleep(Duration::from_millis(700));
        let app = Studio {
            routes: destinations::Destinations::test_routes(4),
            vertical: true,
            desktop: true,
            nvenc: true,
            crop: true,
            ..Default::default()
        };
        let mut s = app.start(Mode::Live).unwrap();
        thread::sleep(Duration::from_secs(7));
        let frames = s.frames.load(Ordering::Relaxed);
        s.finish();
        drop(s);
        thread::sleep(Duration::from_millis(600));
        for listener in &mut listeners {
            let result = listener.try_wait().unwrap();
            if result.is_none() {
                let _ = listener.kill();
                let _ = listener.wait();
            }
            assert!(
                frames > 150 && result.is_some_and(|r| r.success()),
                "{frames} frames, {result:?}"
            );
        }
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
            .is_some_and(|im| im[(130, 70)].r() > 200 && im[(130, 70)].g() < 40);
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
