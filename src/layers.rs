use super::*;
use scenes::Scene;
use serde::{Deserialize, Serialize};
use std::path::Path;
use Kind::*;

const MAX: usize = 8;
fn pick_file(image: bool) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let filter: Vec<u16> = if image {
        "Imágenes\0*.png;*.jpg;*.jpeg;*.bmp;*.webp\0\0"
    } else {
        "Vídeos\0*.mp4;*.mov;*.mkv;*.webm;*.avi;*.m4v\0\0"
    }
    .encode_utf16()
    .collect();
    let mut file = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    // The dialog is synchronous; both UTF-16 buffers live until it returns.
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(
        &file[..file.iter().position(|c| *c == 0)?],
    ))
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Kind {
    Image,
    Video,
    Text,
    Color,
    Web,
}
impl Kind {
    fn label(self) -> &'static str {
        match self {
            Image => "Imagen",
            Video => "Vídeo",
            Text => "Texto",
            Color => "Color",
            Web => "Web / ventana",
        }
    }
    fn input(self) -> bool {
        matches!(self, Image | Video | Web)
    }
}
#[derive(Clone, Copy, Serialize, Deserialize)]
struct Area {
    x: u8,
    y: u8,
    w: u8,
    h: u8,
}
impl Area {
    fn pixels(&self, w: u32, h: u32) -> (u32, u32, u32, u32) {
        let width = (w * self.w.clamp(2, 100) as u32 / 200) * 2;
        let height = (h * self.h.clamp(2, 100) as u32 / 200) * 2;
        (
            (w - width) * self.x.min(100) as u32 / 100,
            (h - height) * self.y.min(100) as u32 / 100,
            width,
            height,
        )
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Layer {
    kind: Kind,
    visible: bool,
    name: String,
    value: String,
    color: [u8; 3],
    opacity: u8,
    wide: Area,
    tall: Area,
    repeat: bool,
    audio: bool,
    #[serde(skip)]
    window: source::Source,
    #[serde(skip)]
    url: String,
}
impl Layer {
    fn new(kind: Kind) -> Self {
        let area = match kind {
            Text | Color => Area {
                x: 50,
                y: 90,
                w: 85,
                h: 12,
            },
            Image => Area {
                x: 95,
                y: 5,
                w: 20,
                h: 20,
            },
            _ => Area {
                x: 50,
                y: 50,
                w: 100,
                h: 100,
            },
        };
        Self {
            kind,
            visible: true,
            name: kind.label().into(),
            value: if kind == Text {
                "En directo".into()
            } else {
                String::new()
            },
            color: if kind == Color {
                [17, 36, 58]
            } else {
                [255; 3]
            },
            opacity: 100,
            wide: area,
            tall: area,
            repeat: true,
            audio: false,
            window: Default::default(),
            url: String::new(),
        }
    }
    fn validate(&self) -> Result<(), &'static str> {
        match self.kind {
            Web => {
                if self.window.hwnd == 0 || self.window.input().is_err() {
                    return Err("Elige una ventana disponible para la fuente web o desactívala.");
                }
            }
            Image | Video => {
                let path = Path::new(&self.value);
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let ok = match self.kind {
                    Image => matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "bmp" | "webp"),
                    _ => matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v"),
                };
                if !ok
                    || !path.is_absolute()
                    || self.value.starts_with(['\\', '/'])
                    || !path.is_file()
                {
                    return Err(
                        "Revisa la ruta local y el formato de las imágenes y vídeos de la escena.",
                    );
                }
            }
            _ => {}
        }
        Ok(())
    }
}

// Media paths are passed as input arguments, never inserted into filter syntax.
pub fn local_input(cmd: &mut Command, file: &str) {
    cmd.args([
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        "png_pipe,jpeg_pipe,bmp_pipe,webp_pipe,mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi",
        "-threads",
        "1",
        "-i",
        file,
    ]);
}

impl Scene {
    #[cfg(test)]
    pub fn test_window(&mut self, window: source::Source) {
        let mut layer = Layer::new(Web);
        layer.window = window;
        self.layers.push(layer);
    }
    pub fn validate_layers(&self) -> Result<(), &'static str> {
        if self.layers.len() > MAX {
            return Err("La escena supera el límite de ocho capas.");
        }
        for l in self.layers.iter().filter(|l| l.visible) {
            l.validate()?;
        }
        Ok(())
    }
    pub fn audio_video(&self) -> Option<(&str, bool)> {
        self.layers
            .iter()
            .find(|l| l.visible && l.kind == Video && l.audio)
            .map(|l| (l.value.as_str(), l.repeat))
    }
    pub fn layer_inputs(&self, c: &mut Command, mut idx: usize, dual: bool, fps: u64) -> String {
        let mut graph = String::new();
        for (i, l) in self
            .layers
            .iter()
            .enumerate()
            .filter(|(_, l)| l.visible && l.kind.input())
        {
            if l.kind == Web {
                c.args([
                    "-f",
                    "gdigrab",
                    "-draw_mouse",
                    "0",
                    "-framerate",
                    &fps.to_string(),
                    "-i",
                    &format!("hwnd=0x{:x}", l.window.hwnd),
                ]);
            } else {
                if l.kind == Video && l.repeat {
                    c.args(["-stream_loop", "-1"]);
                }
                local_input(c, &l.value);
            }
            graph.push_str(&format!("[{idx}:v]setpts=PTS-STARTPTS"));
            if dual {
                graph.push_str(&format!(",split=2[wide_l{i}][tall_l{i}];"));
            } else {
                graph.push_str(&format!("[single_l{i}];"));
            }
            idx += 1;
        }
        graph
    }
    pub fn overlay_layers(&self, graph: &mut String, tag: &str, vertical: bool, hd: bool) {
        let (w, h) = if hd { (1920, 1080) } else { (1280, 720) };
        let (w, h) = if vertical { (h, w) } else { (w, h) };
        for (i, l) in self.layers.iter().enumerate().filter(|(_, l)| l.visible) {
            let (x, y, width, height) = if vertical { l.tall } else { l.wide }.pixels(w, h);
            let [r, g, b] = l.color;
            let alpha = l.opacity.min(100) as f32 / 100.;
            let color = format!("0x{r:02x}{g:02x}{b:02x}@{alpha:.2}");
            match l.kind {
                Text => {
                    let text: String = l
                        .value
                        .chars()
                        .filter(|c| c.is_alphanumeric() || " .¡!¿?_-+@%#áéíóú".contains(*c))
                        .take(100)
                        .collect();
                    if text.is_empty() {
                        continue;
                    }
                    let size = height.min(width / (text.chars().count() as u32)).max(1);
                    graph.push_str(&format!(r",drawtext=fontfile='C\:/Windows/Fonts/segoeui.ttf':expansion=none:text='{text}':fontsize={size}:fontcolor={color}:x={x}+({width}-tw)/2:y={y}+({height}-th)/2"));
                }
                Color => graph.push_str(&format!(
                    ",drawbox=x={x}:y={y}:w={width}:h={height}:color={color}:t=fill"
                )),
                _ => {
                    let eof = if l.kind == Image { "repeat" } else { "pass" };
                    graph.push_str(&format!("[{tag}_base{i}];[{tag}_l{i}]scale={width}:{height}:force_original_aspect_ratio=decrease:force_divisible_by=2,setsar=1,format=rgba,colorchannelmixer=aa={alpha:.2}[{tag}_overlay{i}];[{tag}_base{i}][{tag}_overlay{i}]overlay=x={x}+({width}-w)/2:y={y}+({height}-h)/2:eof_action={eof}"));
                }
            }
        }
    }
}

impl Studio {
    pub fn layers_ui(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.strong("Fuentes de la escena");
        ui.weak("De abajo hacia arriba, entre el fondo y la cámara.");
        let scene = &mut self.deck.list[self.deck.active];
        let layers = &mut scene.layers;
        let mut apply = false;
        let mut audio_index = None;
        let mut action = None;
        let len = layers.len();
        if len < MAX {
            ui.horizontal_wrapped(|ui| {
                for kind in [Image, Video, Text, Color, Web] {
                    if ui.button(format!("+ {}", kind.label())).clicked() {
                        layers.push(Layer::new(kind));
                        self.selected_layer = len;
                    }
                }
            });
        }
        if layers.is_empty() {
            return;
        }
        self.selected_layer = self.selected_layer.min(layers.len() - 1);
        for (i, l) in layers.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal_wrapped(|ui| {
                    apply |= ui
                        .checkbox(&mut l.visible, "")
                        .on_hover_text("Visible")
                        .changed();
                    ui.selectable_value(
                        &mut self.selected_layer,
                        i,
                        format!("{} · {}", i + 1, l.name),
                    );
                })
            });
        }
        let i = self.selected_layer;
        let len = layers.len();
        let layer = &mut layers[i];
        ui.horizontal_wrapped(|ui| {
            ui.strong(layer.kind.label());
            ui.add(
                egui::TextEdit::singleline(&mut layer.name)
                    .char_limit(22)
                    .desired_width(140.),
            );
        });
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(i > 0, egui::Button::new("Atrás")).clicked() {
                action = Some(i - 1);
            }
            if ui
                .add_enabled(i + 1 < len, egui::Button::new("Adelante"))
                .clicked()
            {
                action = Some(i + 1);
            }
            if ui.button("Eliminar fuente").clicked() {
                action = Some(len);
            }
        });
        match layer.kind {
            Image | Video => {
                if ui.button("Elegir archivo…").clicked() {
                    if let Some(path) = pick_file(layer.kind == Image) {
                        layer.value = path;
                        apply = true;
                    }
                }
                ui.weak(if layer.kind == Image {
                    "Arrastra un PNG, JPG, BMP o WebP o pega su ruta."
                } else {
                    "Arrastra un MP4, MOV, MKV, WebM, AVI o M4V o pega su ruta."
                });
                if self.import.is_none() {
                    if let Some(p) = ui
                        .ctx()
                        .input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
                    {
                        layer.value = p.display().to_string();
                        apply = true;
                    }
                }
                ui.add(
                    egui::TextEdit::singleline(&mut layer.value)
                        .hint_text("Ruta local")
                        .desired_width(f32::INFINITY),
                );
                if layer.value.contains('"') {
                    layer.value = layer.value.trim_matches('"').to_owned();
                }
                if layer.kind == Video {
                    ui.checkbox(&mut layer.repeat, "Repetir vídeo");
                    if ui
                        .checkbox(&mut layer.audio, "Incluir audio del vídeo")
                        .changed()
                        && layer.audio
                    {
                        audio_index = Some(i);
                    }
                    ui.weak("Una pista de vídeo con audio por escena. Se escucha en la salida, sin retorno local.");
                }
            }
            Text | Color => {
                if layer.kind == Text {
                    ui.add(
                        egui::TextEdit::singleline(&mut layer.value)
                            .char_limit(100)
                            .desired_width(f32::INFINITY),
                    );
                }
                ui.horizontal(|ui| {
                    ui.label("Color");
                    ui.color_edit_button_srgb(&mut layer.color);
                });
            }
            Web => {
                ui.weak("Abre la web en una ventana independiente y elígela aquí. Se verá la ventana completa. No la minimices.");
                ui.add(
                    egui::TextEdit::singleline(&mut layer.url)
                        .hint_text("https://…")
                        .desired_width(f32::INFINITY),
                );
                let url = url::Url::parse(&layer.url)
                    .ok()
                    .filter(|u| matches!(u.scheme(), "https" | "http"));
                if ui
                    .add_enabled(url.is_some(), egui::Button::new("Abrir en navegador"))
                    .clicked()
                {
                    if webbrowser::open(url.unwrap().as_str()).is_err() {
                        self.message = "No se pudo abrir el navegador.".into();
                    }
                }
                layer.window.window_ui(ui);
            }
        }
        ui.add(
            egui::Slider::new(&mut layer.opacity, 0..=100)
                .text("Opacidad")
                .suffix(" %"),
        );
        ui.label(if self.vertical {
            "Posición y tamaño · 9:16"
        } else {
            "Posición y tamaño · 16:9"
        });
        let area = if self.vertical {
            &mut layer.tall
        } else {
            &mut layer.wide
        };
        ui.add(
            egui::Slider::new(&mut area.x, 0..=100)
                .text("Horizontal")
                .suffix(" %"),
        );
        ui.add(
            egui::Slider::new(&mut area.y, 0..=100)
                .text("Vertical")
                .suffix(" %"),
        );
        ui.add(
            egui::Slider::new(&mut area.w, 2..=100)
                .text("Ancho")
                .suffix(" %"),
        );
        ui.add(
            egui::Slider::new(&mut area.h, 2..=100)
                .text("Alto")
                .suffix(" %"),
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button("Centrar").clicked() {
                area.x = 50;
                area.y = 50;
            }
            if ui.button("Lienzo completo").clicked() {
                *area = Area {
                    x: 50,
                    y: 50,
                    w: 100,
                    h: 100,
                };
            }
            if ui.button("Aplicar a la vista").clicked() {
                apply = true;
            }
        });
        if let Some(n) = audio_index {
            for (j, l) in layers.iter_mut().enumerate() {
                l.audio = j == n;
            }
        }
        if let Some(target) = action {
            if target == len {
                layers.remove(i);
            } else {
                layers.swap(i, target);
                self.selected_layer = target;
            }
            apply = true;
        }
        if apply {
            self.monitor = None;
            self.texture = None;
            self.want_preview = true;
            self.preview_error.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn privacy_and_bounds() {
        let mut s = Scene::default();
        let mut l = Layer::new(Web);
        l.url = "https://example.org/private".into();
        s.layers.push(l);
        assert!(s.validate_layers().is_err());
        s.layers[0].visible = false;
        assert!(s.validate_layers().is_ok());
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("private") && !json.contains("hwnd"));
        let restored: Scene = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.layers.len(), 1);
        assert_eq!(
            Area {
                x: 100,
                y: 100,
                w: 50,
                h: 50
            }
            .pixels(1280, 720),
            (640, 360, 640, 360)
        );
    }

    #[test]
    #[ignore = "Synthetic image and video with bundled FFmpeg"]
    fn media_scene() {
        let dir = std::env::temp_dir().join(format!("LiveBypass test {}", rand::random::<u32>()));
        std::fs::create_dir(&dir).unwrap();
        let png = dir.join("imagen uno.png");
        let video = dir.join("clip uno.mp4");
        assert!(ff()
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=lime:s=320x180",
                "-frames:v",
                "1"
            ])
            .arg(&png)
            .status()
            .unwrap()
            .success());
        assert!(ff()
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=red:s=320x180:r=30:d=1",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=320:duration=1",
                "-c:v",
                "libx264",
                "-c:a",
                "aac"
            ])
            .arg(&video)
            .status()
            .unwrap()
            .success());
        let mut app = Studio::default();
        let mut clip = Layer::new(Video);
        clip.value = video.display().to_string();
        clip.audio = true;
        let mut img = Layer::new(Image);
        img.value = png.display().to_string();
        img.wide = Area {
            x: 0,
            y: 0,
            w: 50,
            h: 50,
        };
        let mut bar = Layer::new(Color);
        bar.color = [0, 0, 255];
        let mut label = Layer::new(Text);
        label.value = "Prueba 100%".into();
        app.deck.list[0] = Scene {
            card: true,
            layers: vec![clip, img, bar, label],
            ..Default::default()
        };
        for dual in [false, true] {
            app.routes.dual = dual;
            let mut s = app.start(Mode::Rehearse).unwrap();
            thread::sleep(Duration::from_secs(3));
            assert!(s.child.try_wait().unwrap().is_none(), "renderer exited");
            let frame = s.image.lock().unwrap().take().expect("No frame");
            assert!(frame[(100, 100)].g() > 190 && frame[(800, 100)].r() > 180);
            assert!(frame[(115, 450)].b() > 175);
            assert!(frame
                .pixels
                .iter()
                .any(|c| c.r() > 195 && c.g() > 195 && c.b() > 195));
            if dual {
                assert!(frame[(1100, 270)].r() > 180);
            }
            assert!(s.level.load(Ordering::Relaxed) > 15, "missing video audio");
            s.finish();
            drop(s);
        }
        app.routes.dual = false;
        app.deck.list.push(Scene {
            card: true,
            color: [0, 0, 255],
            ..Default::default()
        });
        app.session = Some(app.start(Mode::Rehearse).unwrap());
        thread::sleep(Duration::from_secs(2));
        let s = app.session.as_ref().unwrap();
        let pid = s.child.id();
        assert!(s.level.swap(0, Ordering::Relaxed) > 15);
        app.switch_scene(1);
        thread::sleep(Duration::from_secs(2));
        let s = app.session.as_ref().unwrap();
        assert!(s.image.lock().unwrap().as_ref().unwrap()[(30, 30)].b() > 190);
        s.level.store(0, Ordering::Relaxed);
        thread::sleep(Duration::from_millis(650));
        assert_eq!(s.level.load(Ordering::Relaxed), 0);
        app.switch_scene(0);
        thread::sleep(Duration::from_secs(2));
        let s = app.session.take().unwrap();
        assert_eq!(s.child.id(), pid);
        assert!(s.level.load(Ordering::Relaxed) > 15);
        drop(s);
        std::fs::remove_file(png).unwrap();
        std::fs::remove_file(video).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
