use super::*;
use std::{path::PathBuf, ptr::null_mut, sync::mpsc};
use windows_sys::Win32::UI::{
    Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT},
    WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY},
};
const MODES: [(u32, &str); 4] = [
    (3, "Ctrl + Alt"),
    (6, "Ctrl + Shift"),
    (5, "Alt + Shift"),
    (7, "Ctrl + Alt + Shift"),
];
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Bindings {
    enabled: bool,
    mods: u32,
    keys: [u8; 10],
}
impl Default for Bindings {
    fn default() -> Self {
        Self {
            enabled: false,
            mods: 3,
            keys: *b"123456789M",
        }
    }
}
impl Bindings {
    fn valid(&self) -> bool {
        MODES.iter().any(|m| m.0 == self.mods)
            && self.keys.iter().enumerate().all(|(i, k)| {
                *k == 0
                    || ((k.is_ascii_uppercase() || k.is_ascii_digit())
                        && !self.keys[..i].contains(k))
            })
    }
}
fn path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("LiveBypass")
            .join("atajos.json"),
    )
}
struct Listener {
    end: mpsc::Sender<()>,
    events: mpsc::Receiver<usize>,
    worker: Option<thread::JoinHandle<()>>,
    unavailable: Vec<usize>,
}
impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.end.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Listener {
    fn start(b: Bindings, ctx: egui::Context) -> Self {
        let (end, stop) = mpsc::channel();
        let (send, events) = mpsc::sync_channel(16);
        let (ready, result) = mpsc::channel();
        // Register and receive WM_HOTKEY on the same thread, independent of window focus.
        let worker = thread::spawn(move || unsafe {
            let mut registered = Vec::new();
            let mut busy = Vec::new();
            for (i, key) in b.keys.into_iter().enumerate() {
                if key == 0 {
                    continue;
                }
                if RegisterHotKey(null_mut(), i as i32 + 1, b.mods | MOD_NOREPEAT, key as u32) != 0
                {
                    registered.push(i);
                } else {
                    busy.push(i);
                }
            }
            let _ = ready.send(busy);
            let mut msg = MSG::default();
            while matches!(
                stop.recv_timeout(Duration::from_millis(35)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                while PeekMessageW(&mut msg, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) != 0 {
                    if (1..=10).contains(&msg.wParam) {
                        let _ = send.try_send(msg.wParam - 1);
                        ctx.request_repaint();
                    }
                }
            }
            for i in registered {
                UnregisterHotKey(null_mut(), i as i32 + 1);
            }
        });
        Self {
            end,
            events,
            worker: Some(worker),
            unavailable: result.recv().unwrap_or_default(),
        }
    }
}
#[derive(Default)]
pub struct Hotkeys {
    pub open: bool,
    draft: Bindings,
    listener: Option<Listener>,
    note: String,
}
impl Hotkeys {
    pub fn load(ctx: &egui::Context) -> Self {
        let draft = path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|data| serde_json::from_slice::<Bindings>(&data).ok())
            .filter(Bindings::valid)
            .unwrap_or_default();
        let mut h = Self {
            draft,
            ..Default::default()
        };
        h.apply(ctx);
        h
    }
    fn apply(&mut self, ctx: &egui::Context) {
        self.listener = None;
        if self.draft.enabled {
            self.listener = Some(Listener::start(self.draft, ctx.clone()));
        }
    }
    fn ui(&mut self, ctx: &egui::Context) {
        let mut open = self.open;
        egui::Window::new("Atajos globales")
            .open(&mut open)
            .resizable(false)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.checkbox(&mut self.draft.enabled, "Activar incluso en segundo plano");
                ui.weak("Usa la misma combinación de modificadores para todas las acciones.");
                egui::ComboBox::from_id_salt("modificadores")
                    .selected_text(MODES.iter().find(|m| m.0 == self.draft.mods).unwrap().1)
                    .show_ui(ui, |ui| {
                        for (v, name) in MODES {
                            ui.selectable_value(&mut self.draft.mods, v, name);
                        }
                    });
                egui::Grid::new("atajos").show(ui, |ui| {
                    for (i, k) in self.draft.keys.iter_mut().enumerate() {
                        ui.label(if i == 9 {
                            "Silenciar / activar micrófono".into()
                        } else {
                            format!("Escena {}", i + 1)
                        });
                        egui::ComboBox::from_id_salt(("atajo", i))
                            .selected_text(if *k == 0 {
                                "Sin tecla".into()
                            } else {
                                (*k as char).to_string()
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(k, 0, "Sin tecla");
                                for v in (b'0'..=b'9').chain(b'A'..=b'Z') {
                                    ui.selectable_value(k, v, (v as char).to_string());
                                }
                            });
                        if self
                            .listener
                            .as_ref()
                            .is_some_and(|l| l.unavailable.contains(&i))
                        {
                            ui.colored_label(Color32::GOLD, "Ocupado");
                        }
                        ui.end_row();
                    }
                });
                if !self.draft.valid() {
                    ui.colored_label(Color32::GOLD, "Hay teclas duplicadas.");
                } else if ui.button("Aplicar y guardar").clicked() {
                    self.apply(ctx);
                    self.note = if path()
                        .and_then(|p| {
                            std::fs::create_dir_all(p.parent()?).ok()?;
                            std::fs::write(p, serde_json::to_vec(&self.draft).ok()?).ok()
                        })
                        .is_some()
                    {
                        "Configuración guardada."
                    } else {
                        "Aplicado solo a esta sesión."
                    }
                    .into();
                }
                ui.label(&self.note);
            });
        self.open = open;
    }
}
impl Studio {
    pub fn global_keys(&mut self, ctx: &egui::Context) {
        self.hotkeys.ui(ctx);
        while let Some(i) = self
            .hotkeys
            .listener
            .as_ref()
            .and_then(|l| l.events.try_recv().ok())
        {
            if self.confirm_stop.is_some()
                || self.session.as_ref().is_some_and(|s| s.stop.is_some())
            {
                continue;
            }
            if i == 9 {
                self.message = if self.mic == 0 {
                    "Sin micrófono seleccionado"
                } else if self.mix.toggle_mic() {
                    "Micrófono silenciado"
                } else {
                    "Micrófono activo"
                }
                .into();
            } else if !self.review {
                self.switch_scene(i);
            }
        }
    }
}
#[test]
fn validate_keys() {
    let mut b = Bindings::default();
    assert!(b.valid());
    b.keys[1] = b.keys[0];
    assert!(!b.valid());
    b.keys = [0; 10];
    assert!(b.valid());
    b.mods = 0;
    assert!(!b.valid());
}
#[test]
#[ignore = "Registro global de Windows"]
fn releases_keys() {
    let b = Bindings {
        enabled: true,
        mods: 7,
        keys: (*b"Z000000000").map(|v| if v == b'0' { 0 } else { v }),
    };
    let first = Listener::start(b, Default::default());
    assert!(first.unavailable.is_empty());
    let second = Listener::start(b, Default::default());
    assert_eq!(second.unavailable, vec![0]);
    drop(first);
    assert!(Listener::start(b, Default::default())
        .unavailable
        .is_empty());
}
