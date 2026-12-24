use super::*;

pub struct Destinations {
    enabled: [bool; 4],
    server: [String; 4],
    key: [String; 4],
    selected: usize,
    pub dual: bool,
    portrait: [bool; 4],
}
impl Default for Destinations {
    fn default() -> Self {
        Self {
            enabled: [true, false, false, false],
            server: SERVERS.map(String::from),
            key: Default::default(),
            selected: 0,
            dual: false,
            portrait: [false, false, true, false],
        }
    }
}
impl Destinations {
    pub fn count(&self) -> usize {
        self.enabled.iter().filter(|b| **b).count()
    }
    pub fn failed_names(&self, mask: u64) -> String {
        SERVICES
            .iter()
            .enumerate()
            .filter(|(i, _)| self.enabled[*i])
            .enumerate()
            .filter_map(|(i, (_, name))| (mask & (1 << i) != 0).then_some(*name))
            .collect::<Vec<_>>()
            .join(", ")
    }
    pub fn names(&self) -> String {
        SERVICES
            .iter()
            .enumerate()
            .filter_map(|(i, s)| self.enabled[i].then_some(*s))
            .collect::<Vec<_>>()
            .join(" + ")
    }
    pub fn formats(&self) -> (usize, usize) {
        let vertical = (0..4)
            .filter(|&i| self.enabled[i] && self.portrait[i])
            .count();
        (self.count() - vertical, vertical)
    }
    pub fn url(&self) -> Result<String, &'static str> {
        let mut urls = Vec::new();
        let (wide, tall) = self.formats();
        if self.dual && (wide == 0 || tall == 0) {
            return Err("Asigna al menos un destino a cada formato o desactiva el doble lienzo.");
        }
        for i in 0..4 {
            if !self.enabled[i] {
                continue;
            }
            let u = endpoint(&self.server[i], &self.key[i]).ok_or(
                [
                    "Revisa servidor y clave de YouTube.",
                    "Revisa servidor y clave de Twitch.",
                    "Revisa servidor y clave de TikTok.",
                    "Revisa servidor y clave de Kick.",
                ][i],
            )?;
            if u.contains(['|', '\\', '\'']) || u.chars().any(char::is_control) {
                return Err("El servidor o la clave contienen caracteres no válidos.");
            }
            if urls.iter().any(|(url, _)| url == &u) {
                return Err("Hay destinos duplicados. Revisa sus claves.");
            }
            urls.push((u, self.portrait[i]));
        }
        match urls.len() {
            0 => Err("Activa al menos un destino."),
            1 => Ok(urls.remove(0).0),
            _ => Ok(urls
                .into_iter()
                .map(|(url, portrait)| {
                    let select = if !self.dual {
                        ""
                    } else if portrait {
                        ":select=1,2"
                    } else {
                        ":select=0,2"
                    };
                    format!("[f=flv:onfail=ignore{select}]{url}")
                })
                .collect::<Vec<_>>()
                .join("|")),
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.strong("Destinos del directo");
        ui.weak(
            "Marca dónde emitir. Configura el servidor y la clave de cada destino por separado.",
        );
        ui.horizontal_wrapped(|ui| {
            for (i, name) in SERVICES.iter().enumerate() {
                if ui.checkbox(&mut self.enabled[i], *name).changed() {
                    self.selected = i;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Configurar");
            for (i, name) in SERVICES.iter().enumerate() {
                ui.selectable_value(&mut self.selected, i, *name);
            }
        });
        let i = self.selected;
        ui.label(format!(
            "Servidor de {} · dirección a la que se envía el vídeo",
            SERVICES[i]
        ));
        if SERVERS[i].is_empty() {
            ui.weak("Pega la URL RTMP o RTMPS de tu panel de emisión. RTMPS cifra la conexión.");
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.weak(if self.server[i] == SERVERS[i] {
                    "Servidor predeterminado listo"
                } else {
                    "Servidor personalizado"
                });
                if self.server[i] != SERVERS[i] && ui.small_button("Restaurar").clicked() {
                    self.server[i] = SERVERS[i].into();
                }
            });
        }
        let custom = self.server[i] != SERVERS[i];
        ui.add(
            egui::TextEdit::singleline(&mut self.server[i])
                .password(custom)
                .hint_text("URL del servidor · rtmps://…")
                .desired_width(f32::INFINITY),
        );
        ui.add(
            egui::TextEdit::singleline(&mut self.key[i])
                .password(true)
                .hint_text(format!("Clave de {}", SERVICES[i]))
                .desired_width(f32::INFINITY),
        );
        let complete = (0..4)
            .filter(|&n| self.enabled[n] && endpoint(&self.server[n], &self.key[n]).is_some())
            .count();
        ui.weak(format!(
            "Datos completos en {complete} de {} destinos seleccionados. La clave es privada.",
            self.count()
        ));
        ui.checkbox(&mut self.dual, "Doble lienzo · emitir 16:9 y 9:16 a la vez");
        if self.dual {
            ui.horizontal_wrapped(|ui| {
                ui.label("Formato de cada destino");
                for i in 0..4 {
                    if self.enabled[i] {
                        let ratio = if self.portrait[i] { "9:16" } else { "16:9" };
                        if ui
                            .button(format!("{} · {ratio}", SERVICES[i]))
                            .on_hover_text("Cambiar orientación")
                            .clicked()
                        {
                            self.portrait[i] = !self.portrait[i];
                        }
                    }
                }
            });
            let (w, h) = self.formats();
            if w == 0 || h == 0 {
                ui.colored_label(
                    Color32::GOLD,
                    "Elige destinos de ambos formatos para emitir.",
                );
            }
        } else if self.count() > 1 {
            ui.colored_label(
                GREEN,
                format!("{} destinos · Una sola imagen y orientación", self.count()),
            );
        }
    }
    #[cfg(test)]
    pub fn test_routes(n: usize) -> Self {
        let mut d = Self::default();
        for i in 0..n {
            d.enabled[i] = true;
            d.server[i] = format!("rtmp://127.0.0.1:{}/live", 19485 + i);
            d.key[i] = "test".into();
        }
        d
    }
}
#[test]
fn safe_routes() {
    let mut d = Destinations::test_routes(2);
    assert_eq!(d.failed_names(2), "Twitch");
    assert_eq!(d.url().unwrap().matches("f=flv").count(), 2);
    d.key[1] = "abc|file".into();
    assert!(d.url().is_err());
    d.enabled[1] = false;
    assert_eq!(d.url().unwrap(), "rtmp://127.0.0.1:19485/live/test");
    d.enabled[0] = false;
    assert!(d.url().is_err());
}

#[test]
fn dual_needs_both_formats() {
    let mut d = Destinations::test_routes(2);
    d.dual = true;
    assert!(d.url().is_err());
    d.portrait[1] = true;
    let url = d.url().unwrap();
    assert!(url.contains("select=0,2]rtmp://127.0.0.1:19485"));
    assert!(url.contains("select=1,2]rtmp://127.0.0.1:19486"));
}
