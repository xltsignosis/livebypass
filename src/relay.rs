use super::*;
use std::{
    io::{Read, Result as IoResult},
    sync::{atomic::AtomicBool, mpsc, Mutex},
};

// FLV sequence headers are required again whenever a publisher joins mid-session.
#[derive(Clone)]
struct Packet {
    bytes: Arc<[u8]>,
    video: bool,
    key: bool,
    time: u32,
}
fn read_tag(input: &mut impl Read) -> IoResult<Packet> {
    let mut head = [0u8; 11];
    input.read_exact(&mut head)?;
    let len = u32::from_be_bytes([0, head[1], head[2], head[3]]) as usize;
    if len > 8 * 1024 * 1024 || len < 2 {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; len + 15];
    bytes[..11].copy_from_slice(&head);
    input.read_exact(&mut bytes[11..])?;
    Ok(Packet {
        video: head[0] == 9,
        key: head[0] == 9 && bytes[11] >> 4 == 1 && bytes[12] == 1,
        time: u32::from_be_bytes([head[7], head[4], head[5], head[6]]),
        bytes: bytes.into(),
    })
}

#[derive(Default)]
struct Bus {
    headers: [Option<Arc<[u8]>>; 2],
    sinks: Vec<Sink>,
}
struct Sink {
    tx: mpsc::SyncSender<Packet>,
    stats: Arc<Stats>,
    waiting: bool,
}
#[derive(Default)]
struct Stats {
    frames: AtomicU64,
    issue: Mutex<Option<&'static str>>,
    sent: AtomicU64,
    overflow: AtomicBool,
    progress: AtomicU64,
    pending: AtomicU64,
    queued_video: AtomicU64,
}
impl Bus {
    fn forward(&mut self, p: Packet) {
        if !matches!(p.bytes[0], 8 | 9) {
            return;
        }
        if p.bytes[12] == 0 {
            self.headers[p.video as usize] = Some(p.bytes);
            return;
        }
        self.sinks.retain_mut(|s| {
            if s.waiting {
                if !p.key || self.headers.iter().any(Option::is_none) {
                    return true;
                }
                for h in self.headers.iter().flatten() {
                    if s.tx
                        .try_send(Packet {
                            bytes: h.clone(),
                            video: false,
                            key: false,
                            time: 0,
                        })
                        .is_err()
                    {
                        return false;
                    }
                }
                s.waiting = false;
            }
            s.stats
                .pending
                .fetch_add(p.bytes.len() as u64, Ordering::Relaxed);
            if p.video {
                s.stats.queued_video.fetch_add(1, Ordering::Relaxed);
            }
            match s.tx.try_send(p.clone()) {
                Ok(()) => true,
                Err(mpsc::TrySendError::Disconnected(_)) => false,
                Err(mpsc::TrySendError::Full(_)) => {
                    s.stats.overflow.store(true, Ordering::Release);
                    false
                }
            }
        });
    }
}
type Shared = Arc<Mutex<Bus>>;
fn ingest(mut pipe: std::fs::File, bus: Shared) -> IoResult<()> {
    let mut header = [0; 13];
    pipe.read_exact(&mut header)?;
    if &header[..3] != b"FLV" {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    loop {
        let packet = read_tag(&mut pipe)?;
        bus.lock().unwrap().forward(packet);
    }
}

#[derive(Default, Clone)]
struct Report {
    fps: f64,
    issue: Option<&'static str>,
    state: String,
    kbps: u64,
    target: u32,
    dropped: u64,
    online: bool,
    retries: u32,
}
struct Link {
    running: Arc<AtomicBool>,
    report: Arc<Mutex<Report>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Drop for Link {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
fn backoff(n: u32) -> u64 {
    [1, 2, 4, 8, 10][n.min(4) as usize]
}
#[derive(Clone)]
struct Policy {
    ceiling: u32,
    fps: u64,
    adaptive: bool,
}
impl Policy {
    fn lower(&self, target: u32) -> u32 {
        if self.adaptive {
            (target * 7 / 10).max(self.ceiling / 3)
        } else {
            target
        }
    }
    fn raise(&self, target: u32) -> u32 {
        (target + self.ceiling / 5).min(self.ceiling)
    }
}
enum End {
    Offline,
    Congested,
    Recover,
    Stop,
}

fn publish(
    url: &str,
    bus: &Shared,
    policy: &Policy,
    target: u32,
    run: &AtomicBool,
    report: &Mutex<Report>,
    log: &diagnostics::Log,
    name: &'static str,
) -> End {
    let mut cmd = ff();
    cmd.args([
        "-nostdin",
        "-loglevel",
        "error",
        "-progress",
        "pipe:2",
        "-stats_period",
        "0.5",
        "-probesize",
        "32768",
        "-analyzeduration",
        "150000",
        "-threads",
        "1",
        "-f",
        "flv",
        "-i",
        "pipe:0",
        "-map",
        "0:v:0",
        "-map",
        "0:a:0",
        "-c:a",
        "copy",
    ]);
    if target == policy.ceiling {
        cmd.args(["-c:v", "copy"]);
    } else {
        let rate = format!("{target}k");
        cmd.args([
            "-c:v",
            "libx264",
            "-preset",
            if policy.fps >= 48 {
                "ultrafast"
            } else {
                "veryfast"
            },
            "-tune",
            "zerolatency",
            "-threads",
            "4",
            "-b:v",
            &rate,
            "-maxrate",
            &rate,
            "-bufsize",
            &rate,
            "-g",
            &(policy.fps * 2).to_string(),
        ]);
    }
    let Ok(mut child) = cmd
        .args([
            "-rw_timeout",
            "6000000",
            "-flvflags",
            "no_duration_filesize",
            "-f",
            "flv",
            url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return End::Offline;
    };
    let mut input = child.stdin.take().unwrap();
    let errors = child.stderr.take().unwrap();
    let stats = Arc::new(Stats::default());
    let (tx, rx) = mpsc::sync_channel::<Packet>(160);
    bus.lock().unwrap().sinks.push(Sink {
        tx,
        waiting: true,
        stats: stats.clone(),
    });
    let counters = stats.clone();
    let progress = thread::spawn(move || {
        for line in BufReader::new(errors).lines().map_while(Result::ok) {
            if line.starts_with('[') || line.starts_with("Error") {
                if let Some(msg) = diagnostics::classify(&line) {
                    counters.issue.lock().unwrap().get_or_insert(msg);
                }
            }
            if let Some(bytes) = line
                .strip_prefix("total_size=")
                .and_then(|v| v.trim().parse::<u64>().ok())
            {
                counters.sent.store(bytes, Ordering::Relaxed);
            }
            if let Some(n) = line
                .strip_prefix("frame=")
                .and_then(|v| v.trim().parse().ok())
            {
                counters.frames.store(n, Ordering::Relaxed);
            }
            if line.starts_with("out_time_us=") {
                counters.progress.fetch_add(1, Ordering::Relaxed);
            }
        }
    });
    let counters = stats.clone();
    let writer = thread::spawn(move || -> IoResult<()> {
        input.write_all(b"FLV\x01\x05\x00\x00\x00\x09\x00\x00\x00\x00")?;
        let mut base = None;
        while let Ok(p) = rx.recv() {
            let start = if p.key {
                *base.get_or_insert(p.time)
            } else {
                base.unwrap_or(0)
            };
            let t = p.time.wrapping_sub(start).to_be_bytes();
            let mut head = [0; 11];
            head.copy_from_slice(&p.bytes[..11]);
            head[4..8].copy_from_slice(&[t[1], t[2], t[3], t[0]]);
            input.write_all(&head)?;
            input.write_all(&p.bytes[11..])?;
            if p.video {
                counters.queued_video.fetch_sub(1, Ordering::Relaxed);
            }
            if p.bytes[12] != 0 {
                counters
                    .pending
                    .fetch_sub(p.bytes.len() as u64, Ordering::Relaxed);
            }
        }
        Ok(())
    });
    let mut last = Instant::now();
    let mut sample = last;
    let mut healthy = last;
    let mut prev = 0;
    let mut bytes = 0;
    let mut frames = 0;
    let end = loop {
        if !run.load(Ordering::Acquire) {
            break End::Stop;
        }
        let progress = stats.progress.load(Ordering::Relaxed);
        if progress != prev {
            if prev == 0 {
                sample = Instant::now();
                frames = stats.frames.load(Ordering::Relaxed);
                bytes = stats.sent.load(Ordering::Relaxed);
                healthy = Instant::now();
                log.add(name, "Envío activo");
            }
            prev = progress;
            last = Instant::now();
            let mut r = report.lock().unwrap();
            r.online = true;
            r.issue = None;
            r.state = "Enviando".into();
            if sample.elapsed() >= Duration::from_secs(1) {
                let current = stats.frames.load(Ordering::Relaxed);
                r.fps = current.saturating_sub(frames) as f64 / sample.elapsed().as_secs_f64();
                frames = current;
                let total = stats.sent.load(Ordering::Relaxed);
                r.kbps = (total.saturating_sub(bytes) as f64 * 0.008
                    / sample.elapsed().as_secs_f64()) as u64;
                sample = last;
                bytes = total;
            }
        }
        if stats.overflow.load(Ordering::Acquire)
            || stats.pending.load(Ordering::Relaxed) > 4 * 1024 * 1024
        {
            break if prev > 0 {
                End::Congested
            } else {
                End::Offline
            };
        }
        if child.try_wait().ok().flatten().is_some() || writer.is_finished() {
            break End::Offline;
        }
        if prev == 0 && last.elapsed().as_secs() >= 12 {
            break End::Offline;
        }
        if prev != 0 && last.elapsed().as_secs() >= 4 {
            break End::Congested;
        }
        if prev > 0 && target < policy.ceiling && healthy.elapsed().as_secs() >= 90 {
            break End::Recover;
        }
        thread::sleep(Duration::from_millis(70));
    };
    bus.lock()
        .unwrap()
        .sinks
        .retain(|s| !Arc::ptr_eq(&s.stats, &stats));
    if matches!(end, End::Stop | End::Recover) {
        for _ in 0..10 {
            if child.try_wait().ok().flatten().is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = writer.join();
    let _ = progress.join();
    let mut r = report.lock().unwrap();
    r.online = false;
    r.issue = *stats.issue.lock().unwrap();
    r.kbps = 0;
    r.fps = 0.;
    r.dropped += stats.queued_video.load(Ordering::Relaxed);
    end
}

impl Link {
    fn start(
        bus: Shared,
        url: String,
        policy: Policy,
        log: diagnostics::Log,
        name: &'static str,
    ) -> Self {
        let running = Arc::new(AtomicBool::new(true));
        let report = Arc::new(Mutex::new(Report::default()));
        let run = running.clone();
        let state = report.clone();
        let worker = thread::spawn(move || {
            let mut target = policy.ceiling;
            let mut failures = 0;
            while run.load(Ordering::Acquire) {
                {
                    let mut r = state.lock().unwrap();
                    r.state = "Conectando…".into();
                    r.target = target;
                }
                let start = Instant::now();
                log.add(name, "Conectando");
                let reason = publish(&url, &bus, &policy, target, &run, &state, &log, name);
                if start.elapsed().as_secs() >= 20 {
                    failures = 0;
                }
                match reason {
                    End::Stop => break,
                    End::Recover => {
                        log.add(name, "Conexión estable. Recuperando calidad.");
                        target = policy.raise(target);
                        continue;
                    }
                    End::Congested => {
                        log.add(name, "Envío congestionado. Reconectando.");
                        target = policy.lower(target)
                    }
                    End::Offline => {
                        log.add(
                            name,
                            state
                                .lock()
                                .unwrap()
                                .issue
                                .unwrap_or("Sin conexión. Comprueba servidor, clave y red."),
                        );
                    }
                }
                let seconds = backoff(failures);
                failures += 1;
                state.lock().unwrap().retries += 1;
                for n in (1..=seconds).rev() {
                    state.lock().unwrap().state = format!("Reintento en {n} s");
                    for _ in 0..10 {
                        if !run.load(Ordering::Acquire) {
                            return;
                        }
                        thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        });
        Self {
            running,
            report,
            worker: Some(worker),
        }
    }
}

pub struct Relay {
    log: diagnostics::Log,
    buses: Vec<Shared>,
    links: [Option<Link>; 4],
    policy: Policy,
    clients: Vec<mpsc::Sender<u32>>,
    active: Arc<AtomicBool>,
    pub output: String,
    confirm: Option<usize>,
    error: Option<&'static str>,
}
impl Drop for Relay {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        for link in self.links.iter().flatten() {
            link.running.store(false, Ordering::Release);
        }
    }
}
impl Relay {
    pub fn new(app: &Studio, file: Option<&str>) -> Result<Self, &'static str> {
        app.routes.url()?;
        let mut relay = Self {
            log: app.log.clone(),
            buses: Vec::new(),
            links: Default::default(),
            clients: vec![],
            active: Arc::new(AtomicBool::new(true)),
            output: String::new(),
            policy: Policy {
                ceiling: app.bitrate(),
                adaptive: !app.fixed_rate,
                fps: app.fps(),
            },
            confirm: None,
            error: None,
        };
        let mut outputs = Vec::new();
        for i in 0..=usize::from(app.routes.dual) {
            let (pipe, name) = capture::encoded_pipe()?;
            let (tx, rx) = mpsc::channel();
            let active = relay.active.clone();
            let bus = Shared::default();
            relay.buses.push(bus.clone());
            relay.clients.push(tx);
            thread::spawn(move || {
                if capture::connect(&pipe, rx, &active) {
                    let _ = ingest(pipe, bus);
                }
            });
            let select = if app.routes.dual {
                format!(":select={i},2")
            } else {
                String::new()
            };
            outputs.push(format!(
                "[f=flv:flvflags=no_duration_filesize:flush_packets=1{select}]{name}"
            ));
        }
        if let Some(f) = file {
            outputs.push(recording::tee(f, app.routes.dual, app.record_portrait)?);
        }
        relay.output = outputs.join("|");
        Ok(relay)
    }
    pub fn start(&mut self, pid: u32, routes: &destinations::Destinations) {
        for tx in &self.clients {
            let _ = tx.send(pid);
        }
        for i in 0..4 {
            if routes.active(i) {
                self.enable(i, routes);
            }
        }
    }
    fn enable(&mut self, i: usize, routes: &destinations::Destinations) {
        if let Ok(url) = routes.address(i) {
            self.links[i] = Some(Link::start(
                self.buses[routes.track(i)].clone(),
                url,
                self.policy.clone(),
                self.log.clone(),
                SERVICES[i],
            ));
        }
    }
    pub fn online(&self) -> bool {
        self.links
            .iter()
            .flatten()
            .any(|l| l.report.lock().unwrap().online)
    }
    pub fn ui(&mut self, ui: &mut egui::Ui, routes: &mut destinations::Destinations) {
        let mut total = 0;
        let mut dropped = 0;
        for (i, name) in SERVICES.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.strong(*name);
                if let Some(link) = &self.links[i] {
                    let r = link.report.lock().unwrap().clone();
                    total += r.kbps;
                    dropped += r.dropped;
                    ui.colored_label(if r.online { GREEN } else { Color32::GOLD }, &r.state)
                        .on_hover_text(format!(
                            "Objetivo de vídeo {} kbps · {} reintentos · {} pérdidas de cola",
                            r.target, r.retries, r.dropped
                        ));
                    if r.online {
                        ui.label(format!("{} kbps", r.kbps));
                        if r.kbps>0 {
                            ui.colored_label(if r.fps < self.policy.fps as f64*0.85 {Color32::GOLD}else{GREEN},format!("{:.0} FPS",r.fps)).on_hover_text("Ritmo de salida local de FFmpeg. Comprueba la recepción en la plataforma.");
                        }
                    } else if let Some(issue) = r.issue {
                        ui.colored_label(Color32::GOLD, issue);
                    }
                    if r.target > 0 && r.target < self.policy.ceiling {
                        ui.colored_label(Color32::GOLD, format!("Adaptado · {} kbps", r.target));
                    }
                    if self.confirm == Some(i) {
                        if ui.button("Confirmar pausa").clicked() {
                            self.log.add(SERVICES[i], "Envío pausado");
                            self.links[i] = None;
                            let _ = routes.toggle(i, false);
                            self.confirm = None;
                        }
                        if ui.button("Cancelar").clicked() {
                            self.confirm = None;
                        }
                    } else if ui.small_button("Pausar").clicked() {
                        self.confirm = Some(i);
                    }
                } else if routes.address(i).is_ok() {
                    if ui.small_button("Activar").clicked() {
                        self.error = routes.toggle(i, true).err();
                        if self.error.is_none() {
                            self.enable(i, routes);
                        }
                    }
                } else {
                    ui.weak("Sin configurar");
                }
            });
            if self.links[i].is_none() {
                routes.standby_ui(ui, i);
            }
        }
        if let Some(e) = self.error {
            ui.colored_label(Color32::GOLD, e);
        }
        ui.label(format!(
            "Salida {:.2} Mbps · Descartes de cola {dropped}",
            total as f64 / 1000.
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn congestion_and_retry_limits() {
        let mut p = Policy {
            ceiling: 6000,
            fps: 60,
            adaptive: true,
        };
        assert_eq!(
            (0..7).map(backoff).collect::<Vec<_>>(),
            [1, 2, 4, 8, 10, 10, 10]
        );
        let mut t = p.ceiling;
        for _ in 0..12 {
            t = p.lower(t);
        }
        assert_eq!(t, 2000);
        for _ in 0..12 {
            t = p.raise(t);
        }
        assert_eq!(t, 6000);
        p.adaptive = false;
        assert_eq!(p.lower(t), 6000);
    }
    #[test]
    fn stalled_queue_cannot_block_another_sink() {
        let mut bus = Bus::default();
        let (tx, slow) = mpsc::sync_channel(1);
        let stats = Arc::new(Stats::default());
        bus.sinks.push(Sink {
            tx,
            stats: stats.clone(),
            waiting: false,
        });
        let (tx, fast) = mpsc::sync_channel(3);
        bus.sinks.push(Sink {
            tx,
            stats: Default::default(),
            waiting: false,
        });
        for i in 0..3 {
            bus.forward(Packet {
                bytes: vec![9; 20].into(),
                video: true,
                key: false,
                time: i,
            });
        }
        assert!(stats.overflow.load(Ordering::Acquire));
        assert_eq!(slow.try_iter().count(), 1);
        assert_eq!(fast.try_iter().count(), 3);
    }
    struct Receiver(Child);
    impl Drop for Receiver {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn listen(url: &str) -> Receiver {
        Receiver(
            ff().args([
                "-loglevel",
                "error",
                "-listen",
                "1",
                "-i",
                url,
                "-map",
                "0:v",
                "-map",
                "0:a",
                "-c",
                "copy",
                "-f",
                "null",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
        )
    }
    fn wait(mut ready: impl FnMut() -> bool) {
        for _ in 0..180 {
            if ready() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("Timeout waiting for relay");
    }
    #[test]
    #[ignore = "Desktop + moving camera at 1080p60 to a local RTMP discard sink"]
    fn live_cadence() {
        check_live_cadence(true, 1);
    }
    #[test]
    #[ignore = "Comparación local sin cámara y con webcam física seleccionada explícitamente"]
    fn live_webcam() {
        if std::env::var_os("LIVEBYPASS_TEST_CAMERA").is_none() {
            return;
        }
        check_live_cadence(true, 0);
        check_live_cadence(true, 2);
    }
    #[test]
    #[ignore = "Webcam sintética a 10 FPS con escritorio y salida RTMP a 60 FPS"]
    fn slow_webcam() {
        check_live_cadence(true, 3);
    }
    #[test]
    #[ignore = "1080p60 local con x264"]
    fn live_cadence_cpu() {
        check_live_cadence(false, 1);
    }
    fn check_live_cadence(nvenc: bool, camera: usize) {
        let mut app = Studio {
            routes: destinations::Destinations::test_routes(1),
            camera,
            cameras: vec![
                "Off".into(),
                "Demo".into(),
                std::env::var("LIVEBYPASS_TEST_CAMERA").unwrap_or_default(),
                "test:slow".into(),
            ],
            fps_index: 6,
            hd: true,
            nvenc,
            desktop: true,
            ..Default::default()
        };
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        app.routes
            .local_test_server(0, &format!("rtmp://127.0.0.1:{port}/live"));
        let mut receiver = Receiver(
            ff().args([
                "-loglevel",
                "error",
                "-listen",
                "1",
                "-probesize",
                "32768",
                "-analyzeduration",
                "100000",
                "-i",
                &app.routes.address(0).unwrap(),
                "-map",
                "0:v",
                "-c",
                "copy",
                "-flush_packets",
                "1",
                "-f",
                "framecrc",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
        );
        let stream = receiver.0.stdout.take().unwrap();
        let count = Arc::new(AtomicU64::new(0));
        let packets = count.clone();
        thread::spawn(move || {
            for l in BufReader::new(stream).lines().map_while(Result::ok) {
                if l.starts_with('0') {
                    packets.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
        thread::sleep(Duration::from_millis(400));
        let s = app.start(Mode::Live).unwrap();
        wait(|| count.load(Ordering::Relaxed) > 60);
        let sample = || {
            [&*s.mixer.as_ref().unwrap().fresh, &s.image.frames, &*count]
                .map(|v| v.load(Ordering::Relaxed))
        };
        let start = Instant::now();
        let before = sample();
        thread::sleep(Duration::from_secs(6));
        let after = sample();
        let fps: [f64; 3] =
            std::array::from_fn(|i| (after[i] - before[i]) as f64 / start.elapsed().as_secs_f64());
        eprintln!("Cámara {camera}. FPS fuente, vista, receptor RTMP: {fps:.1?}");
        assert_eq!(s.mixer.as_ref().unwrap().status(), None);
        if camera >= 2 {
            let rate = s
                .mixer
                .as_ref()
                .unwrap()
                .camera_rate
                .load(Ordering::Relaxed);
            eprintln!("Webcam medida: {:.1} FPS", rate as f64 / 10.);
            assert!(rate > 0);
            if camera == 3 {
                assert!((80..=120).contains(&rate));
            }
        }
        let reported = s.relay.as_ref().unwrap().links[0]
            .as_ref()
            .unwrap()
            .report
            .lock()
            .unwrap()
            .fps;
        eprintln!("FPS indicados por el emisor: {reported:.1}");
        assert!(reported > 45.);
        assert!(fps[2] > 54. && fps[0] > 45.);
    }
    #[test]
    #[ignore = "Two local RTMP receivers with synthetic video"]
    fn join_disconnect_and_adapt() {
        let mut app = Studio {
            routes: destinations::Destinations::test_routes(2),
            ..Default::default()
        };
        app.deck.list[0].card = true;
        app.camera = 1;
        for i in 0..2 {
            let port = std::net::TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap()
                .port();
            app.routes
                .local_test_server(i, &format!("rtmp://127.0.0.1:{port}/live"));
        }
        let _a = listen(&app.routes.address(0).unwrap());
        let url = app.routes.address(1).unwrap();
        app.routes.toggle(1, false).unwrap();
        thread::sleep(Duration::from_millis(500));
        let mut s = app.start(Mode::Live).unwrap();
        let pid = s.child.id();
        let relay = s.relay.as_mut().unwrap();
        let first = relay.links[0].as_ref().unwrap().report.clone();
        wait(|| first.lock().unwrap().kbps > 0);
        let mut second = listen(&url);
        app.routes.toggle(1, true).unwrap();
        relay.enable(1, &app.routes);
        let report = relay.links[1].as_ref().unwrap().report.clone();
        wait(|| report.lock().unwrap().online);
        drop(second);
        wait(|| report.lock().unwrap().retries >= 1);
        second = listen(&url);
        wait(|| report.lock().unwrap().online);
        let retries = report.lock().unwrap().retries;
        // Inject the same backpressure event as a full sender queue.
        relay.buses[0]
            .lock()
            .unwrap()
            .sinks
            .last()
            .unwrap()
            .stats
            .overflow
            .store(true, Ordering::Release);
        wait(|| report.lock().unwrap().retries > retries);
        drop(second);
        let _second = listen(&url);
        wait(|| report.lock().unwrap().online);
        assert!(report.lock().unwrap().target < app.bitrate());
        relay.links[1] = None;
        app.routes.toggle(1, false).unwrap();
        assert_eq!(first.lock().unwrap().retries, 0);
        assert!(first.lock().unwrap().online);
        assert_eq!(s.child.id(), pid);
        assert!(s.child.try_wait().unwrap().is_none());
    }
}
