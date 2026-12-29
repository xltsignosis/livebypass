use super::*;
use placement::Placement;
use scenes::Scene;
use serde_json::Value;
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn imports_only_supported_visible_sources_in_scene_order() {
        let root = json!({
            "scene_order":[{"name":"Juego"},{"name":"Pausa"}],
            "sources":[
                {"id":"scene","name":"Pausa","settings":{"items":[{"name":"Color"},{"name":"Texto"},{"name":"Juego PC","visible":false}]}},
                {"id":"scene","name":"Juego","settings":{"items":[{"name":"Juego PC"},{"source_uuid":"cam","align":5,"pos":{"x":1440,"y":810},"scale":{"x":0.375}},{"name":"Web"}]}},
                {"id":"browser_source","name":"Web","settings":{"url":"private-value"}},
                {"id":"game_capture","name":"Juego PC"},
                {"id":"text_gdiplus","name":"Texto","settings":{"text":"En pausa"}},
                {"id":"color_source","name":"Color","settings":{"color":197121}},
                {"id":"dshow_input","name":"Cam","uuid":"cam","settings":{"video_device_id":"USB:device","resolution":"1280x720"}}
            ]
        });
        let rows = parse(&root, &["".into(), "".into(), "USB".into()], [1920, 1080]).unwrap();
        assert_eq!(rows.len(), 2);
        let game = &rows[0].scene;
        assert_eq!(game.name, "Juego");
        assert!(!game.card && game.source.input().is_err());
        assert_eq!(game.camera, "USB");
        assert_eq!((game.wide.width, game.wide.x, game.wide.y), (0.25, 1., 1.));
        assert!(!serde_json::to_string(game)
            .unwrap()
            .contains("private-value"));
        let card = &rows[1].scene;
        assert!(card.card);
        assert_eq!(card.text, "En pausa");
        assert_eq!(card.color, [1, 2, 3]);
    }
    #[test]
    fn rejects_non_collections_and_never_defaults_to_desktop() {
        assert!(parse(&json!({}), &[], [1920, 1080]).is_err());
        let rows = parse(
            &json!({"sources":[{"id":"scene","name":"Blank"}]}),
            &[],
            [1920, 1080],
        )
        .unwrap();
        assert!(rows[0].scene.card && !rows[0].selected && !rows[0].notes.is_empty());
    }
}
use std::{collections::HashMap, io::Read, path::PathBuf};

struct Candidate {
    scene: Scene,
    selected: bool,
    notes: Vec<&'static str>,
}

pub struct Import {
    path: String,
    collections: Vec<PathBuf>,
    size: [u32; 2],
    preview: Vec<Candidate>,
    error: String,
}

impl Default for Import {
    fn default() -> Self {
        let mut collections: Vec<_> = std::env::var_os("APPDATA")
            .and_then(|dir| {
                std::fs::read_dir(PathBuf::from(dir).join("obs-studio/basic/scenes")).ok()
            })
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .filter(|p| {
                p.extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("json"))
            })
            .collect();
        collections.sort();
        Self {
            path: String::new(),
            collections,
            size: [1920, 1080],
            preview: Vec::new(),
            error: String::new(),
        }
    }
}

fn placement(item: &Value, settings: &Value, canvas: [u32; 2]) -> Placement {
    let [cw, ch] = canvas.map(|v| v as f64);
    let number = |v: &Value, default| v.as_f64().unwrap_or(default);
    let native = settings["resolution"]
        .as_str()
        .and_then(|r| r.split_once('x'))
        .and_then(|(w, _)| w.parse::<u32>().ok())
        .unwrap_or(1280);
    let bounds = number(&item["bounds"]["x"], 0.);
    let w = if bounds > 0. && item["bounds_type"].as_u64().unwrap_or(0) != 0 {
        bounds
    } else {
        number(&item["scale"]["x"], 1.).abs() * native as f64
    }
    .clamp(cw * 0.12, cw);
    let h = w * 9. / 16.;
    let align = item["align"].as_u64().unwrap_or(5);
    let axis = |key: &str, axis_size: f64, span: f64, start, end| {
        let anchor = if align & start != 0 {
            0.
        } else if align & end != 0 {
            1.
        } else {
            0.5
        };
        ((number(&item["pos"][key], 0.) - span * anchor) / (axis_size - span).max(1.)).clamp(0., 1.)
            as f32
    };
    Placement {
        x: axis("x", cw, w, 1u64, 2u64),
        y: axis("y", ch, h, 4u64, 8u64),
        width: (w / cw) as f32,
    }
}

fn parse(root: &Value, cameras: &[String], size: [u32; 2]) -> Result<Vec<Candidate>, &'static str> {
    let sources = root["sources"]
        .as_array()
        .ok_or("Falta la lista de fuentes de OBS.")?;
    let index = |field: &str| {
        sources
            .iter()
            .filter_map(|s| Some((s[field].as_str()?, s)))
            .collect::<HashMap<_, _>>()
    };
    let names = index("name");
    let uuids = index("uuid");
    let order: HashMap<_, _> = root["scene_order"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, v)| Some((v["name"].as_str()?, i)))
        .collect();
    let mut result = Vec::new();
    let mut scenes: Vec<_> = sources.iter().filter(|s| s["id"] == "scene").collect();
    scenes.sort_by_key(|s| {
        order
            .get(s["name"].as_str().unwrap_or(""))
            .copied()
            .unwrap_or(usize::MAX)
    });
    for src in scenes {
        let mut scene = Scene {
            name: src["name"]
                .as_str()
                .unwrap_or("Escena OBS")
                .chars()
                .take(28)
                .collect(),
            card: true,
            text: String::new(),
            color: [0; 3],
            ..Default::default()
        };
        let mut notes = Vec::new();
        let mut capture = false;
        let mut camera = false;
        let mut text = false;
        let mut color = false;
        let mut skipped = false;
        for item in src["settings"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .rev()
        {
            if item["visible"] == false {
                continue;
            }
            let Some(s) = item["source_uuid"]
                .as_str()
                .and_then(|id| uuids.get(id))
                .or_else(|| item["name"].as_str().and_then(|n| names.get(n)))
            else {
                skipped = true;
                continue;
            };
            let settings = &s["settings"];
            if s["filters"].as_array().is_some_and(|v| !v.is_empty()) {
                skipped = true;
            }
            match s["id"].as_str().unwrap_or("") {
                "monitor_capture" | "window_capture" | "game_capture" if !capture => {
                    capture = true;
                    scene.card = false;
                    // Never silently replace a window, game or monitor by the entire desktop.
                    scene.source = source::Source::missing();
                    scene.window = true;
                    notes.push("Selecciona la captura en Estudio.");
                }
                "dshow_input" if !camera => {
                    camera = true;
                    let id = settings["video_device_id"].as_str().unwrap_or("");
                    let device = id.split(':').next().unwrap_or("");
                    if let Some(found) = cameras
                        .iter()
                        .skip(2)
                        .find(|c| c.eq_ignore_ascii_case(device))
                    {
                        scene.camera = found.clone();
                    } else {
                        notes.push("Vuelve a elegir la cámara.");
                    }
                    scene.wide = placement(item, settings, size);
                    scene.tall = scene.wide;
                    notes.push("Posición de cámara aproximada.");
                }
                "color_source" | "color_source_v3" if !color => {
                    color = true;
                    let b = settings["color"].as_u64().unwrap_or(0).to_le_bytes();
                    scene.color = [b[0], b[1], b[2]];
                }
                "text_gdiplus" | "text_ft2_source" | "text_gdiplus_v2"
                    if !text && settings["read_from_file"] != true =>
                {
                    text = true;
                    scene.text = settings["text"]
                        .as_str()
                        .unwrap_or("")
                        .chars()
                        .filter(|c| c.is_alphanumeric() || " .!?¡¿-_".contains(*c))
                        .take(48)
                        .collect();
                }
                _ => skipped = true,
            }
        }
        if skipped || (capture && (text || color)) {
            notes.push("Se omiten capas o efectos incompatibles.");
        }
        let usable = capture || camera || text || color;
        if !usable {
            notes.push("Sin fuentes compatibles. Se creará un cartel negro.");
        }
        result.push(Candidate {
            scene,
            selected: false,
            notes,
        });
    }
    if result.is_empty() {
        return Err("No hay escenas en esta colección.");
    }
    Ok(result)
}

impl Import {
    fn read(&self, cameras: &[String]) -> Result<Vec<Candidate>, &'static str> {
        let path = PathBuf::from(self.path.trim().trim_matches('"'));
        if !path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("json"))
        {
            return Err("Elige una colección .json de OBS.");
        }
        let mut bytes = Vec::new();
        let limit = 16 * 1024 * 1024;
        std::fs::File::open(path)
            .and_then(|f| f.take(limit + 1).read_to_end(&mut bytes))
            .map_err(|_| "No se pudo leer la colección.")?;
        if bytes.len() as u64 > limit {
            return Err("La colección supera los 16 MB.");
        }
        let root = serde_json::from_slice(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes))
            .map_err(|_| "El JSON de la colección no es válido.")?;
        parse(&root, cameras, self.size)
    }
    fn ui(&mut self, ui: &mut egui::Ui, cameras: &[String], space: usize) -> Option<Vec<Scene>> {
        ui.strong("Importar escenas de OBS");
        ui.label("Arrastra el JSON exportado desde OBS o pega su ruta.");
        let mut changed = false;
        if let Some(path) = ui
            .ctx()
            .input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
        {
            self.path = path.display().to_string();
            changed = true;
        }
        if !self.collections.is_empty() {
            egui::ComboBox::from_id_salt("obs-json")
                .selected_text("Colecciones locales")
                .show_ui(ui, |ui| {
                    for path in &self.collections {
                        changed |= ui
                            .selectable_value(
                                &mut self.path,
                                path.display().to_string(),
                                path.file_stem().unwrap_or_default().to_string_lossy(),
                            )
                            .changed();
                    }
                });
        }
        changed |= ui
            .add(
                egui::TextEdit::singleline(&mut self.path)
                    .hint_text("Ruta del archivo .json")
                    .desired_width(f32::INFINITY),
            )
            .changed();
        ui.horizontal_wrapped(|ui| {
            ui.label("Lienzo original");
            for n in &mut self.size {
                changed |= ui.add(egui::DragValue::new(n).range(1..=16384)).changed();
            }
        });
        if changed {
            self.preview.clear();
            self.error.clear();
        }
        if ui.button("Revisar colección").clicked() {
            self.preview.clear();
            self.error.clear();
            match self.read(cameras) {
                Ok(rows) => self.preview = rows,
                Err(msg) => self.error = msg.into(),
            }
        }
        if !self.error.is_empty() {
            ui.colored_label(Color32::GOLD, &self.error);
        }
        if self.preview.is_empty() {
            return None;
        }
        ui.weak("Se añaden sin reemplazar escenas. No se importan claves, audio ni destinos.");
        for row in &mut self.preview {
            ui.checkbox(&mut row.selected, &row.scene.name);
            for note in &row.notes {
                ui.weak(*note);
            }
        }
        let n = self.preview.iter().filter(|r| r.selected).count();
        ui.label(format!("{n} seleccionadas · {space} espacios disponibles"));
        if ui
            .add_enabled(
                n > 0 && n <= space,
                egui::Button::new("Añadir seleccionadas"),
            )
            .clicked()
        {
            return Some(
                self.preview
                    .drain(..)
                    .filter(|r| r.selected)
                    .map(|r| r.scene)
                    .collect(),
            );
        }
        None
    }
}
impl Studio {
    pub fn import_ui(&mut self, ui: &mut egui::Ui) {
        if self.import.is_none() {
            if ui.button("Importar desde OBS").clicked() {
                self.import = Some(Import::default());
            }
            return;
        }
        if ui.button("Cerrar importador").clicked() {
            self.import = None;
            return;
        }
        if let Some(scenes) =
            self.import
                .as_mut()
                .unwrap()
                .ui(ui, &self.cameras, 9 - self.deck.list.len())
        {
            self.store_scene();
            self.deck.list.extend(scenes);
            self.import = None;
            self.message =
                "Escenas añadidas. Revísalas y pulsa Guardar escenas en este equipo.".into();
        }
    }
}
