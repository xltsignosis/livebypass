use super::*;
use placement::Placement;
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Border {
    pub pixels: u8,
    pub color: [u8; 3],
}
impl Default for Border {
    fn default() -> Self {
        Self {
            pixels: 0,
            color: [83, 229, 181],
        }
    }
}
impl Border {
    pub fn filter(self) -> String {
        let [r, g, b] = self.color;
        let width = self.pixels.min(16);
        if width == 0 {
            return String::new();
        }
        format!(",drawbox=x=0:y=0:w=iw:h=ih:color=0x{r:02x}{g:02x}{b:02x}:t={width}")
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Countdown {
    pub seconds: u32,
    pub finish: String,
}
impl Default for Countdown {
    fn default() -> Self {
        Self {
            seconds: 300,
            finish: "¡Empezamos!".into(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Scene {
    #[serde(default)]
    pub layers: Vec<layers::Layer>,
    pub name: String,
    pub card: bool,
    pub text: String,
    pub color: [u8; 3],
    #[serde(default)]
    pub countdown: Option<Countdown>,
    #[serde(default)]
    pub border: Border,
    #[serde(default)]
    pub mask: effects::Mask,
    #[serde(default)]
    pub shadow: bool,
    pub camera: String,
    pub wide: Placement,
    pub tall: Placement,
    pub crop: bool,
    pub legacy: bool,
    pub window: bool,
    #[serde(skip)]
    pub source: source::Source,
}
impl Default for Scene {
    fn default() -> Self {
        Self {
            layers: Vec::new(),
            name: "Principal".into(),
            card: false,
            text: "Enseguida vuelvo".into(),
            color: [24, 52, 78],
            countdown: None,
            border: Border::default(),
            mask: Default::default(),
            shadow: false,
            camera: String::new(),
            wide: Placement::default(),
            tall: Placement::default(),
            crop: false,
            legacy: false,
            window: false,
            source: Default::default(),
        }
    }
}
impl Scene {
    pub fn card_filter(&self, w: usize, h: usize) -> String {
        let [r, g, b] = self.color;
        let fg = if r as u32 * 3 + g as u32 * 6 + b as u32 > 1550 {
            "black"
        } else {
            "white"
        };
        // Only the timer expression may contain FFmpeg expansion syntax.
        let label = |input: &str, y: &str| {
            let text: String = input
                .chars()
                .filter(|c| c.is_alphanumeric() || " .!?¡¿-_".contains(*c))
                .take(48)
                .collect();
            let size = (w * 9 / (10 * text.chars().count().max(1))).min(h / 9);
            format!(
                r"drawtext=fontfile='C\:/Windows/Fonts/segoeui.ttf':text='{text}':fontcolor={fg}:fontsize={size}:x=(w-tw)/2:y={y}"
            )
        };
        let mut graph = format!("scale={w}:{h},setsar=1,");
        if let Some(timer) = &self.countdown {
            let duration = timer.seconds.clamp(1, 5999);
            let size = (w / 4).min(h / 5);
            let title = label(&self.text, "h*0.36-th/2");
            let end = label(&timer.finish, "(h-th)/2");
            // Both canvases use the same presentation timestamp from the source.
            let remaining = format!(r"max(0\,{duration}-floor(t))");
            let clock = format!(
                r"%{{eif\:trunc({remaining}/60)\:d\:2}}\:%{{eif\:mod({remaining}\,60)\:d\:2}}"
            );
            graph.push_str(&format!(
                r"{title}:enable='lt(t,{duration})',drawtext=fontfile='C\:/Windows/Fonts/consolab.ttf':text='{clock}':fontcolor={fg}:fontsize={size}:x=(w-tw)/2:y=h*0.57-th/2:enable='lt(t,{duration})',{end}:enable='gte(t,{duration})'"
            ));
        } else {
            graph.push_str(&label(&self.text, "(h-th)/2"));
        }
        graph.push_str(",format=yuv420p");
        graph
    }
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    Cut,
    Fade,
    Black,
}
#[derive(Serialize, Deserialize)]
pub struct Deck {
    pub list: Vec<Scene>,
    pub active: usize,
    pub effect: Effect,
    pub ms: u64,
}
impl Default for Deck {
    fn default() -> Self {
        Self {
            list: vec![Scene::default()],
            active: 0,
            effect: Effect::Fade,
            ms: 500,
        }
    }
}
impl Deck {
    fn path() -> Option<std::path::PathBuf> {
        Some(
            std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
                .join("LiveBypass")
                .join("escenas.json"),
        )
    }
    pub fn load() -> Option<Self> {
        let mut d: Self = serde_json::from_slice(&std::fs::read(Self::path()?).ok()?).ok()?;
        if d.list.len() > 9 || d.active >= d.list.len() {
            return None;
        }
        d.ms = d.ms.clamp(150, 1500);
        for item in &mut d.list {
            item.border.pixels = item.border.pixels.min(16);
            if let Some(timer) = &mut item.countdown {
                timer.seconds = timer.seconds.clamp(1, 5999);
            }
            for p in [&mut item.wide, &mut item.tall] {
                p.x = p.x.clamp(0., 1.);
                p.y = p.y.clamp(0., 1.);
                p.width = p.width.clamp(0.12, 1.);
            }
            if item.window {
                item.source = source::Source::missing();
            }
        }
        Some(d)
    }
    fn save(&self) -> Option<()> {
        let path = Self::path()?;
        std::fs::create_dir_all(path.parent()?).ok()?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).ok()?).ok()?;
        std::fs::rename(tmp, path).ok()
    }
    pub fn current(&self) -> &Scene {
        &self.list[self.active]
    }
}
impl Studio {
    pub fn snapshot(&self) -> Scene {
        let mut scene = self.deck.current().clone();
        scene.source = self.source.clone();
        scene.window = self.source.hwnd != 0;
        scene.legacy = self.legacy;
        scene.crop = self.crop;
        scene.wide = self.placement;
        scene.tall = self.portrait_placement;
        scene.camera = if self.camera == 0 {
            String::new()
        } else {
            self.cameras.get(self.camera).cloned().unwrap_or_default()
        };
        scene
    }
    pub fn apply_scene(&mut self, i: usize) {
        self.deck.active = i;
        let scene = self.deck.current();
        self.camera = self
            .cameras
            .iter()
            .position(|c| *c == scene.camera)
            .unwrap_or(0);
        self.source = scene.source.clone();
        self.legacy = scene.legacy;
        self.placement = scene.wide;
        self.portrait_placement = scene.tall;
        self.crop = scene.crop;
        self.monitor = None;
        self.texture = None;
        self.editing = false;
        self.dark_since = None;
        self.preview_error.clear();
        self.message = if !scene.camera.is_empty() && self.camera == 0 {
            "Cámara no disponible. Vuelve a seleccionarla en Estudio.".into()
        } else {
            String::new()
        };
    }
    pub fn store_scene(&mut self) {
        self.deck.list[self.deck.active] = self.snapshot();
    }
    pub fn switch_scene(&mut self, i: usize) {
        if i >= self.deck.list.len() || i == self.deck.active {
            return;
        }
        if self.session.is_none() {
            self.store_scene();
        }
        if let Some(session) = &self.session {
            let Some(mixer) = &session.mixer else { return };
            let scene = self.deck.list[i].clone();
            if let Err(e) = scene.validate_layers() {
                self.message = e.into();
                return;
            }
            if !scene.card && scene.source.input().is_err() {
                self.message = "La ventana de destino no está disponible.".into();
                return;
            }
            if !scene.camera.is_empty() && !self.cameras.contains(&scene.camera) {
                self.message = "Cámara no disponible.".into();
                return;
            }
            if !mixer.request(scene, self.deck.effect, self.deck.ms) {
                self.message = "Espera a que termine la transición.".into();
                return;
            }
            if let Some(audio) = self.session.as_mut().and_then(|s| s.audio.as_mut()) {
                audio
                    .media
                    .change(&self.mix, self.deck.list[i].audio_video());
            }
            let texture = self.texture.take();
            self.apply_scene(i);
            self.texture = texture;
            self.message.clear();
        } else {
            self.apply_scene(i);
            self.want_preview = true;
        }
    }
    pub fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        use egui::Key::*;
        for (i, key) in [Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9]
            .iter()
            .enumerate()
        {
            if ctx.input_mut(|k| k.consume_key(egui::Modifiers::CTRL, *key)) {
                self.switch_scene(i)
            }
        }
    }
    pub fn scenes_ui(&mut self, ui: &mut egui::Ui) {
        let busy = self.session.is_some();
        ui.horizontal(|ui| {
            ui.strong("Escenas");
            ui.weak("Ctrl + 1 a 9");
        });
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            for (i, scene) in self.deck.list.iter().enumerate() {
                if ui
                    .selectable_label(
                        i == self.deck.active,
                        format!(
                            "{}  {}",
                            i + 1,
                            scene.name.chars().take(22).collect::<String>()
                        ),
                    )
                    .clicked()
                {
                    next = Some(i)
                }
            }
        });
        if let Some(i) = next {
            self.switch_scene(i)
        }
        ui.horizontal_wrapped(|ui| {
            for (e, label) in [
                (Effect::Cut, "Corte"),
                (Effect::Fade, "Fundido"),
                (Effect::Black, "Paso a negro"),
            ] {
                ui.selectable_value(&mut self.deck.effect, e, label);
            }
        });
        if self.deck.effect != Effect::Cut {
            ui.add(
                egui::Slider::new(&mut self.deck.ms, 150..=1500)
                    .step_by(50.)
                    .suffix(" ms"),
            );
        }
        if busy {
            if let Some(m) = self.session.as_ref().and_then(|s| s.mixer.as_ref()) {
                if let Some(note) = m.status() {
                    ui.colored_label(Color32::GOLD, note);
                }
            }
            ui.weak("El audio continúa en todas las escenas.");
            return;
        }
        ui.separator();
        let i = self.deck.active;
        if self.deck.list.len() == 1 {
            ui.weak("Añade otra escena antes de iniciar el directo para cambiar entre ellas.");
        }
        ui.label("Nombre de escena");
        ui.add(
            egui::TextEdit::singleline(&mut self.deck.list[i].name)
                .char_limit(28)
                .desired_width(f32::INFINITY),
        );
        let mut changed = false;
        ui.horizontal(|ui| {
            changed |= ui
                .selectable_value(&mut self.deck.list[i].card, false, "Captura")
                .changed();
            changed |= ui
                .selectable_value(&mut self.deck.list[i].card, true, "Cartel")
                .changed();
        });
        if self.deck.current().card {
            ui.label("Texto del cartel");
            let scene = &mut self.deck.list[i];
            let response = ui.add(
                egui::TextEdit::singleline(&mut scene.text)
                    .char_limit(48)
                    .desired_width(f32::INFINITY),
            );
            changed |= response.lost_focus();
            scene
                .text
                .retain(|c| c.is_alphanumeric() || " .!?¡¿-_".contains(c));
            ui.horizontal(|ui| {
                ui.label("Color de fondo");
                ui.color_edit_button_srgb(&mut scene.color);
            });
            let mut enabled = scene.countdown.is_some();
            if ui.checkbox(&mut enabled, "Cuenta atrás").changed() {
                scene.countdown = enabled.then(Countdown::default);
                changed = true;
            }
            if let Some(timer) = &mut scene.countdown {
                let (mut minutes, mut seconds) = (timer.seconds / 60, timer.seconds % 60);
                ui.horizontal(|ui| {
                    ui.label("Duración");
                    ui.add(
                        egui::DragValue::new(&mut minutes)
                            .range(0..=99)
                            .suffix(" min"),
                    );
                    ui.add(
                        egui::DragValue::new(&mut seconds)
                            .range(0..=59)
                            .suffix(" s"),
                    );
                });
                timer.seconds = (minutes * 60 + seconds).max(1);
                ui.label("Mensaje al terminar");
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut timer.finish)
                            .char_limit(48)
                            .desired_width(f32::INFINITY),
                    )
                    .lost_focus();
                timer
                    .finish
                    .retain(|c| c.is_alphanumeric() || " .!?¡¿-_".contains(c));
                ui.weak(
                    "Se reinicia al entrar en la escena. Al terminar, el cartel sigue visible.",
                );
            }
            changed |= ui.button("Actualizar vista del cartel").clicked();
        } else {
            ui.label(self.source.name());
        }
        if changed {
            self.monitor = None;
            self.texture = None;
            self.want_preview = true;
        }
        if ui.button("Editar fuente y cámara en Estudio").clicked() {
            self.tab = 0;
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if self.deck.list.len() < 9 {
                if ui.button("+ Escena").clicked() {
                    self.store_scene();
                    let n = self.deck.list.len();
                    self.deck.list.push(Scene {
                        name: format!("Pausa {n}"),
                        card: true,
                        ..Default::default()
                    });
                    self.apply_scene(n);
                    self.want_preview = true;
                }
                if ui.button("Duplicar").clicked() {
                    self.store_scene();
                    let n = self.deck.list.len();
                    let mut scene = self.snapshot();
                    scene.name = format!("Copia {n}");
                    self.deck.list.push(scene);
                    self.apply_scene(n);
                    self.want_preview = true;
                }
            }
            if self.deck.list.len() > 1 && ui.button("Eliminar").clicked() {
                self.deck.list.remove(i);
                self.apply_scene(i.min(self.deck.list.len() - 1));
                self.want_preview = false;
            }
        });
        self.layers_ui(ui);
        self.import_ui(ui);
        if ui.button("Guardar escenas en este equipo").clicked() {
            self.store_scene();
            self.message = if self.deck.save().is_some() {
                "Escenas guardadas.".into()
            } else {
                "No se pudieron guardar las escenas.".into()
            };
        }
        ui.weak(
            "Las ventanas deben volver a seleccionarse al abrir la aplicación. El audio es común.",
        );
    }
}

#[test]
fn legacy_scene_and_custom_styles() {
    let mut data = serde_json::to_value(Scene::default()).unwrap();
    let fields = data.as_object_mut().unwrap();
    fields.remove("countdown");
    fields.remove("border");
    let mut scene: Scene = serde_json::from_value(data).unwrap();
    assert!(scene.countdown.is_none());
    assert!(scene.border.filter().is_empty());
    scene.border.pixels = 6;
    scene.countdown = Some(Countdown {
        seconds: 61,
        finish: "Fin%{}'[]".into(),
    });
    let restored: Scene = serde_json::from_slice(&serde_json::to_vec(&scene).unwrap()).unwrap();
    assert!(restored.border.filter().ends_with(":t=6"));
    let graph = restored.card_filter(720, 1280);
    assert!(graph.contains("text='Fin'"));
    assert!(graph.contains("gte(t,61)"));
}

#[test]
#[ignore = "Requires bundled FFmpeg and Windows fonts"]
fn countdown_frames_and_camera_border() {
    let scene = Scene {
        card: true,
        countdown: Some(Countdown {
            seconds: 2,
            finish: "Listos".into(),
        }),
        border: Border {
            pixels: 6,
            color: [255; 3],
        },
        ..Default::default()
    };
    for (w, h) in [(640, 360), (360, 640)] {
        let graph = format!("{}{}", scene.card_filter(w, h), scene.border.filter());
        let result = ff()
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=black:s=320x180:r=2",
                "-vf",
                &graph,
                "-frames:v",
                "6",
                "-pix_fmt",
                "gray",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let frames: Vec<_> = result.stdout.chunks_exact(w * h).collect();
        assert_eq!(frames.len(), 6);
        assert!(frames[0][2 * w + 2] > 230 && frames[0][10 * w + 10] < 20);
        assert!(frames[0] == frames[1] && frames[1] != frames[2]);
        assert!(frames[2] == frames[3] && frames[3] != frames[4]);
        assert!(
            frames[4] == frames[5] && frames[5][w * h / 3..w * h * 2 / 3].iter().any(|p| *p > 200)
        );
    }
}

#[test]
#[ignore = "Requires bundled FFmpeg and Windows fonts"]
fn border_in_rendered_canvases() {
    use std::io::Read;
    let mut app = Studio {
        camera: 2,
        ..Default::default()
    };
    app.deck.list[0] = Scene {
        card: true,
        countdown: Some(Countdown::default()),
        border: Border {
            pixels: 8,
            color: [255; 3],
        },
        ..Default::default()
    };
    for (dual, mask) in [
        (false, effects::Mask::Rectangle),
        (false, effects::Mask::Rounded),
        (true, effects::Mask::Circle),
    ] {
        app.deck.list[0].mask = mask;
        app.deck.list[0].shadow = mask != effects::Mask::Rectangle;
        let mut cmd = ff();
        cmd.args(["-v", "error"]);
        app.capture_input(&mut cmd).unwrap();
        let _camera = app.video(&mut cmd, false, dual, true).unwrap();
        let mut child = cmd
            .stdout(Stdio::piped())
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let stride = if dual { 2560 } else { 1280 };
        let mut luma = vec![0u8; stride * 720 * 3 / 2];
        let mut out = child.stdout.take().unwrap();
        let read = (0..35).try_for_each(|_| out.read_exact(&mut luma));
        drop(out);
        let _ = child.kill();
        let _ = child.wait();
        read.unwrap();
        for vertical in [false, true].into_iter().take(if dual { 2 } else { 1 }) {
            let (x, y, w, h) = app.placement.pixels(vertical, false);
            let x = if mask == effects::Mask::Circle {
                x + (w - h) / 4 * 2
            } else {
                x
            };
            let sample = |x: u32, y: u32| {
                let (col, row) = if vertical { (2559 - y, x) } else { (x, y) };
                luma[row as usize * stride + col as usize]
            };
            let pixel = |offset: u32| sample(x + offset, y + h / 2);
            if mask != effects::Mask::Rectangle {
                assert!(sample(x + 1, y + 1) < 100);
                assert!(sample(x - 2, y + h / 2) < sample(20, 20));
            }
            assert!(
                pixel(3) > 225 && pixel(12) < 120,
                "{} {}",
                pixel(3),
                pixel(12)
            );
        }
    }
}

#[test]
fn store_without_private_data() {
    let mut a = Studio {
        cameras: vec!["Sin cámara".into(), "Demo".into()],
        camera: 1,
        source: source::Source::missing(),
        ..Default::default()
    };
    a.placement.width = 0.67;
    a.deck.list.push(Scene {
        card: true,
        name: "En pausa".into(),
        ..Default::default()
    });
    a.switch_scene(1);
    assert!(a.deck.current().card && a.camera == 0);
    a.switch_scene(0);
    assert_eq!(a.camera, 1);
    assert_eq!(a.placement.width, 0.67);
    let saved = serde_json::to_string(&a.deck).unwrap();
    assert!(!saved.contains("hwnd") && !saved.contains("rtmp"));
    let loaded: Deck = serde_json::from_str(&saved).unwrap();
    assert!(loaded.list[0].window);
}
