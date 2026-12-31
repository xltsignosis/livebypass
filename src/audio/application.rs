use super::*;
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::mpsc,
};
use wasapi::{AudioClient, Direction, SampleType, StreamMode, WaveFormat};
use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
use windows_sys::Win32::System::Threading::{
    OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
};

impl Studio {
    pub fn application_audio_ui(&mut self, ui: &mut egui::Ui) {
        let active = self.apps.iter().any(Option::is_some);
        ui.add_enabled(
            !active,
            egui::Checkbox::new(&mut self.desktop, "Audio del escritorio"),
        );
        for (i, slot) in self.apps.iter_mut().enumerate() {
            if let Some(app) = slot {
                let mut remove = false;
                ui.horizontal(|ui| {
                    remove = ui.small_button("Quitar").clicked();
                    ui.add(egui::Label::new(format!("{} · {}", i + 1, app.name())).truncate())
                        .on_hover_text(app.name());
                });
                if remove {
                    *slot = None;
                }
            }
        }
        if let Some(free) = self.apps.iter().position(Option::is_none) {
            egui::ComboBox::from_id_salt("app_audio")
                .width(ui.available_width())
                .selected_text("Añadir audio de aplicación")
                .show_ui(ui, |ui| {
                    let mut seen = std::collections::HashSet::new();
                    for app in source::Source::list().into_iter().skip(1) {
                        if !seen.insert(app.pid)
                            || self.apps.iter().flatten().any(|a| a.pid == app.pid)
                        {
                            continue;
                        }
                        if ui
                            .selectable_label(false, format!("{} · {}", app.pid, app.name()))
                            .clicked()
                        {
                            self.desktop = false;
                            self.apps[free] = Some(app);
                        }
                    }
                    if seen.is_empty() {
                        ui.label("Abre o restaura una ventana.");
                    }
                });
        }
        ui.weak("Hasta 3 aplicaciones con sus procesos hijos. Al añadir una se desactiva el escritorio. Un navegador puede incluir varias pestañas.");
    }
}

pub(super) struct Capture(Arc<AtomicBool>);
impl Drop for Capture {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
impl Capture {
    pub(super) fn start(pid: u32, q: Queue, mix: Arc<Mix>, i: usize) -> Result<Self, &'static str> {
        let guard = Self(Arc::new(true.into()));
        let running = guard.0.clone();
        let (ready, rx) = mpsc::channel();
        thread::spawn(move || {
            if capture(pid, q, &running, ready).is_err() && running.load(Ordering::Acquire) {
                mix.strips[i].lost.store(true, Ordering::Release);
            }
        });
        rx.recv_timeout(Duration::from_secs(3)).map_err(|_|"No se pudo aislar el audio. Revisa la aplicación y la compatibilidad de Windows con WASAPI por proceso.")?;
        Ok(guard)
    }
}

fn capture(
    pid: u32,
    q: Queue,
    running: &AtomicBool,
    ready: mpsc::Sender<()>,
) -> Result<(), Box<dyn std::error::Error>> {
    windows_core::init_mta()?;
    // Keep the process handle open and stop on exit. Never fall back to desktop.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return Err("Proceso inaccesible".into());
    }
    let process = unsafe { OwnedHandle::from_raw_handle(handle) };
    let format = WaveFormat::new(32, 32, SampleType::Float, RATE, 2, None);
    let mut client = AudioClient::new_application_loopback_client(pid, true).join()?;
    client.initialize_client(
        &format,
        Direction::Capture,
        StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: 0,
        },
        None,
    )?;
    let event = client.set_get_eventhandle()?;
    let reader = client.get_audiocaptureclient()?;
    client.start_stream()?;
    ready.send(())?;
    let mut bytes = VecDeque::with_capacity(BLOCK * 8);
    while running.load(Ordering::Acquire) {
        if unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } != WAIT_TIMEOUT {
            return Err("Aplicación cerrada".into());
        }
        let _ = event.wait_for_event(100);
        while running.load(Ordering::Acquire) && reader.get_next_packet_size()?.unwrap_or(0) > 0 {
            reader.read_from_device_to_deque(&mut bytes)?;
            let mut queue = q.lock().unwrap();
            for pair in bytes.make_contiguous().chunks_exact(8) {
                if queue.len() >= RATE / 5 {
                    queue.pop_front();
                }
                queue.push_back([
                    f32::from_le_bytes(pair[..4].try_into()?),
                    f32::from_le_bytes(pair[4..].try_into()?),
                ]);
            }
            bytes.clear();
        }
    }
    client.stop_stream()?;
    Ok(())
}

#[test]
#[ignore = "WASAPI por proceso"]
fn isolated_application() {
    let q = Queue::default();
    let _guard = Capture::start(std::process::id(), q.clone(), Arc::default(), 3).unwrap();
    thread::sleep(Duration::from_millis(450));
    assert!(!q.lock().unwrap().is_empty());
}
