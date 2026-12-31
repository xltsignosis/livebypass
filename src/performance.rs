use super::*;
use std::collections::HashMap;
use windows_sys::Win32::{
    Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ},
    },
};

#[derive(Default)]
pub struct Performance {
    fresh: Option<(Instant, u64)>,
    scene_fps: Option<f64>,
    time: Option<Instant>,
    previous: HashMap<u32, u64>,
    cpu: f64,
    memory: u64,
}
fn processes() -> Vec<u32> {
    let own = std::process::id();
    let mut ids = vec![own];
    // Only count this instance and the FFmpeg children it started.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return ids;
        }
        let mut p = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut p);
        while ok != 0 {
            if p.th32ParentProcessID == own {
                let end = p
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(p.szExeFile.len());
                if String::from_utf16_lossy(&p.szExeFile[..end]).eq_ignore_ascii_case("ffmpeg.exe")
                {
                    ids.push(p.th32ProcessID);
                }
            }
            ok = Process32NextW(snap, &mut p);
        }
        CloseHandle(snap);
    }
    ids
}
fn usage(id: u32) -> Option<(u64, u64)> {
    let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    // All handles are local, read-only, and closed even on an exit race.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, id);
        if h.is_null() {
            return None;
        }
        let mut t = [FILETIME::default(); 4];
        let mut m = PROCESS_MEMORY_COUNTERS::default();
        let ok = GetProcessTimes(h, &mut t[0], &mut t[1], &mut t[2], &mut t[3]) != 0
            && K32GetProcessMemoryInfo(h, &mut m, std::mem::size_of_val(&m) as u32) != 0;
        CloseHandle(h);
        ok.then(|| (ticks(t[2]) + ticks(t[3]), m.WorkingSetSize as u64))
    }
}
impl Performance {
    pub fn ui(&mut self, ui: &mut egui::Ui, session: &Session, target: u64) {
        if let Some(mixer) = &session.mixer {
            let rate = mixer.camera_rate.load(Ordering::Relaxed);
            if rate > 0 {
                ui.label(format!("Cámara · {:.1} FPS",rate as f64/10.)).on_hover_text("Imágenes nuevas de la webcam por segundo. El escritorio mantiene su propio ritmo.");
            }
            let count = mixer.fresh.load(Ordering::Relaxed);
            let (start, before) = *self.fresh.get_or_insert((Instant::now(), count));
            if start.elapsed() >= Duration::from_secs(2) {
                self.scene_fps =
                    Some(count.saturating_sub(before) as f64 / start.elapsed().as_secs_f64());
                self.fresh = Some((Instant::now(), count));
            }
            if let Some(fps) = self.scene_fps {
                let slow = fps < target as f64 * 0.9;
                ui.colored_label(if slow{Color32::GOLD}else{GREEN},format!("Escena · {fps:.1} de {target} FPS")).on_hover_text("Fotogramas que llegan del compositor antes de que el motor repita alguno. La cámara puede tener otra velocidad.");
            }
        }
        if self
            .time
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
        {
            let now = Instant::now();
            let mut next = HashMap::new();
            let mut delta = 0;
            self.memory = 0;
            for id in processes() {
                if let Some((cpu, ram)) = usage(id) {
                    self.memory += ram;
                    delta += cpu.saturating_sub(self.previous.get(&id).copied().unwrap_or(cpu));
                    next.insert(id, cpu);
                }
            }
            if let Some(last) = self.time {
                let cores = thread::available_parallelism().map_or(1, |n| n.get());
                self.cpu = (delta as f64
                    / 100000.
                    / now.duration_since(last).as_secs_f64()
                    / cores as f64)
                    .min(100.);
            }
            self.time = Some(now);
            self.previous = next;
        }
        ui.label(format!(
            "CPU {:.1} %   ·   RAM {:.0} MiB",
            self.cpu,
            self.memory as f64 / 1048576.
        ))
        .on_hover_text(
            "Rust Studio y sus procesos FFmpeg. Memoria residente, incluidas páginas compartidas.",
        );
    }
}
#[test]
fn current_process_has_memory() {
    assert!(processes().contains(&std::process::id()));
    assert!(usage(std::process::id()).unwrap().1 > 0);
}
