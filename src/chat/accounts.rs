use super::*;

mod oauth;
mod twitch;
mod youtube;

type Result<T> = std::result::Result<T, &'static str>;
type Routes = destinations::Destinations;
const NETWORK: &str = "No se pudo conectar. Revisa la red y vuelve a intentarlo.";
const INVALID: &str = "La plataforma devolvió una respuesta incompleta.";
const DENIED: &str = "Acceso rechazado. Revisa las credenciales y los permisos.";
const STOP: &str = "Conexión cancelada.";

#[derive(Default)]
struct Status {
    note: String,
    streams: Vec<(String, String)>,
    ended: bool,
}
struct Job {
    platform: usize,
    state: Mutex<Status>,
    inbox: Arc<Mutex<Inbox>>,
    stop: AtomicBool,
    refresh: AtomicBool,
}
impl Job {
    fn check(&self) -> Result<()> {
        if self.stop.load(Ordering::Acquire) {
            Err(STOP)
        } else {
            Ok(())
        }
    }
    fn wait(&self, ms: u64) -> Result<()> {
        for _ in 0..ms.div_ceil(100) {
            self.check()?;
            thread::sleep(Duration::from_millis(100));
        }
        self.check()
    }
    fn note(&self, n: impl Into<String>) {
        self.state.lock().unwrap().note = n.into();
    }
    fn active(&self, on: bool) {
        let mut q = self.inbox.lock().unwrap();
        if self.check().is_ok() {
            q.direct[self.platform] = on;
        }
    }
    fn push(&self, line: Line) {
        let mut q = self.inbox.lock().unwrap();
        if self.check().is_ok() {
            q.push(line);
        }
    }
}
#[derive(Clone)]
struct Config {
    id: String,
    secret: String,
}
fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}
pub(super) struct Accounts {
    jobs: [Option<Arc<Job>>; 4],
    channel: String,
    google: Config,
    kick: Config,
    twitch: String,
    error: String,
}
impl Default for Accounts {
    fn default() -> Self {
        Self {
            jobs: Default::default(),
            channel: String::new(),
            error: String::new(),
            google: Config {
                id: env("LIVEBYPASS_GOOGLE_ID"),
                secret: env("LIVEBYPASS_GOOGLE_SECRET"),
            },
            kick: Config {
                id: env("LIVEBYPASS_KICK_ID"),
                secret: env("LIVEBYPASS_KICK_SECRET"),
            },
            twitch: env("LIVEBYPASS_TWITCH_ID"),
        }
    }
}
impl Drop for Accounts {
    fn drop(&mut self) {
        for i in 0..4 {
            self.cancel(i);
        }
    }
}
impl Accounts {
    pub(super) fn any(&self) -> bool {
        self.jobs.iter().any(Option::is_some)
    }
    pub(super) fn connected_mask(&self) -> u8 {
        self.jobs
            .iter()
            .enumerate()
            .fold(0, |mask, (i, job)| mask | ((job.is_some() as u8) << i))
    }
    fn cancel(&mut self, i: usize) {
        if let Some(job) = self.jobs[i].take() {
            job.stop.store(true, Ordering::Release);
            job.inbox.lock().unwrap().direct[i] = false;
        }
    }
    fn start(
        &mut self,
        i: usize,
        inbox: &Arc<Mutex<Inbox>>,
        run: impl FnOnce(&Job) -> Result<()> + Send + 'static,
    ) {
        self.cancel(i);
        self.error.clear();
        let job = Arc::new(Job {
            platform: i,
            state: Mutex::new(Status {
                note: "Conectando…".into(),
                ..Default::default()
            }),
            stop: AtomicBool::new(false),
            refresh: AtomicBool::new(false),
            inbox: inbox.clone(),
        });
        self.jobs[i] = Some(job.clone());
        thread::spawn(move || {
            let outcome = run(&job);
            job.active(false);
            let mut status = job.state.lock().unwrap();
            status.ended = true;
            if let Err(e) = outcome {
                status.note = e.into();
                status.streams.clear();
            }
        });
    }
    fn connected(&mut self, i: usize, ui: &mut egui::Ui, routes: &mut Routes, busy: bool) -> bool {
        let Some(job) = &self.jobs[i] else {
            return false;
        };
        let s = job.state.lock().unwrap();
        ui.label(&s.note);
        if !busy {
            for (label, key) in &s.streams {
                if ui.button(format!("Usar destino · {label}")).on_hover_text("Reemplaza el servidor y la clave de esta plataforma sin iniciar el directo").clicked(){
                    routes.link(i,key);
                }
            }
            if routes.linked(i) {
                ui.colored_label(GREEN, "Destino configurado");
            }
        }
        if !s.ended && i == 0 && ui.small_button("Buscar directos").clicked() {
            job.refresh.store(true, Ordering::Release);
        }
        let close = ui
            .small_button(if s.ended {
                "Cerrar"
            } else {
                "Desconectar cuenta"
            })
            .clicked();
        drop(s);
        if close {
            self.cancel(i);
            routes.unlink(i);
        }
        true
    }
    pub(super) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        inbox: &Arc<Mutex<Inbox>>,
        routes: &mut Routes,
        busy: bool,
    ) {
        ui.strong("Twitch");
        if !self.connected(1, ui, routes, busy) {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.channel)
                        .hint_text("Nombre del canal")
                        .desired_width(155.),
                );
                if ui.button("Leer chat").clicked() {
                    match twitch::channel(&self.channel) {
                        Ok(channel) => {
                            self.start(1, inbox, move |job| twitch::read(job, &channel, None))
                        }
                        Err(e) => self.error = e.into(),
                    }
                }
            });
            if ui.button("Vincular mi Twitch").clicked() {
                let id = self.twitch.trim().to_owned();
                if id.is_empty() {
                    self.error =
                        "Falta el ID público de Twitch en Configuración de aplicaciones.".into();
                } else {
                    self.start(1, inbox, move |job| twitch::login(job, &id));
                }
            }
        }
        ui.separator();
        ui.strong("YouTube");
        if !self.connected(0, ui, routes, busy) && ui.button("Continuar con Google").clicked() {
            let cfg = self.google.clone();
            if cfg.id.is_empty() || cfg.secret.is_empty() {
                self.error = "Carga el JSON de Google en Configuración de aplicaciones.".into();
            } else {
                self.start(0, inbox, move |job| youtube::connect(job, cfg));
            }
        }
        ui.separator();
        ui.strong("Kick");
        if !self.connected(3, ui, routes, busy) && ui.button("Vincular mi Kick").clicked() {
            let cfg = self.kick.clone();
            if cfg.id.is_empty() || cfg.secret.is_empty() {
                self.error =
                    "Faltan las credenciales de Kick en Configuración de aplicaciones.".into();
            } else {
                self.start(3, inbox, move |job| oauth::kick(job, cfg));
            }
        }
        ui.weak("Para recibir mensajes de Kick y TikTok conecta Social Stream Ninja.");
        if !self.error.is_empty() {
            ui.colored_label(Color32::GOLD, &self.error);
        }
        ui.collapsing("Configuración de aplicaciones",|ui|{
            ui.weak("Usa tus propias aplicaciones OAuth. Los datos se mantienen en memoria hasta cerrar.");
            ui.hyperlink_to("Registrar Twitch · Aplicación pública","https://dev.twitch.tv/console/apps");
            ui.add(egui::TextEdit::singleline(&mut self.twitch).hint_text("ID de cliente de Twitch"));
            ui.hyperlink_to("Google Cloud · Cliente de escritorio","https://console.cloud.google.com/apis/credentials");
            ui.label(if self.google.id.is_empty(){"Arrastra aquí el JSON de Google con YouTube Data API v3 activada."}else{"Cliente de Google cargado. Arrastra otro JSON para cambiarlo."});
            if let Some(path)=ui.ctx().input(|i|i.raw.dropped_files.first().and_then(|f|f.path.clone())){
                match oauth::google_file(&path) {
                    Ok(cfg)=>{self.google=cfg;self.error.clear();}
                    Err(e)=>self.error=e.into()
                }
            }
            ui.hyperlink_to("Kick · Configurar aplicación","https://kick.com/settings/developer");
            ui.label("Redirección de Kick");
            ui.code(oauth::KICK_CALLBACK);
            if ui.small_button("Copiar redirección").clicked(){ui.ctx().copy_text(oauth::KICK_CALLBACK.to_owned());}
            ui.add(egui::TextEdit::singleline(&mut self.kick.id).hint_text("ID de cliente de Kick"));
            ui.add(egui::TextEdit::singleline(&mut self.kick.secret).password(true).hint_text("Secreto de la aplicación de Kick"));
        });
    }
}
fn agent() -> Result<ureq::Agent> {
    let tls = native_tls::TlsConnector::new().map_err(|_| NETWORK)?;
    Ok(ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .redirects(0)
        .timeout(Duration::from_secs(15))
        .build())
}
fn json_response(resp: ureq::Response) -> Result<Value> {
    use std::io::Read;
    serde_json::from_reader(resp.into_reader().take(4 * 1024 * 1024)).map_err(|_| INVALID)
}
fn request(resp: std::result::Result<ureq::Response, ureq::Error>) -> Result<Value> {
    match resp {
        Ok(r) if (200..300).contains(&r.status()) => json_response(r),
        Err(ureq::Error::Status(401 | 403, _)) => Err(DENIED),
        Err(ureq::Error::Status(429, _)) => {
            Err("Límite de solicitudes alcanzado. Inténtalo más tarde.")
        }
        Err(ureq::Error::Status(400, _)) => {
            Err("Solicitud rechazada. Revisa la aplicación y la redirección.")
        }
        _ => Err(NETWORK),
    }
}
fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().filter(|s| !s.is_empty()).ok_or(INVALID)
}
