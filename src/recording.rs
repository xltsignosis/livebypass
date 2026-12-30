use super::*;
use std::{io::Read, path::PathBuf};

// Write the initial timestamps after the AAC encoder delay is known.
pub const FLAGS: &str = "+frag_keyframe+delay_moov+default_base_moof";

#[derive(Default)]
pub struct Space {
    checked: Option<Instant>,
    free: Option<u64>,
}

fn available_bytes() -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            directory: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let exe = std::env::current_exe().ok()?;
    let dir: Vec<u16> = exe.parent()?.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // The directory is null-terminated and both optional output pointers may be null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            dir.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}

impl Space {
    pub fn show(&mut self, ui: &mut egui::Ui, rate: Option<u32>) {
        if self
            .checked
            .is_none_or(|last| last.elapsed() >= Duration::from_secs(5))
        {
            self.free = available_bytes();
            self.checked = Some(Instant::now());
        }
        let Some(bytes) = self.free else { return };
        let mut info = format!("{:.1} GB disponibles", bytes as f64 / 1e9);
        if let Some(rate) = rate {
            let mins = bytes / (rate as u64 * 1000 / 8 * 60);
            info.push_str(&format!(" · {} h {:02} min aprox.", mins / 60, mins % 60));
        }
        if bytes < 2 * 1024 * 1024 * 1024 {
            ui.colored_label(Color32::GOLD, format!("Poco espacio · {info}"));
        } else {
            ui.weak(info);
        }
    }
}

pub fn name(live: bool) -> String {
    let kind = if live { "Directo" } else { "Grabacion" };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("{kind}-{stamp}-{:08x}.mp4", rand::random::<u32>())
}

pub fn path(name: &str) -> Result<PathBuf, &'static str> {
    std::env::current_exe()
        .map(|exe| exe.with_file_name(name))
        .map_err(|_| "No se encontró la carpeta de grabaciones.")
}

pub fn tee(name: &str, dual: bool, portrait: bool) -> Result<String, &'static str> {
    let selection = match (dual, portrait) {
        (false, _) => "",
        (true, true) => ":select=1,2",
        (true, false) => ":select=0,2",
    };
    let file = path(name)?
        .to_string_lossy()
        .replace('\\', "/")
        .replace('\'', r"\'");
    // The tee and dictionary parsers each remove one escaping layer.
    // Never apply network reconnection to a file: reopening it would truncate the copy.
    Ok(format!(
        r"[f=mp4:movflags={FLAGS}:flush_packets=1:onfail=ignore:use_fifo=1:fifo_options=queue_size=180\\:drop_pkts_on_overflow=1\\:restart_with_keyframe=1{selection}]{file}"
    ))
}

pub fn failed_output(line: &str) -> Option<u32> {
    let index = line
        .split_once("Slave muxer #")?
        .1
        .split_whitespace()
        .next()?
        .parse::<u32>()
        .ok()?;
    (index <= 4 && line.contains("failed")).then_some(index)
}

pub fn has_fragment(name: &str) -> bool {
    let Some(file) = path(name).ok().and_then(|p| std::fs::File::open(p).ok()) else {
        return false;
    };
    let mut bytes = Vec::new();
    file.take(64 * 1024).read_to_end(&mut bytes).is_ok()
        && bytes.windows(4).any(|tag| tag == b"moof")
}

impl Session {
    pub fn check_file(&mut self) {
        let Some(name) = &self.file else { return };
        if self
            .checked_file
            .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        self.checked_file = Some(Instant::now());
        self.recording_bytes = path(name)
            .ok()
            .and_then(|p| p.metadata().ok())
            .map_or(0, |m| m.len());
    }
    pub fn copy_failed(&self) -> bool {
        self.live
            && self.file.is_some()
            && self.failed.load(Ordering::Relaxed) & (1 << (1 + usize::from(self.dual))) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn probe(name: &str, resolution: &str) {
        let file = path(name).unwrap();
        let output = ff()
            .arg("-i")
            .arg(&file)
            .args(["-map", "0:v", "-map", "0:a", "-f", "null", "-"])
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success()
                && log.contains(resolution)
                && log.contains("Audio: aac")
                && log.contains("Video: h264"),
            "{log}"
        );
        std::fs::remove_file(file).unwrap();
    }
    #[test]
    #[ignore = "Synthetic video and bundled FFmpeg"]
    fn interrupted_recording() {
        let mut app = Studio::default();
        app.deck.list[0].card = true;
        let mut s = app.start(Mode::Record).unwrap();
        let name = s.file.clone().unwrap();
        for _ in 0..100 {
            if has_fragment(&name) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert!(has_fragment(&name));
        s.child.kill().unwrap();
        drop(s);
        probe(&name, "1280x720");
    }
    #[test]
    #[ignore = "Synthetic video to local RTMP receivers only"]
    fn simultaneous_mp4() {
        for dual in [false, true] {
            let count = if dual { 3 } else { 1 };
            let mut app = Studio {
                record_live: true,
                record_portrait: dual,
                routes: destinations::Destinations::test_routes(count),
                ..Default::default()
            };
            app.routes.dual = dual;
            app.deck.list[0].card = true;
            let mut listeners = Vec::new();
            for i in 0..count {
                let port = std::net::TcpListener::bind("127.0.0.1:0")
                    .unwrap()
                    .local_addr()
                    .unwrap()
                    .port();
                let server = format!("rtmp://127.0.0.1:{port}/live");
                app.routes.local_test_server(i, &server);
                listeners.push(
                    ff().args([
                        "-loglevel",
                        "info",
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
                    .unwrap(),
                );
            }
            thread::sleep(Duration::from_millis(600));
            let s = app.start(Mode::Live).unwrap();
            let name = s.file.clone().unwrap();
            thread::sleep(Duration::from_secs(2));
            let before = s.frames.load(Ordering::Relaxed);
            s.image.pause(true);
            thread::sleep(Duration::from_secs(2));
            let after = s.frames.load(Ordering::Relaxed);
            let hidden = s.image.lock().unwrap().is_none();
            s.image.pause(false);
            thread::sleep(Duration::from_secs(1));
            let visible = s.image.lock().unwrap().is_some();
            let failures = s.failed.clone();
            drop(s);
            thread::sleep(Duration::from_millis(600));
            for (i, mut listener) in listeners.into_iter().enumerate() {
                if listener.try_wait().unwrap().is_none() {
                    let _ = listener.kill();
                }
                let output = listener.wait_with_output().unwrap();
                let log = String::from_utf8_lossy(&output.stderr);
                assert!(
                    log.contains(if i == 2 { "720x1280" } else { "1280x720" })
                        && log.contains("Audio: aac"),
                    "{log}"
                );
            }
            assert_eq!(failures.load(Ordering::Relaxed), 0);
            assert!(
                hidden && visible && after > before + 10,
                "{hidden} {visible} {before} {after}"
            );
            assert!(has_fragment(&name));
            probe(&name, if dual { "720x1280" } else { "1280x720" });
        }
    }
    #[test]
    fn backup_routing() {
        let mut routes = destinations::Destinations::test_routes(1);
        let single = routes.output(Some("file.mp4"), false).unwrap();
        assert!(single.contains("[f=flv:onfail=ignore]") && single.contains("|[f=mp4:"));
        assert_eq!(single.matches("file.mp4").count(), 1);
        routes = destinations::Destinations::test_routes(4);
        routes.dual = true;
        for (tall, selection) in [(true, ":select=1,2]"), (false, ":select=0,2]")] {
            let all = routes.output(Some("file.mp4"), tall).unwrap();
            assert_eq!(all.split('|').count(), 5);
            assert!(all.rsplit('|').next().unwrap().contains(selection));
        }
        assert_eq!(failed_output("Slave muxer #4 failed: disk full"), Some(4));
        assert_eq!(failed_output("Slave muxer #5 failed"), None);
    }
}
