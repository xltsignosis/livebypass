use super::*;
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
    status: &'static str,
    lines: VecDeque<Line>,
}
impl Inbox {
    fn push(&mut self, line: Line) {
        if self.lines.len() >= 150 {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }
}
#[derive(Default)]
pub struct Chat {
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
    inbox.lock().unwrap().status = "Conector activo";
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
                            inbox.lock().unwrap().push(line)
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
        self.inbox = Default::default();
        self.demo = false;
    }
    fn connect(&mut self) {
        self.disconnect();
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
                inbox.lock().unwrap().status = "Sin conexión · reintentando";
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
        if self.stop.is_some() {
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
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Chat unificado");
            if self.stop.is_some() || self.demo {
                let status = self.inbox.lock().unwrap().status;
                ui.colored_label(GREEN, status);
                if ui
                    .button(if self.demo {
                        "Salir de prueba"
                    } else {
                        "Desconectar"
                    })
                    .clicked()
                {
                    self.disconnect();
                }
                if ui.button("Limpiar").clicked() {
                    self.inbox.lock().unwrap().lines.clear();
                }
            }
        });
        if self.stop.is_none() && !self.demo {
            if self.port == 0 {
                self.port = 3003;
            }
            ui.label("Social Stream Ninja · Activa el envío de mensajes al servidor API.");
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
                        egui::Button::new("Conectar chat"),
                    )
                    .clicked()
                {
                    self.connect();
                }
                if ui.button("Probar mensajes").clicked() {
                    self.demo();
                }
            });
            return;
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
                    });
                }
            });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
