use super::*;
mod accounts;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    net::TcpStream,
    sync::{atomic::AtomicBool, Mutex},
};
use tungstenite::{stream::MaybeTlsStream, Message};

#[derive(Debug)]
struct Line {
    platform: usize,
    name: String,
    text: String,
}
// A private working directory keeps viewer text out of filter syntax and command lines.
pub struct Highlight {
    dir: std::path::PathBuf,
    shown: Option<String>,
    failed: bool,
}
impl Highlight {
    pub fn open(c: &mut Command) -> std::io::Result<Self> {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("LiveBypass-{}-{id}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let overlay = Self {
            dir,
            shown: None,
            failed: false,
        };
        std::fs::write(overlay.dir.join("chat.txt"), "")?;
        c.current_dir(&overlay.dir);
        Ok(overlay)
    }
    fn update(&mut self, text: Option<String>) {
        let tmp = self.dir.join("next.txt");
        let result = std::fs::write(&tmp, text.as_deref().unwrap_or(""))
            .and_then(|_| std::fs::rename(tmp, self.dir.join("chat.txt")));
        self.failed = result.is_err();
        if !self.failed {
            self.shown = text;
        }
    }
    pub fn filter(c: &Command, fps: u64) -> String {
        if c.get_current_dir().is_none() {
            return "null".into();
        }
        format!(
            r"drawtext=fontfile='C\:/Windows/Fonts/segoeui.ttf':textfile=chat.txt:expansion=none:reload={}:fontsize=min(w\,h)/32:fontcolor=white:line_spacing=4:box=1:boxcolor=0x101926@0.90:boxborderw=0:x=w*0.05:y=h*0.84-th:fix_bounds=1",
            (fps / 5).max(1)
        )
    }
}
impl Drop for Highlight {
    fn drop(&mut self) {
        for file in ["chat.txt", "next.txt"] {
            let _ = std::fs::remove_file(self.dir.join(file));
        }
        let _ = std::fs::remove_dir(&self.dir);
    }
}
impl Line {
    fn caption(&self) -> String {
        let mut output = format!(
            " {} · {} ",
            SERVICES[self.platform],
            self.name.chars().take(16).collect::<String>()
        );
        let chars: Vec<_> = self
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(109)
            .collect();
        let mut rest = chars.as_slice();
        for _ in 0..4 {
            if rest.is_empty() {
                break;
            }
            let count = if rest.len() <= 27 {
                rest.len()
            } else {
                rest[..=27]
                    .iter()
                    .rposition(|c| *c == ' ')
                    .filter(|n| *n > 0)
                    .unwrap_or(27)
            };
            output.push_str("\n ");
            output.extend(&rest[..count]);
            output.push(' ');
            rest = &rest[count..];
            if rest.first() == Some(&' ') {
                rest = &rest[1..];
            }
        }
        if !rest.is_empty() {
            output.push('…');
        }
        output
    }
}
fn clean(s: &str, max: usize) -> String {
    let mut tag = false;
    s.chars()
        .filter(|c| match c {
            '<' => {
                tag = true;
                false
            }
            '>' => {
                tag = false;
                false
            }
            _ => !tag && !c.is_control(),
        })
        .take(max)
        .collect::<String>()
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}
fn parse(v: &Value) -> Option<Line> {
    let v = v.get("content").filter(|c| c.is_object()).unwrap_or(v);
    let kind = v["type"].as_str()?.to_ascii_lowercase();
    let platform = match kind.as_str() {
        "youtube" | "youtubeshorts" => 0,
        "twitch" => 1,
        "tiktok" | "tiktoklive" => 2,
        "kick" => 3,
        _ => return None,
    };
    let name = clean(v["chatname"].as_str()?, 48);
    let text = clean(v["chatmessage"].as_str()?, 500);
    if text.trim().is_empty() {
        return None;
    }
    Some(Line {
        platform,
        name,
        text,
    })
}
#[derive(Default)]
struct Inbox {
    direct: [bool; 4],
    status: &'static str,
    lines: VecDeque<Line>,
}
impl Inbox {
    fn bridge(&mut self, line: Line) {
        if !self.direct[line.platform] {
            self.push(line);
        }
    }
    fn push(&mut self, line: Line) {
        if self.lines.len() >= 150 {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }
}
#[derive(Default)]
pub struct Chat {
    accounts: accounts::Accounts,
    room: String,
    hosted: bool,
    port: u16,
    inbox: Arc<Mutex<Inbox>>,
    stop: Option<Arc<AtomicBool>>,
    pub demo: bool,
}
impl Drop for Chat {
    fn drop(&mut self) {
        self.disconnect();
    }
}
fn listen(url: &str, room: &str, stop: &AtomicBool, inbox: &Mutex<Inbox>) -> Result<(), ()> {
    let mut config = tungstenite::protocol::WebSocketConfig::default();
    config.max_message_size = Some(512 * 1024);
    config.max_frame_size = Some(512 * 1024);
    let (mut socket, _) =
        tungstenite::client::connect_with_config(url, Some(config), 0).map_err(|_| ())?;
    let tcp: &TcpStream = match socket.get_ref() {
        MaybeTlsStream::Plain(s) => s,
        MaybeTlsStream::NativeTls(s) => s.get_ref(),
        _ => return Err(()),
    };
    tcp.set_read_timeout(Some(Duration::from_secs(1)))
        .map_err(|_| ())?;
    tcp.set_write_timeout(Some(Duration::from_secs(3)))
        .map_err(|_| ())?;
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    socket
        .send(Message::Text(
            json!({"join":room,"in":4,"out":3}).to_string().into(),
        ))
        .map_err(|_| ())?;
    {
        let mut q = inbox.lock().unwrap();
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        q.status = "Conector activo";
    }
    while !stop.load(Ordering::Relaxed) {
        match socket.read() {
            Ok(Message::Text(s)) => {
                if let Ok(v) = serde_json::from_str::<Value>(&s) {
                    for msg in v
                        .as_array()
                        .map(Vec::as_slice)
                        .unwrap_or(std::slice::from_ref(&v))
                    {
                        if let Some(line) = parse(msg) {
                            let mut q = inbox.lock().unwrap();
                            if !stop.load(Ordering::Acquire) {
                                q.bridge(line);
                            }
                        }
                    }
                }
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => (),
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue
            }
            Err(_) => break,
        }
    }
    let _ = socket.close(None);
    Ok(())
}
impl Chat {
    pub fn disconnect(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        let mut q = self.inbox.lock().unwrap();
        q.status = "";
        let direct = q.direct;
        q.lines.retain(|line| direct[line.platform]);
        self.demo = false;
    }
    fn connect(&mut self) {
        if self.demo || self.stop.is_some() {
            self.disconnect();
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(stop.clone());
        let inbox = self.inbox.clone();
        let room = self.room.trim().to_owned();
        let url = if self.hosted {
            "wss://io.socialstream.ninja/extension".into()
        } else {
            format!("ws://127.0.0.1:{}", self.port)
        };
        inbox.lock().unwrap().status = "Conectando…";
        thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let _ = listen(&url, &room, &stop, &inbox);
                {
                    let mut q = inbox.lock().unwrap();
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    q.status = "Sin conexión · reintentando";
                }
                for _ in 0..30 {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(200));
                }
            }
        });
    }
    pub fn demo(&mut self) {
        if self.stop.is_some() || self.accounts.any() {
            return;
        }
        self.disconnect();
        self.demo = true;
        let mut q = self.inbox.lock().unwrap();
        q.status = "Mensajes simulados";
        for (i, (name, text)) in [
            ("Luna", "¡Hola!"),
            ("Nico", "¿Qué jugamos hoy?"),
            ("Sol", "Se escucha bien."),
            ("Leo", "Saludos desde México"),
        ]
        .iter()
        .enumerate()
        {
            q.push(Line {
                platform: i,
                name: name.to_string(),
                text: text.to_string(),
            });
        }
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        mut overlay: Option<&mut Highlight>,
        routes: &mut destinations::Destinations,
        busy: bool,
    ) {
        if let Some(h) = overlay.as_deref_mut() {
            if h.failed {
                ui.colored_label(
                    Color32::GOLD,
                    "No se pudo actualizar el destacado. Vuelve a intentarlo.",
                );
            }
            if let Some(text) = &h.shown {
                ui.colored_label(GREEN, "En pantalla");
                ui.label(text);
                if ui.button("Quitar de pantalla").clicked() {
                    h.update(None);
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("Chat unificado");
            if self.stop.is_some() || self.demo {
                let status = self.inbox.lock().unwrap().status;
                ui.colored_label(GREEN, status);
                if ui
                    .button(if self.demo {
                        "Salir de prueba"
                    } else {
                        "Desconectar SSN"
                    })
                    .clicked()
                {
                    if let Some(h) = overlay.as_deref_mut() {
                        h.update(None);
                    }
                    self.disconnect();
                }
                if ui.button("Limpiar").clicked() {
                    if let Some(h) = overlay.as_deref_mut() {
                        h.update(None);
                    }
                    self.inbox.lock().unwrap().lines.clear();
                }
            }
        });
        if !self.demo {
            egui::CollapsingHeader::new("Cuentas y conexiones")
                .default_open(!busy)
                .show(ui, |ui| {
                    let before = self.accounts.connected_mask();
                    self.accounts.ui(ui, &self.inbox, routes, busy);
                    if before & !self.accounts.connected_mask() != 0 {
                        if let Some(h) = overlay.as_deref_mut() {
                            h.update(None);
                        }
                    }
                    if self.stop.is_none() {
                        if self.port == 0 {
                            self.port = 3003;
                        }
                        ui.separator();
                        ui.strong("TikTok y Kick · Social Stream Ninja");
                        ui.collapsing("Opciones avanzadas de conexión", |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.selectable_value(&mut self.hosted, false, "Local");
                                ui.selectable_value(&mut self.hosted, true, "Servidor de SSN");
                                if !self.hosted {
                                    ui.add(
                                        egui::DragValue::new(&mut self.port)
                                            .range(1..=65535)
                                            .prefix("Puerto "),
                                    );
                                }
                            });
                        });
                        ui.add(
                            egui::TextEdit::singleline(&mut self.room)
                                .password(true)
                                .hint_text("ID de sesión de SSN, no la clave de emisión")
                                .desired_width(f32::INFINITY),
                        );
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(
                                    !self.room.trim().is_empty(),
                                    egui::Button::new("Conectar SSN"),
                                )
                                .clicked()
                            {
                                self.connect();
                            }
                            if !self.accounts.any() && ui.button("Probar mensajes").clicked() {
                                self.demo();
                            }
                        });
                    }
                });
            if !self.accounts.any() && self.stop.is_none() && !self.demo {
                return;
            }
            if self.accounts.any()
                && self.stop.is_none()
                && ui.small_button("Limpiar chat").clicked()
            {
                if let Some(h) = overlay.as_deref_mut() {
                    h.update(None);
                }
                self.inbox.lock().unwrap().lines.clear();
            }
        }
        ui.ctx().request_repaint_after(Duration::from_millis(200));
        let q = self.inbox.lock().unwrap();
        if q.lines.is_empty() {
            ui.weak("Esperando mensajes de las plataformas…");
        }
        egui::ScrollArea::vertical()
            .id_salt("chat-feed")
            .stick_to_bottom(true)
            .max_height(300.)
            .show(ui, |ui| {
                for line in &q.lines {
                    let color = [
                        Color32::LIGHT_RED,
                        Color32::from_rgb(195, 150, 255),
                        Color32::LIGHT_BLUE,
                        GREEN,
                    ][line.platform];
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(color, SERVICES[line.platform]);
                        ui.strong(&line.name);
                        ui.label(&line.text);
                        if let Some(h) = overlay.as_deref_mut() {
                            if ui
                                .small_button("Destacar")
                                .on_hover_text("Mostrar en todos los destinos")
                                .clicked()
                            {
                                h.update(Some(line.caption()));
                            }
                        }
                    });
                }
            });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bridge_skips_only_active_direct_chats() {
        let mut inbox = Inbox::default();
        inbox.direct[1] = true;
        for platform in [0, 1, 2, 3] {
            inbox.bridge(Line {
                platform,
                name: "Luna".into(),
                text: "Hola".into(),
            });
        }
        assert_eq!(
            inbox.lines.iter().map(|l| l.platform).collect::<Vec<_>>(),
            [0, 2, 3]
        );
        inbox.direct[1] = false;
        inbox.bridge(Line {
            platform: 1,
            name: "Sol".into(),
            text: "Hola".into(),
        });
        assert_eq!(inbox.lines.len(), 4);
    }
    #[test]
    #[ignore = "Uses bundled FFmpeg"]
    fn live_caption() {
        use std::io::Read;
        let mut cmd = ff();
        let mut caption = Highlight::open(&mut cmd).unwrap();
        let graph = Highlight::filter(&cmd, 10);
        let mut child = cmd
            .args([
                "-v",
                "error",
                "-re",
                "-f",
                "lavfi",
                "-i",
                "color=black:s=360x640:r=10:d=5",
                "-vf",
                &graph,
                "-pix_fmt",
                "gray",
                "-threads",
                "1",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut frame = vec![0; 360 * 640];
        let mut sample = |count| {
            for _ in 0..count {
                child
                    .stdout
                    .as_mut()
                    .unwrap()
                    .read_exact(&mut frame)
                    .unwrap();
            }
            frame.iter().any(|p| *p > 180)
        };
        assert!(!sample(1));
        caption.update(Some(
            Line {
                platform: 1,
                name: "Sol".into(),
                text: "¡Hola! 100% %{pts} '[test]'".into(),
            }
            .caption(),
        ));
        assert!(sample(9));
        caption.update(None);
        assert!(!sample(9));
        let _ = child.kill();
        let _ = child.wait();
    }
    #[test]
    fn socket() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", server.local_addr().unwrap());
        let worker = thread::spawn(move || {
            let mut ws = tungstenite::accept(server.accept().unwrap().0).unwrap();
            let join: Value = serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(join["in"], 4);
            for platform in SERVICES {
                ws.send(Message::Text(
                    json!({"type":platform,"chatname":"Ana","chatmessage":"<b>hola</b>"})
                        .to_string()
                        .into(),
                ))
                .unwrap();
            }
            ws.close(None).unwrap();
        });
        let inbox = Mutex::new(Inbox::default());
        listen(&url, "test", &AtomicBool::new(false), &inbox).unwrap();
        worker.join().unwrap();
        let mut q = inbox.into_inner().unwrap();
        assert_eq!(q.lines.len(), 4);
        for (i, line) in q.lines.iter().enumerate() {
            assert_eq!(line.platform, i);
            assert_eq!(line.text, "hola");
        }
        for _ in 0..200 {
            q.push(Line {
                platform: 0,
                name: String::new(),
                text: String::new(),
            })
        }
        assert_eq!(q.lines.len(), 150);
    }
}
