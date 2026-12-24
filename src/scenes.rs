use super::*;
use placement::Placement;
use serde::{Deserialize, Serialize};
#[derive(Clone, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    pub card: bool,
    pub text: String,
    pub color: [u8; 3],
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
            name: "Principal".into(),
            card: false,
            text: "Enseguida vuelvo".into(),
            color: [24, 52, 78],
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
            changed |= ui.button("Actualizar vista").clicked();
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
