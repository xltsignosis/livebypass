use super::*;
use std::{
    fs::File,
    io::Read,
    os::windows::io::FromRawHandle,
    sync::{atomic::AtomicBool, Mutex},
};
type Handle = *mut std::ffi::c_void;
#[link(name = "kernel32")]
extern "system" {
    fn CreateNamedPipeW(
        name: *const u16,
        open: u32,
        mode: u32,
        max: u32,
        out: u32,
        input: u32,
        timeout: u32,
        security: Handle,
    ) -> Handle;
    fn GetNamedPipeClientProcessId(h: Handle, id: *mut u32) -> i32;
    fn ConnectNamedPipe(h: Handle, overlapped: Handle) -> i32;
    fn SetNamedPipeHandleState(
        h: Handle,
        mode: *const u32,
        max: *const u32,
        timeout: *const u32,
    ) -> i32;
}
static SERIAL: AtomicU64 = AtomicU64::new(0);
// Keep one extra frame to absorb scheduling jitter. On overload recycle the
// oldest pending frame, so the delay never grows with the length of a stream.
#[derive(Default)]
pub struct Frames {
    pending: std::collections::VecDeque<Vec<u8>>,
    spare: Option<Vec<u8>>,
}
impl Frames {
    pub fn push(&mut self, frame: Vec<u8>) -> Option<Vec<u8>> {
        let reuse = if self.pending.len() == 2 {
            self.pending.pop_front()
        } else {
            self.spare.take()
        };
        self.pending.push_back(frame);
        reuse
    }
    pub fn next(&mut self) -> Option<Vec<u8>> {
        self.pending.pop_front()
    }
    pub fn recycle(&mut self, frame: Vec<u8>) {
        self.spare = Some(frame);
    }
}
#[test]
fn bounded_frame_pacing() {
    let mut frames = Frames::default();
    for i in 1..=3 {
        frames.push(vec![i]);
    }
    assert_eq!(frames.next(), Some(vec![2]));
    assert_eq!(frames.next(), Some(vec![3]));
    assert_eq!(frames.next(), None);
}
pub fn encoded_pipe() -> Result<(File, String), &'static str> {
    let name = format!(
        "livebypass-out-{}-{}",
        std::process::id(),
        rand::random::<u64>()
    );
    let wide: Vec<u16> = format!(r"\\.\pipe\{name}")
        .encode_utf16()
        .chain([0])
        .collect();
    // Duplex permits switching to blocking reads after we verify the local encoder PID.
    let handle = unsafe {
        CreateNamedPipeW(
            wide.as_ptr(),
            0x80003,
            0x9,
            1,
            0,
            524288,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle as isize == -1 {
        return Err("No se pudo preparar la salida de vídeo.");
    }
    Ok((
        unsafe { File::from_raw_handle(handle) },
        format!("//./pipe/{name}"),
    ))
}
pub struct Capture {
    pub camera_rate: Arc<AtomicU64>,
    child: Child,
    pub client: std::sync::mpsc::Sender<u32>,
    running: Arc<AtomicBool>,
}
impl Capture {
    pub fn stopped(&self) -> bool {
        !self.running.load(Ordering::Acquire)
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Studio {
    // Read DirectShow on its own clock. The compositor pulls one frame per
    // output tick even when the camera delivers only a few frames a second.
    pub fn webcam(
        &self,
        cmd: &mut Command,
        name: &str,
        monitor: bool,
        dual: bool,
    ) -> Result<Capture, &'static str> {
        let desired = if monitor {
            self.layout(true, dual).width
        } else if dual {
            self.placement
                .pixels(false, self.hd)
                .2
                .max(self.portrait_placement.pixels(true, self.hd).2) as usize
        } else if self.vertical {
            self.portrait_placement.pixels(true, self.hd).2 as usize
        } else {
            self.placement.pixels(false, self.hd).2 as usize
        };
        let width = desired.clamp(160, 1280).div_ceil(32) * 32;
        let height = width * 9 / 16;
        let size = width * height * 3 / 2;
        cmd.args([
            "-thread_queue_size",
            "1",
            "-probesize",
            "32",
            "-analyzeduration",
            "1",
        ]);
        let (mut pipe, client, expected) = pipe_input(cmd, width, height, self.fps())?;
        let mut camera = ff();
        let device = format!("video={name}");
        if cfg!(test) && name == "test:slow" {
            camera.args([
                "-nostdin",
                "-loglevel",
                "error",
                "-re",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1280x720:rate=10",
            ]);
        } else {
            camera.args([
                "-nostdin",
                "-loglevel",
                "error",
                "-filter_threads",
                "2",
                "-rtbufsize",
                "8M",
                "-f",
                "dshow",
            ]);
            // Only request a specific mode when the device advertises it.
            if let Ok(options) = ff()
                .args([
                    "-nostdin",
                    "-list_options",
                    "true",
                    "-f",
                    "dshow",
                    "-i",
                    &device,
                ])
                .output()
            {
                if String::from_utf8_lossy(&options.stderr)
                    .lines()
                    .any(|line| {
                        line.contains("vcodec=mjpeg")
                            && line
                                .split_once("max s=1280x720 fps=")
                                .is_some_and(|(_, rate)| rate.trim() == "30")
                    })
                {
                    camera.args([
                        "-video_size",
                        "1280x720",
                        "-framerate",
                        "30",
                        "-vcodec",
                        "mjpeg",
                    ]);
                }
            }
            camera.args(["-i", &device]);
        }
        let scale=format!("scale={width}:{height}:force_original_aspect_ratio=increase:force_divisible_by=2:flags=bicubic:out_range=tv,crop={width}:{height},format=yuv420p");
        let mut child = camera
            .args([
                "-an",
                "-vf",
                &scale,
                "-fps_mode",
                "passthrough",
                "-threads",
                "1",
                "-flush_packets",
                "1",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stderr(if cfg!(test) {
                Stdio::inherit()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| "No se pudo iniciar la webcam.")?;
        let mut out = child.stdout.take().unwrap();
        let running = Arc::new(AtomicBool::new(true));
        let live = running.clone();
        let slot = Arc::new(Mutex::new((None, None)));
        let reader = slot.clone();
        let camera_rate = Arc::new(AtomicU64::new(0));
        let rate = camera_rate.clone();
        thread::spawn(move || {
            let mut next = vec![0; size];
            let mut start = None;
            let mut frames = 0;
            while live.load(Ordering::Acquire) && out.read_exact(&mut next).is_ok() {
                let now = Instant::now();
                if let Some(previous) = start {
                    frames += 1;
                    let elapsed = now.duration_since(previous).as_secs_f64();
                    if elapsed >= 1. {
                        rate.store(
                            (frames as f64 * 10. / elapsed).round() as u64,
                            Ordering::Relaxed,
                        );
                        start = Some(now);
                        frames = 0;
                    }
                } else {
                    start = Some(now);
                }
                let mut state = reader.lock().unwrap();
                next = state
                    .0
                    .replace(next)
                    .or_else(|| state.1.take())
                    .unwrap_or_else(|| vec![0; size]);
            }
            live.store(false, Ordering::Release);
        });
        let live = running.clone();
        thread::spawn(move || {
            if !connect(&pipe, expected, &live) {
                live.store(false, Ordering::Release);
                return;
            }
            let mut last = Instant::now();
            let mut frame = None;
            while live.load(Ordering::Acquire) && last.elapsed() < Duration::from_secs(4) {
                {
                    let mut state = slot.lock().unwrap();
                    if let Some(fresh) = state.0.take() {
                        state.1 = frame.replace(fresh);
                        last = Instant::now();
                    }
                }
                // The bounded pipe supplies backpressure. Never hold the slot
                // lock while waiting on the video renderer.
                if let Some(bytes) = frame.as_ref() {
                    if pipe.write_all(bytes).is_err() {
                        break;
                    }
                } else {
                    thread::sleep(Duration::from_millis(4));
                }
            }
            live.store(false, Ordering::Release);
        });
        Ok(Capture {
            camera_rate,
            child,
            client,
            running,
        })
    }
    pub fn capture_input(&self, cmd: &mut Command) -> Result<Option<Capture>, &'static str> {
        if self.deck.current().card {
            let [r, g, b] = self.deck.current().color;
            cmd.args([
                "-re",
                "-f",
                "lavfi",
                "-i",
                &format!("color=c=0x{r:02x}{g:02x}{b:02x}:s=320x180:r={}", self.fps()),
            ]);
            return Ok(None);
        }
        let input = self.source.input()?;
        let fps = self.fps();
        if self.source.hwnd == 0 || self.legacy {
            cmd.args([
                "-f",
                "gdigrab",
                "-framerate",
                &fps.to_string(),
                "-i",
                &input,
            ]);
            return Ok(None);
        }
        let (width, height) = self.source.dimensions()?;
        let (mut pipe, client, expected) = pipe_input(cmd, width, height, fps)?;
        let mut child=ff().args(["-loglevel","error","-f","lavfi","-i",
 &format!("gfxcapture=hwnd={}:max_framerate={fps}:resize_mode=scale_aspect,hwdownload,format=bgra",self.source.hwnd),
 "-vf",&format!("scale={width}:{height}:flags=bicubic,format=yuv420p"),
 "-fps_mode","passthrough","-threads","1","-flush_packets","1","-f","rawvideo","pipe:1"])
 .stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped()).spawn().map_err(|_|"No se pudo iniciar la captura gráfica.")?;
        let mut out = child.stdout.take().unwrap();
        let running = Arc::new(AtomicBool::new(true));
        let latest = Arc::new(Mutex::new(Frames::default()));
        let slot = latest.clone();
        let active = running.clone();
        let size = width * height * 3 / 2;
        // Windows Graphics Capture only produces new frames when the window changes.
        thread::spawn(move || {
            let mut next = vec![0u8; size];
            while active.load(Ordering::Acquire) {
                if out.read_exact(&mut next).is_err() {
                    break;
                }
                let reuse = slot.lock().unwrap().push(next);
                next = reuse.unwrap_or_else(|| vec![0; size]);
            }
            active.store(false, Ordering::Release);
        });
        let active = running.clone();
        let source = self.source.clone();

        thread::spawn(move || {
            if !connect(&pipe, expected, &active) {
                return;
            }
            let start = Instant::now();
            let period = Duration::from_secs_f64(1. / fps as f64);
            let mut tick = Instant::now();
            let mut frame = None;
            while active.load(Ordering::Acquire) {
                if source.input().is_err() {
                    break;
                }
                let fresh = latest.lock().unwrap().next();
                if let Some(f) = fresh {
                    if let Some(old) = frame.replace(f) {
                        latest.lock().unwrap().recycle(old);
                    }
                }
                if let Some(bytes) = &frame {
                    if pipe.write_all(bytes).is_err() {
                        break;
                    }
                } else if start.elapsed() > Duration::from_secs(7) {
                    break;
                }
                tick += period;
                if tick.elapsed() > period * 3 {
                    tick = Instant::now();
                }
                thread::sleep(tick.saturating_duration_since(Instant::now()));
            }
        });
        Ok(Some(Capture {
            camera_rate: Default::default(),
            child,
            running,
            client,
        }))
    }
}

use std::sync::mpsc::{Receiver, Sender};
pub fn pipe_input(
    cmd: &mut Command,
    width: usize,
    height: usize,
    fps: u64,
) -> Result<(File, Sender<u32>, Receiver<u32>), &'static str> {
    let name = format!(
        r"\\.\pipe\livebypass-{}-{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    );
    let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
    let null = std::ptr::null_mut();
    // Outbound, first instance only, reject remote clients, poll until FFmpeg connects.
    let handle = unsafe { CreateNamedPipeW(wide.as_ptr(), 0x80002, 0x9, 1, 262144, 0, 0, null) };
    if handle as isize == -1 {
        return Err("No se pudo preparar la captura de ventana.");
    }
    let pipe = unsafe { File::from_raw_handle(handle) };

    cmd.args([
        "-f",
        "rawvideo",
        "-pixel_format",
        "yuv420p",
        "-video_size",
        &format!("{width}x{height}"),
        "-framerate",
        &fps.to_string(),
        "-i",
        &name,
    ]);

    let (client, expected) = std::sync::mpsc::channel();
    Ok((pipe, client, expected))
}
pub fn connect(pipe: &File, expected: Receiver<u32>, active: &AtomicBool) -> bool {
    use std::os::windows::io::AsRawHandle;
    let h = pipe.as_raw_handle();
    let start = Instant::now();
    loop {
        if unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) } != 0
            || std::io::Error::last_os_error().raw_os_error() == Some(535)
        {
            break;
        }
        if start.elapsed() > Duration::from_secs(10) || !active.load(Ordering::Acquire) {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let mut pid = 0;
    if unsafe { GetNamedPipeClientProcessId(h, &mut pid) } == 0
        || expected.recv_timeout(Duration::from_secs(5)) != Ok(pid)
    {
        return false;
    }
    if unsafe { SetNamedPipeHandleState(h, &0, std::ptr::null(), std::ptr::null()) } == 0 {
        return false;
    }

    true
}
