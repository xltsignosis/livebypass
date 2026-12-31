use super::*;
#[link(name = "user32")]
extern "system" {
    fn GetClientRect(hwnd: isize, rect: *mut [i32; 4]) -> i32;
    fn EnumWindows(callback: unsafe extern "system" fn(isize, isize) -> i32, param: isize) -> i32;
    fn GetWindowTextW(hwnd: isize, buffer: *mut u16, len: i32) -> i32;
    fn IsWindowVisible(hwnd: isize) -> i32;
    fn IsIconic(hwnd: isize) -> i32;
    fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
}
#[derive(Clone, Default)]
pub struct Source {
    pub hwnd: isize,
    pub pid: u32,
    title: String,
}
impl Source {
    pub fn missing() -> Self {
        Self {
            hwnd: -1,
            pid: 0,
            title: "Selecciona de nuevo la ventana".into(),
        }
    }
    pub fn name(&self) -> &str {
        if self.hwnd == 0 {
            "Escritorio completo"
        } else {
            &self.title
        }
    }
    pub fn list() -> Vec<Self> {
        unsafe extern "system" fn collect(hwnd: isize, param: isize) -> i32 {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != 0
                && pid != std::process::id()
                && IsWindowVisible(hwnd) != 0
                && IsIconic(hwnd) == 0
            {
                let mut buf = [0u16; 512];
                let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), 512);
                if n > 0 {
                    let title = String::from_utf16_lossy(&buf[..n as usize]);
                    if title != "Program Manager" {
                        // EnumWindows invokes this callback synchronously with the caller's list.
                        let list = &mut *(param as *mut Vec<Source>);
                        list.push(Source { hwnd, pid, title });
                    }
                }
            }
            1
        }
        let mut list = vec![Self::default()];
        unsafe {
            EnumWindows(collect, &mut list as *mut Vec<Self> as isize);
        }
        list
    }
    pub fn still_same_process(&self) -> bool {
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(self.hwnd, &mut pid);
        }
        pid != 0 && pid == self.pid
    }
    pub fn input(&self) -> Result<String, &'static str> {
        if self.hwnd == -1 {
            return Err("Selecciona de nuevo la ventana en Estudio.");
        }
        if self.hwnd == 0 {
            return Ok("desktop".into());
        }
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(self.hwnd, &mut pid);
            if pid != self.pid
                || pid == 0
                || IsWindowVisible(self.hwnd) == 0
                || IsIconic(self.hwnd) != 0
            {
                return Err("La ventana no está disponible. Restáurala o elige otra fuente.");
            }
        }
        Ok(format!("hwnd=0x{:x}", self.hwnd))
    }
    pub fn dimensions(&self) -> Result<(usize, usize), &'static str> {
        let mut rect = [0i32; 4];
        if unsafe { GetClientRect(self.hwnd, &mut rect) } == 0 || rect[2] < 2 || rect[3] < 2 {
            return Err("La ventana no tiene un área visible.");
        }
        let factor = (2160. / rect[2].max(rect[3]) as f64).min(1.);
        Ok((
            ((rect[2] as f64 * factor) as usize & !1).max(2),
            ((rect[3] as f64 * factor) as usize & !1).max(2),
        ))
    }
    pub fn window_ui(&mut self, ui: &mut egui::Ui) {
        egui::ComboBox::from_id_salt("layer_window")
            .width(ui.available_width())
            .truncate()
            .selected_text(if self.hwnd == 0 {
                "Seleccionar ventana"
            } else {
                self.name()
            })
            .show_ui(ui, |ui| {
                for source in Self::list().into_iter().skip(1) {
                    if ui
                        .selectable_label(self.hwnd == source.hwnd, source.name())
                        .clicked()
                    {
                        *self = source;
                    }
                }
            });
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.strong("Fuente");
            egui::ComboBox::from_id_salt("source")
                .width((ui.available_width() - 10.).max(120.))
                .truncate()
                .selected_text(self.name())
                .show_ui(ui, |ui| {
                    for source in Self::list() {
                        if ui
                            .selectable_label(source.hwnd == self.hwnd, source.name())
                            .clicked()
                        {
                            *self = source;
                            changed = true;
                        }
                    }
                });
        });
        changed
    }
}
#[test]
fn closed_window_does_not_capture_desktop() {
    assert_eq!(Source::default().input().unwrap(), "desktop");
    assert!(Source {
        hwnd: 0x12345678,
        pid: 0,
        title: String::new()
    }
    .input()
    .is_err());
}

#[test]
#[ignore = "Requires a local test window"]
fn window_switch() {
    if std::env::var_os("STUDIO_WINDOW_0").is_none() {
        eprintln!("Usa test-window.ps1 con las ventanas de prueba.");
        return;
    }
    let mut app = Studio::default();
    for i in 0..2 {
        let hwnd: isize = std::env::var(format!("STUDIO_WINDOW_{i}"))
            .unwrap()
            .parse()
            .unwrap();
        app.source = Source::list().into_iter().find(|s| s.hwnd == hwnd).unwrap();
        let m = app.monitor().unwrap();
        thread::sleep(Duration::from_secs(2));
        let frames = m.image.frames.load(Ordering::Relaxed);
        assert!(frames > 12, "Solo se recibieron {frames} fotogramas");
        let pixel = m.image.lock().unwrap().as_ref().unwrap()[(480, 270)];
        eprintln!("Ventana {i}: {frames} fotogramas, color {pixel:?}");
        if i == 0 {
            assert!(pixel.g() > 80 && pixel.r() < 30)
        } else {
            assert!(pixel.r() > 130 && pixel.g() < 40)
        }
        drop(m);
    }
    let mut session = app.start(Mode::Rehearse).unwrap();
    thread::sleep(Duration::from_secs(4));
    assert!(session.frames.load(Ordering::Relaxed) > 20);
    session.finish();
    drop(session);
    app.deck.list[0].card = true;
    app.deck.list[0].test_window(app.source.clone());
    let m = app.monitor().unwrap();
    thread::sleep(Duration::from_secs(2));
    let layer = m
        .image
        .lock()
        .unwrap()
        .as_ref()
        .expect("No llegó la ventana superpuesta")[(480, 270)];
    assert!(
        layer.r() > 130 && layer.g() < 40,
        "Capa de ventana {layer:?}"
    );
}
