use super::*;
use std::{collections::VecDeque, sync::Mutex};

// FFmpeg can print full RTMP URLs and credentials. Only fixed descriptions may enter the log.
pub fn classify(message: &str) -> Option<&'static str> {
    let line = message.to_ascii_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|k| line.contains(k));
    Some(
        if has(&[
            "badname",
            "invalid stream key",
            "authentication failed",
            "unauthorized",
            "access denied",
            "403 forbidden",
            "publish.denied",
            "publish.rejected",
            "not authorized",
            "invalid key",
        ]) {
            "Servidor rechazó la publicación. Revisa clave, permisos y sesiones duplicadas."
        } else if has(&[
            "resolve hostname",
            "name or service not known",
            "getaddrinfo",
            "no such host",
        ]) {
            "No se pudo resolver el servidor. Comprueba dirección y DNS."
        } else if has(&[
            "connection refused",
            "connection to tcp",
            "could not connect",
            "connection failed",
            "network is unreachable",
        ]) {
            "Conexión fallida. Revisa servidor, puerto y conexión de red."
        } else if has(&[
            "timed out",
            "timeout",
            "connection reset",
            "broken pipe",
            "connection aborted",
        ]) {
            "Conexión interrumpida. Comprueba la red y la recepción."
        } else if has(&["tls handshake", "certificate verify", "tls error"]) {
            "Error de conexión segura. Revisa servidor RTMPS y hora de Windows."
        } else if has(&["no space left", "disk full"]) {
            "Disco lleno. Libera espacio para grabar."
        } else if has(&["nvenc", "nvcuda", "no capable devices"]) {
            "Error de NVENC. Revisa el controlador o usa CPU · x264."
        } else if has(&[
            "error opening encoder",
            "error while opening encoder",
            "could not open encoder",
        ]) {
            "No se pudo abrir el codificador. Revisa resolución y formato."
        } else {
            return None;
        },
    )
}

#[derive(Clone)]
pub struct Log {
    since: Instant,
    entries: Arc<Mutex<VecDeque<(u64, String)>>>,
}
impl Default for Log {
    fn default() -> Self {
        Self {
            since: Instant::now(),
            entries: Default::default(),
        }
    }
}
impl Log {
    pub fn add(&self, source: &'static str, event: &'static str) {
        let mut entries = self.entries.lock().unwrap();
        let now = self.since.elapsed().as_secs();
        let text = format!("{source} · {event}");
        if entries
            .back()
            .is_some_and(|(t, s)| now.saturating_sub(*t) < 2 && *s == text)
        {
            return;
        }
        if entries.len() >= 150 {
            entries.pop_front();
        }
        entries.push_back((now, text));
    }
    pub fn ui(&self, ctx: &egui::Context, open: &mut bool) {
        egui::Window::new("Diagnóstico")
            .open(open)
            .default_width(495.)
            .show(ctx, |ui| {
                ui.label("Últimos 150 eventos desde que abriste Rust Studio");
                let mut entries = self.entries.lock().unwrap();
                if ui.small_button("Limpiar registro").clicked() {
                    entries.clear();
                }
                if entries.is_empty() {
                    ui.weak("Sin eventos por ahora.");
                }
                egui::ScrollArea::vertical()
                    .max_height(360.)
                    .show(ui, |ui| {
                        for (t, s) in entries.iter().rev() {
                            ui.label(format!(
                                "{:02}:{:02}:{:02}   {s}",
                                t / 3600,
                                (t / 60) % 60,
                                t % 60
                            ));
                            ui.separator();
                        }
                    });
            });
    }
}

#[derive(Default)]
pub struct Watch {
    audio: [bool; 6],
    video: Option<&'static str>,
    file: bool,
}
impl Watch {
    pub fn poll(&mut self, session: &Session, mix: &audio::Mix, log: &Log) {
        let video = session.mixer.as_ref().and_then(|m| m.status());
        if video != self.video {
            if let Some(msg) = video {
                log.add("Imagen", msg);
            } else if self.video.is_some() {
                log.add("Imagen", "Escena activa");
            }
            self.video = video;
        }
        let lost = mix.lost();
        if session.audio.is_some() {
            for (i, label) in [
                "Escritorio",
                "Micrófono",
                "Vídeo",
                "App 1",
                "App 2",
                "App 3",
            ]
            .into_iter()
            .enumerate()
            {
                if lost[i] != self.audio[i] {
                    log.add(
                        label,
                        if lost[i] {
                            "Fuente de audio perdida"
                        } else {
                            "Audio disponible"
                        },
                    );
                }
            }
        }
        self.audio = lost;
        if session.copy_failed() && !self.file {
            self.file = true;
            log.add("MP4", "Error en la copia local. Revisa el disco.");
        }
    }
}
#[test]
fn sanitized_and_bounded() {
    let log = Log::default();
    for _ in 0..90 {
        for msg in [
            "rtmps://foo/keySECRET Invalid stream key",
            "NVENC failed",
            "Connection refused",
        ] {
            log.add("Test", classify(msg).unwrap());
        }
    }
    let entries = log.entries.lock().unwrap();
    assert_eq!(entries.len(), 150);
    assert!(entries.iter().all(|(_, s)| !s.contains("SECRET")));
    assert!(classify("rtmp://user:secret@server").is_none());
}
