use super::*;

pub struct Destinations {
    enabled: [bool; 4],
    server: [String; 4],
    key: [String; 4],
    selected: usize,
}
impl Default for Destinations {
    fn default() -> Self {
        Self {
            enabled: [true, false, false, false],
            server: SERVERS.map(String::from),
            key: Default::default(),
            selected: 0,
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
    pub fn url(&self) -> Result<String, &'static str> {
        let mut urls = Vec::new();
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
            if urls.contains(&u) {
                return Err("Hay destinos duplicados. Revisa sus claves.");
            }
            urls.push(u);
        }
        match urls.len() {
            0 => Err("Activa al menos un destino."),
            1 => Ok(urls.remove(0)),
            _ => Ok(urls
                .into_iter()
                .map(|url| format!("[f=flv:onfail=ignore]{url}"))
                .collect::<Vec<_>>()
                .join("|")),
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.strong("Destinos del directo");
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
        ui.add(
            egui::TextEdit::singleline(&mut self.server[i])
                .password(true)
                .hint_text("Servidor RTMP o RTMPS")
                .desired_width(f32::INFINITY),
        );
        ui.add(
            egui::TextEdit::singleline(&mut self.key[i])
                .password(true)
                .hint_text(format!("Clave de {}", SERVICES[i]))
                .desired_width(f32::INFINITY),
        );
        if self.count() > 1 {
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
