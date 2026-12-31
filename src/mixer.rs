use super::*;
use scenes::{Effect, Scene};
use std::{
    io::Read,
    sync::{atomic::AtomicBool, mpsc, Mutex},
};
type Request = (Scene, Effect, u64);
pub struct Mixer {
    pub camera_rate: Arc<AtomicU64>,
    pub fresh: Arc<AtomicU64>,
    worker: Option<thread::JoinHandle<()>>,
    #[cfg(test)]
    interrupt: Arc<AtomicBool>,
    pub client: mpsc::Sender<u32>,
    tx: mpsc::SyncSender<Request>,
    active: Arc<AtomicBool>,
    state: Arc<AtomicU64>,
}
impl Drop for Mixer {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        // Session closes the encoder first, releasing any pending pipe write.
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
#[derive(Clone)]
struct Config {
    hd: bool,
    vertical: bool,
    dual: bool,
    fps_index: usize,
    cameras: Vec<String>,
    size: usize,
}
struct Renderer {
    camera: Option<capture::Capture>,
    child: Child,
    _capture: Option<capture::Capture>,
    latest: Arc<Mutex<capture::Frames>>,
}
impl Drop for Renderer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Config {
    fn open(&self, scene: Scene) -> Result<Renderer, &'static str> {
        let mut app = Studio {
            hd: self.hd,
            vertical: self.vertical,
            fps_index: self.fps_index,
            cameras: self.cameras.clone(),
            ..Default::default()
        };
        app.deck.list[0] = scene;
        app.apply_scene(0);
        app.deck.current().validate_layers()?;
        let mut c = ff();
        c.args([
            "-loglevel",
            "error",
            "-threads",
            "1",
            "-thread_queue_size",
            "2",
        ]);
        let capture = app.capture_input(&mut c)?;
        let camera = app.video(&mut c, false, self.dual, true)?;
        let mut child = c
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(if cfg!(test) {
                Stdio::inherit()
            } else {
                Stdio::null()
            })
            .spawn()
            .map_err(|_| "No se pudo abrir la escena.")?;
        if let Some(window) = &capture {
            let _ = window.client.send(child.id());
        }
        if let Some(cam) = &camera {
            let _ = cam.client.send(child.id());
        }
        let mut out = child.stdout.take().unwrap();
        let latest = Arc::new(Mutex::new(capture::Frames::default()));
        let slot = latest.clone();
        let size = self.size;
        thread::spawn(move || {
            let mut next = vec![0; size];
            while out.read_exact(&mut next).is_ok() {
                let reuse = slot.lock().unwrap().push(next);
                next = reuse.unwrap_or_else(|| vec![0; size]);
            }
        });
        Ok(Renderer {
            camera,
            child,
            _capture: capture,
            latest,
        })
    }
}
// Draw directly into YUV420 so a failed renderer cannot take down the card.
fn emergency(frame: &mut [u8], w: usize, h: usize, dual: bool) {
    use font8x8::{UnicodeFonts, BASIC_FONTS};
    frame[..w * h].fill(32);
    frame[w * h..].fill(128);
    for portrait in 0..=usize::from(dual) {
        let (width, height) = if portrait == 1 {
            (h, w / 2)
        } else {
            (if dual { w / 2 } else { w }, h)
        };
        let scale = width.min(height) / 96;
        for (line, text) in ["VOLVEMOS", "PRONTO"].iter().enumerate() {
            let x0 = (width - text.len() * 8 * scale) / 2;
            let y0 = height / 2 + line * 11 * scale - 9 * scale;
            for (letter, c) in text.chars().enumerate() {
                for (row, mask) in BASIC_FONTS.get(c).unwrap().iter().enumerate() {
                    for col in 0..8 {
                        if mask & (1 << col) == 0 {
                            continue;
                        }
                        let left = x0 + (letter * 8 + col) * scale;
                        let top = y0 + row * scale;
                        for y in top..top + scale {
                            for x in left..left + scale {
                                let offset = if portrait == 1 {
                                    x * w + w - 1 - y
                                } else {
                                    y * w + x
                                };
                                frame[offset] = if line == 0 { 233 } else { 185 };
                            }
                        }
                    }
                }
            }
        }
    }
}
#[test]
fn emergency_layouts() {
    for (w, h, dual) in [(1280, 720, false), (720, 1280, false), (2560, 720, true)] {
        let mut buf = vec![0; w * h * 3 / 2];
        emergency(&mut buf, w, h, dual);
        for side in 0..=usize::from(dual) {
            let span = if dual { w / 2 } else { w };
            assert!(buf[..w * h]
                .chunks_exact(w)
                .any(|row| row[side * span..(side + 1) * span].contains(&233)));
        }
        assert!(buf[w * h..].iter().all(|b| *b == 128));
    }
}
fn mix(out: &mut [u8], from: &[u8], to: &[u8], weight: u16) {
    let a = 256 - weight;
    for ((d, &x), &y) in out.iter_mut().zip(from).zip(to) {
        *d = ((x as u16 * a + y as u16 * weight) >> 8) as u8;
    }
}
fn transition(out: &mut [u8], from: &[u8], to: &[u8], black: &[u8], effect: Effect, t: u16) {
    match effect {
        Effect::Cut => out.copy_from_slice(to),
        Effect::Fade => mix(out, from, to, t),
        Effect::Black if t < 128 => mix(out, from, black, t * 2),
        Effect::Black => mix(out, black, to, (t - 128) * 2),
    }
}
impl Mixer {
    pub fn status(&self) -> Option<&'static str> {
        match self.state.load(Ordering::Acquire) {
            1 => Some("Preparando escena…"),
            2 => Some("Transición en curso"),
            3 => Some("Volvemos pronto · Recuperando la fuente…"),
            4 => Some("Sin cámara · Buscando el dispositivo original…"),
            _ => None,
        }
    }
    pub fn request(&self, scene: Scene, fx: Effect, ms: u64) -> bool {
        if self
            .state
            .try_update(Ordering::AcqRel, Ordering::Acquire, |s| {
                if s == 0 || s == 3 || s == 4 {
                    Some(1)
                } else {
                    None
                }
            })
            .is_err()
        {
            return false;
        }
        self.tx.try_send((scene, fx, ms)).is_ok()
    }
    pub fn start(app: &Studio, c: &mut Command, dual: bool) -> Result<Self, &'static str> {
        let (w, h) = if app.hd { (1920, 1080) } else { (1280, 720) };
        let (w, h) = if dual {
            (w * 2, h)
        } else if app.vertical {
            (h, w)
        } else {
            (w, h)
        };
        let size = w * h * 3 / 2;
        let cfg = Config {
            size,
            hd: app.hd,
            vertical: app.vertical,
            dual,
            fps_index: app.fps_index,
            cameras: app.cameras.clone(),
        };
        let initial = app.snapshot();
        let mut camera = initial.camera.clone();
        let mut desired = initial.clone();
        let mut renderer = Some(cfg.open(initial)?);
        let fps = app.fps();
        let (mut pipe, client, expected) = capture::pipe_input(c, w, h, fps)?;
        let (tx, rx) = mpsc::sync_channel::<Request>(1);
        let active = Arc::new(AtomicBool::new(true));
        let running = active.clone();
        let state = Arc::new(AtomicU64::new(1));
        let status = state.clone();
        let fresh = Arc::new(AtomicU64::new(0));
        let rendered = fresh.clone();
        let camera_rate = Arc::new(AtomicU64::new(0));
        let measured = camera_rate.clone();
        #[cfg(test)]
        let interrupt = Arc::new(AtomicBool::new(false));
        #[cfg(test)]
        let simulate_loss = interrupt.clone();
        let worker = thread::spawn(move || {
            if !capture::connect(&pipe, expected, &running) {
                return;
            }
            let period = Duration::from_secs_f64(1. / fps as f64);
            let mut tick = Instant::now();
            let mut black = vec![128; size];
            black[..w * h].fill(16);
            let mut current = black.clone();
            let mut previous = Vec::new();
            let mut blended = Vec::new();
            let mut effect = Effect::Cut;
            let mut length = 1;
            let mut step = 0;
            let mut waiting = true;
            let mut opened = Instant::now();
            let mut outgoing: Option<Renderer> = None;
            let mut opening: Option<thread::JoinHandle<Option<Renderer>>> = None;
            let mut retry = None;
            let mut without_camera = false;
            let mut last_frame = Instant::now();
            let mut probe: Option<thread::JoinHandle<Vec<String>>> = None;
            while running.load(Ordering::Acquire) {
                #[cfg(test)]
                if simulate_loss.swap(false, Ordering::AcqRel) {
                    renderer = None;
                }
                if let Ok((scene, fx, ms)) = rx.try_recv() {
                    desired = scene.clone();
                    retry = None;
                    without_camera = false;
                    probe = None;
                    // Only overlap two captures during a transition. A physical camera may be exclusive.
                    let exclusive = !camera.is_empty()
                        && camera == scene.camera
                        && cfg.cameras.get(1) != Some(&camera);
                    camera = scene.camera.clone();
                    let release = if exclusive {
                        renderer.take()
                    } else {
                        outgoing = renderer.take();
                        None
                    };
                    let config = cfg.clone();
                    opening = Some(thread::spawn(move || {
                        drop(release);
                        config.open(scene).ok()
                    }));
                    opened = Instant::now();
                    waiting = true;
                    effect = fx;
                    length = (ms * fps / 1000).max(1);
                    step = 0;
                }
                if retry.is_some_and(|t| Instant::now() >= t) && opening.is_none() {
                    retry = None;
                    if without_camera && renderer.is_some() {
                        probe = Some(thread::spawn(|| devices("video")));
                    } else {
                        let mut scene = desired.clone();
                        if without_camera {
                            scene.camera.clear();
                        }
                        let config = cfg.clone();
                        opening = Some(thread::spawn(move || config.open(scene).ok()));
                        opened = Instant::now();
                        waiting = true;
                        effect = Effect::Cut;
                    }
                }
                if probe.as_ref().is_some_and(|t| t.is_finished()) {
                    let names = probe.take().unwrap().join().unwrap_or_default();
                    if names.contains(&desired.camera) && without_camera && opening.is_none() {
                        let config = cfg.clone();
                        let scene = desired.clone();
                        outgoing = renderer.take();
                        without_camera = false;
                        opening = Some(thread::spawn(move || config.open(scene).ok()));
                        opened = Instant::now();
                        waiting = true;
                        effect = Effect::Cut;
                    } else {
                        retry = Some(Instant::now() + Duration::from_secs(5));
                    }
                }
                if opening.as_ref().is_some_and(|t| t.is_finished()) {
                    renderer = opening.take().unwrap().join().ok().flatten();
                }
                if let Some(r) = &outgoing {
                    let outgoing_frame = r.latest.lock().unwrap().next();
                    if let Some(mut old) = outgoing_frame {
                        if waiting {
                            std::mem::swap(&mut current, &mut old);
                        } else if step > 0 {
                            std::mem::swap(&mut previous, &mut old);
                        }
                        r.latest.lock().unwrap().recycle(old);
                    }
                }
                // Camera discovery must not mask loss of the main source.
                let failed = (renderer.is_some() || (retry.is_none() && probe.is_none()))
                    && (opening.is_none()
                        && renderer.as_mut().is_none_or(|r| {
                            r.camera.as_ref().is_some_and(capture::Capture::stopped)
                                || matches!(r.child.try_wait(), Ok(Some(_)))
                        })
                        || (waiting && opened.elapsed() > Duration::from_secs(6))
                        || (!waiting && last_frame.elapsed() > Duration::from_secs(5)));
                if failed {
                    probe = None;
                    let fallback = !without_camera && !desired.camera.is_empty();
                    if fallback && outgoing.is_some() && status.load(Ordering::Acquire) == 4 {
                        renderer = outgoing.take();
                        last_frame = Instant::now();
                        without_camera = true;
                        retry = Some(Instant::now() + Duration::from_secs(5));
                    } else {
                        emergency(&mut current, w, h, dual);
                        renderer = None;
                        outgoing = None;
                        without_camera = !desired.camera.is_empty();
                        retry = Some(
                            Instant::now()
                                + Duration::from_millis(if fallback { 100 } else { 3000 }),
                        );
                        status.store(3, Ordering::Release);
                    }
                    opening = None;
                    waiting = false;
                    step = 0;
                } else if let Some(r) = &renderer {
                    let frame = r.latest.lock().unwrap().next();
                    if let Some(mut next) = frame {
                        rendered.fetch_add(1, Ordering::Relaxed);
                        last_frame = Instant::now();
                        if waiting {
                            if effect != Effect::Cut {
                                previous.clone_from(&current);
                                blended.resize(size, 0);
                                step = 1;
                                status.store(2, Ordering::Release);
                            } else {
                                outgoing = None;
                                if without_camera {
                                    retry = Some(Instant::now() + Duration::from_secs(4));
                                    status.store(4, Ordering::Release);
                                } else {
                                    status.store(0, Ordering::Release);
                                }
                            }
                            waiting = false;
                        }
                        std::mem::swap(&mut next, &mut current);
                        r.latest.lock().unwrap().recycle(next);
                    }
                }
                let rate = renderer
                    .as_ref()
                    .and_then(|r| r.camera.as_ref())
                    .map_or(0, |c| c.camera_rate.load(Ordering::Relaxed));
                measured.store(rate, Ordering::Relaxed);
                let frame = if step > 0 {
                    transition(
                        &mut blended,
                        &previous,
                        &current,
                        &black,
                        effect,
                        (step * 256 / length) as u16,
                    );
                    if step >= length {
                        step = 0;
                        outgoing = None;
                        status.store(0, Ordering::Release);
                    } else {
                        step += 1;
                    }
                    &blended
                } else {
                    &current
                };
                if pipe.write_all(frame).is_err() {
                    break;
                }
                tick += period;
                if tick.elapsed() > period * 3 {
                    tick = Instant::now();
                }
                thread::sleep(tick.saturating_duration_since(Instant::now()));
            }
        });
        Ok(Self {
            fresh,
            camera_rate,
            worker: Some(worker),
            #[cfg(test)]
            interrupt,
            client,
            tx,
            active,
            state,
        })
    }
}
impl Studio {
    pub fn program(&self, c: &mut Command, dual: bool) {
        let l = self.layout(false, dual);
        let (w, h) = (l.width, l.height);
        let caption = chat::Highlight::filter(c, self.fps());
        let mut graph = if dual {
            format!("[0:v]split=2[a][b];[a]crop=iw/2:ih:0:0,{caption},split=2[main][ws];[b]crop=iw/2:ih:iw/2:0,transpose=cclock,{caption},split=2[portrait][ts];[ws]scale={w}:{h},setsar=1[wp];[ts]scale={}:{h},setsar=1[tp];[wp][tp]hstack=inputs=2",l.extra)
        } else {
            format!("[0:v]{caption},split=2[main][s];[s]scale={w}:{h}:flags=bicubic")
        };
        if self.mixed_audio() {
            graph.push_str(&format!(
                "[view];[1:a]showwaves=s=16x16:r={}[clock];[view][clock]overlay=x=W:y=H:shortest=1",
                self.fps()
            ));
        }
        graph.push_str(",format=rgb24[preview]");
        c.args(["-filter_complex_threads", "2", "-filter_complex", &graph]);
    }
}
#[test]
#[ignore = "Fallo de captura y recuperación con FFmpeg"]
fn emergency_recovery() {
    let mut app = Studio::default();
    app.deck.list[0].card = true;
    app.deck.list.push(app.deck.current().clone());
    let s = app.start(Mode::Rehearse).unwrap();
    let mixer = s.mixer.as_ref().unwrap();
    let wait = |n| {
        let start = Instant::now();
        while mixer.state.load(Ordering::Acquire) != n {
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "Estado {:?}",
                mixer.status()
            );
            thread::sleep(Duration::from_millis(60));
        }
    };
    wait(0);
    mixer.interrupt.store(true, Ordering::Release);
    wait(3);
    let frames = s.image.frames.load(Ordering::Relaxed);
    thread::sleep(Duration::from_millis(1100));
    assert!(s.image.frames.load(Ordering::Relaxed) > frames);
    assert!(s
        .image
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .pixels
        .iter()
        .any(|p| p.g() > 210));
    wait(0);
}
#[test]
#[ignore = "Synthetic camera recovery with bundled FFmpeg"]
fn camera_recovery() {
    let mut app = Studio {
        camera: 1,
        cameras: vec![
            "Sin cámara".into(),
            "Cámara de prueba · patrón de color".into(),
        ],
        ..Default::default()
    };
    app.deck.list[0].card = true;
    app.deck.list.push(app.deck.current().clone());
    let mut s = app.start(Mode::Rehearse).unwrap();
    let mixer = s.mixer.as_ref().unwrap();
    let wait = |state| {
        for _ in 0..150 {
            if mixer.state.load(Ordering::Acquire) == state {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("Estado esperado {state}, actual {:?}", mixer.status());
    };
    wait(0);
    mixer.interrupt.store(true, Ordering::Release);
    wait(4);
    let before = s.frames.load(Ordering::Relaxed);
    wait(0);
    assert!(s.frames.load(Ordering::Relaxed) > before + 30);
    assert!(s.child.try_wait().unwrap().is_none());
}
#[test]
fn transitions() {
    let mut o = [0];
    let a = [20];
    let b = [220];
    let k = [16];
    for (fx, t, expected) in [
        (Effect::Cut, 0, 220),
        (Effect::Fade, 128, 120),
        (Effect::Black, 128, 16),
        (Effect::Fade, 256, 220),
        (Effect::Black, 256, 220),
    ] {
        transition(&mut o, &a, &b, &k, fx, t);
        assert_eq!(o[0], expected);
    }
}

#[test]
#[ignore = "Local synthetic scenes and recording"]
fn recording_switch() {
    let mut app = Studio::default();
    app.deck.list = vec![
        Scene {
            card: true,
            color: [200, 20, 10],
            text: "Bienvenidos".into(),
            ..Default::default()
        },
        Scene {
            card: true,
            color: [10, 20, 210],
            text: "Pausa".into(),
            ..Default::default()
        },
    ];
    app.deck.ms = 850;
    app.session = Some(app.start(Mode::Record).unwrap());
    let file = std::env::current_exe()
        .unwrap()
        .with_file_name(app.session.as_ref().unwrap().file.as_ref().unwrap());
    let mut samples = Vec::new();
    for n in 0..3 {
        if n > 0 {
            if n == 2 {
                app.deck.effect = Effect::Black;
            }
            app.switch_scene(2 - n);
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            let s = app.session.as_mut().unwrap();
            assert!(s.child.try_wait().unwrap().is_none());
            if let Some(img) = s.image.lock().unwrap().take() {
                samples.push((n, img[(40, 40)]));
            }
            thread::sleep(Duration::from_millis(15));
        }
    }
    app.session.take();
    let probe = ff()
        .arg("-i")
        .arg(&file)
        .args(["-map", "0:v", "-map", "0:a", "-f", "null", "-"])
        .output()
        .unwrap();
    assert!(
        probe.status.success(),
        "{}",
        String::from_utf8_lossy(&probe.stderr)
    );
    std::fs::remove_file(file).unwrap();
    let checks = [
        samples.iter().any(|(n, p)| *n == 0 && p.r() > 160),
        samples
            .iter()
            .any(|(n, p)| *n == 1 && p.r() > 60 && p.b() > 60),
        samples.iter().any(|(n, p)| *n == 1 && p.b() > 160),
        samples
            .iter()
            .any(|(n, p)| *n == 2 && p.b() < 35 && p.r() < 35),
        samples.last().is_some_and(|(_, p)| p.r() > 160),
    ];
    assert!(
        checks.iter().all(|ok| *ok),
        "{checks:?}, {} samples",
        samples.len()
    );
}
