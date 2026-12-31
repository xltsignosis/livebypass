use super::*;
use egui::{Button, Frame, Stroke};

const PANEL: Color32 = Color32::from_rgb(24, 29, 39);
pub fn style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.override_text_color = None;
    v.widgets.inactive.bg_fill = Color32::from_rgb(44, 52, 68);
    v.widgets.inactive.weak_bg_fill = v.widgets.inactive.bg_fill;
    v.widgets.inactive.fg_stroke.color = Color32::from_rgb(215, 223, 237);
    v.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(190, 201, 218);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(62, 75, 94);
    v.selection.bg_fill = Color32::from_rgb(26, 102, 88);
    v.selection.stroke = Stroke::new(1_f32, Color32::WHITE);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(7., 9.);
        s.spacing.button_padding = Vec2::new(10., 7.);
        s.spacing.interact_size.y = 28.;
    });
}
fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(3.);
    ui.label(RichText::new(title).size(12.).strong().color(GREEN));
}
impl Studio {
    pub fn ask_stop(&mut self, exit: bool) {
        if let Some(session) = &mut self.session {
            if session.stop.is_some() {
                self.exit_after_stop |= exit;
            } else if session.rehearsal {
                self.exit_after_stop = exit;
                session.finish();
            } else {
                self.confirm_stop = Some(exit || self.confirm_stop == Some(true));
            }
        }
    }
    pub fn stop_dialog(&mut self, ctx: &egui::Context) {
        let Some(exit) = self.confirm_stop else {
            return;
        };
        let Some(session) = &mut self.session else {
            return;
        };
        let title = if session.live {
            "¿Finalizar el directo?"
        } else {
            "¿Finalizar la grabación?"
        };
        egui::Window::new(title)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                if session.live {
                    ui.label("Se desconectarán todas las plataformas.");
                }
                if session.file.is_some() {
                    ui.label("Se finalizará el archivo MP4.");
                }
                if exit {
                    ui.label("Rust Studio se cerrará al terminar.");
                }
                ui.horizontal(|ui| {
                    if ui.button("Continuar sesión").clicked()
                        || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        self.confirm_stop = None;
                    } else if ui
                        .add(
                            Button::new(if exit {
                                "Finalizar y salir"
                            } else {
                                "Finalizar"
                            })
                            .fill(Color32::from_rgb(166, 46, 68)),
                        )
                        .clicked()
                    {
                        self.exit_after_stop = exit;
                        self.confirm_stop = None;
                        session.finish();
                    }
                });
            });
    }
    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        section(ui, "CAPTURA");
        let selected = if self.deck.current().card {
            ui.label("Cartel · Edita el texto en Escenas");
            false
        } else {
            self.source.ui(ui)
        };
        if selected {
            self.legacy = false;
        }
        let changed = !self.deck.current().card
            && self.source.hwnd != 0
            && ui
                .checkbox(&mut self.legacy, "Captura compatible (GDI)")
                .on_hover_text("Usa este modo si Windows no entrega imagen.")
                .changed();
        if selected || changed {
            self.monitor = None;
            self.texture = None;
            self.dark_since = None;
            self.preview_error.clear();
            self.message.clear();
            self.want_preview = true;
            ui.ctx().request_repaint();
        }
        if self.vertical {
            ui.checkbox(&mut self.crop, "Rellenar el lienzo con un recorte central");
        }
        ui.separator();
        section(ui, "CÁMARA");
        self.camera_controls(ui);
        if self.camera != 0 {
            let scene = &mut self.deck.list[self.deck.active];
            ui.horizontal_wrapped(|ui| {
                use effects::Mask::*;
                ui.selectable_value(&mut scene.mask, Rectangle, "Rectangular");
                ui.selectable_value(&mut scene.mask, Rounded, "Redondeada");
                ui.selectable_value(&mut scene.mask, Circle, "Circular");
            });
            ui.checkbox(&mut scene.shadow, "Sombra suave");
            let border = &mut scene.border;
            ui.horizontal_wrapped(|ui| {
                ui.label("Borde");
                ui.add(egui::Slider::new(&mut border.pixels, 0..=16).suffix(" px"));
                ui.color_edit_button_srgb(&mut border.color);
            });
        }
        ui.separator();
        section(ui, "AUDIO");
        self.application_audio_ui(ui);
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("mic")
                .width((ui.available_width() - 78.).max(100.))
                .truncate()
                .selected_text(&self.mics[self.mic])
                .show_ui(ui, |ui| {
                    for (i, m) in self.mics.iter().enumerate() {
                        ui.selectable_value(&mut self.mic, i, m);
                    }
                });
            if ui
                .button("Buscar")
                .on_hover_text("Actualizar micrófonos")
                .clicked()
            {
                self.mics = audio::microphones();
                self.mic = 0;
            }
        });
        ui.separator();
        self.mix.ui(ui, self.channels(), false, &self.apps);
        section(ui, "SALIDA DE VÍDEO");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.hd, false, "720p");
            ui.selectable_value(&mut self.hd, true, "1080p");
            ui.separator();
            ui.selectable_value(&mut self.nvenc, false, "CPU · x264");
            ui.selectable_value(&mut self.nvenc, true, "GPU · NVENC");
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("FPS");
            ui.spacing_mut().button_padding.x = 8.;
            for i in [1, 2, 3, 0, 4, 5, 6] {
                ui.selectable_value(
                    &mut self.fps_index,
                    i,
                    [30, 15, 24, 25, 48, 50, 60][i].to_string(),
                );
            }
        });
        ui.checkbox(&mut self.full_preview,"Vista previa a resolución completa").on_hover_text("Usa 720p o 1080p incluso si el panel es pequeño. Desactívalo para ajustar el consumo al tamaño de la vista.");
        ui.separator();
        section(ui, "GRABACIÓN DEL DIRECTO");
        self.backup_ui(ui);
        if self.routes.dual {
            ui.weak("Doble lienzo activo. Edita la cámara de cada formato en la vista previa.");
        }
    }
    fn backup_ui(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.record_live, "Guardar una copia MP4 del directo");
        if self.record_live {
            if self.routes.dual {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Guardar");
                    ui.selectable_value(&mut self.record_portrait, false, "Horizontal");
                    ui.selectable_value(&mut self.record_portrait, true, "Vertical");
                });
            }
            let gb = (self.bitrate() + 128) as f32 * 3600. / 8_000_000.;
            ui.weak(format!(
                "Junto a RustStudio.exe · {gb:.1} GB/h aprox. · Misma calidad del directo"
            ));
            self.space.show(ui, Some(self.bitrate() + 128));
        }
    }
    fn summary(&self) -> String {
        let count = self.routes.count();
        let upload = (self.bitrate() + 128) as f32 * count as f32 / 1000.;
        format!(
            "{}  ·  {upload:.1} Mbps aprox.",
            if count == 0 {
                "Sin destinos".into()
            } else {
                self.routes.names()
            }
        )
    }
    fn review_ui(&mut self, ui: &mut egui::Ui) -> bool {
        section(ui, "ANTES DE EMITIR");
        let mut adaptive = !self.fixed_rate;
        ui.checkbox(&mut adaptive,"Bitrate adaptativo").on_hover_text("Reduce la calidad si se acumula vídeo pendiente. El ajuste reconecta solo la plataforma afectada.");
        self.fixed_rate = !adaptive;
        ui.label(self.summary());
        self.backup_ui(ui);
        ui.label(if self.routes.dual {
            "Se enviarán ambos lienzos."
        } else if self.vertical {
            "Salida vertical 9:16"
        } else {
            "Salida horizontal 16:9"
        });
        let error = self
            .routes
            .url()
            .err()
            .or_else(|| self.deck.current().validate_layers().err())
            .or_else(|| {
                if self.deck.current().card {
                    None
                } else {
                    self.source.input().err()
                }
            });
        if let Some(e) = error {
            ui.colored_label(Color32::LIGHT_RED, e);
        }
        if self.scene_silent() {
            ui.colored_label(Color32::GOLD, "La escena inicial saldrá sin audio.");
        }
        if self.camera == 1 {
            ui.colored_label(Color32::GOLD, "La cámara de prueba será visible.");
        }
        if !self.deck.current().card && self.source.hwnd == 0 {
            ui.colored_label(Color32::GOLD, "Se compartirá todo el escritorio.");
        }
        if self.texture.is_none() {
            ui.colored_label(Color32::GOLD, "Comprueba la imagen en la vista previa.");
        }
        if self.black_warning() {
            ui.colored_label(Color32::GOLD, "La fuente parece negra. Revisa la captura.");
        }
        ui.add_enabled(
            error.is_none(),
            Button::new(
                RichText::new("Confirmar e iniciar directo")
                    .strong()
                    .color(Color32::WHITE),
            )
            .fill(Color32::from_rgb(171, 45, 68)),
        )
        .clicked()
    }
    fn black_warning(&self) -> bool {
        self.dark_since
            .is_some_and(|start| start.elapsed() >= Duration::from_secs(2))
    }
    fn live_ui(&mut self, ui: &mut egui::Ui) {
        if self.deck.list.len() > 1 {
            self.scenes_ui(ui);
            ui.separator();
        } else if let Some(note) = self
            .session
            .as_ref()
            .and_then(|s| s.mixer.as_ref())
            .and_then(|m| m.status())
        {
            ui.colored_label(Color32::GOLD, note);
        }
        if let Some(relay) = self.session.as_mut().and_then(|s| s.relay.as_mut()) {
            relay.ui(ui, &mut self.routes);
        }
        let s = self.session.as_ref().unwrap();
        if s.rehearsal {
            ui.colored_label(GREEN, "Ensayo local · Sin publicar ni guardar");
        }
        if let Some(name) = &s.file {
            if s.copy_failed() {
                ui.colored_label(Color32::LIGHT_RED, "Falló la copia MP4. Revisa el disco.");
            } else {
                ui.label(format!(
                    "MP4 · {:.1} MB",
                    s.recording_bytes as f64 / 1_000_000.
                ))
                .on_hover_text(name);
                self.space.show(ui, s.live.then(|| self.bitrate() + 128));
            }
        }
        if self.mixed_audio() {
            section(ui, "MEZCLADOR");
            self.mix.ui(ui, self.channels(), true, &self.apps);
            ui.weak("Salida general");
        }
        section(ui, "RENDIMIENTO");
        self.performance.ui(ui, s, self.fps());
        ui.weak(format!(
            "Fotogramas descartados por FFmpeg · {}",
            s.dropped.load(Ordering::Relaxed)
        ));
        let fps = s.actual_fps.load(Ordering::Relaxed) as f32 / 10.;
        if fps > 0. {
            ui.colored_label(
                if fps < self.fps() as f32 * 0.9 {
                    Color32::GOLD
                } else {
                    GREEN
                },
                format!("Codificación · {fps:.1} de {} FPS", self.fps()),
            );
        }
        if self
            .meter_time
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(120))
        {
            self.meter = s.level.swap(0, Ordering::Relaxed);
            self.meter_time = Some(Instant::now());
        }
        ui.ctx().request_repaint_after(Duration::from_millis(120));
        ui.add(
            egui::ProgressBar::new(self.meter as f32 / 60.)
                .fill(if self.meter >= 58 {
                    Color32::LIGHT_RED
                } else {
                    GREEN
                })
                .text(if self.meter == 0 {
                    "Sin señal".into()
                } else {
                    format!("Audio  {} dBFS", self.meter as i64 - 60)
                }),
        );
        ui.separator();
        let highlight = self.session.as_mut().unwrap().highlight.as_mut();
        if highlight.is_none() {
            ui.weak("Destacados no disponibles. Revisa la carpeta temporal.");
        }
        self.chat.ui(ui, highlight, &mut self.routes, true);
    }
    fn begin(&mut self, mode: Mode, ctx: &egui::Context) {
        self.hide_preview = false;
        self.review = false;
        self.monitor = None;
        self.want_preview = false;
        self.texture = None;
        self.dark_since = None;
        self.store_scene();
        match self.start(mode) {
            Ok(s) => {
                self.performance = Default::default();
                self.watch = Default::default();
                self.log.add(
                    "Sesión",
                    match mode {
                        Mode::Live => "Directo iniciado",
                        Mode::Record => "Grabación iniciada",
                        Mode::Rehearse => "Ensayo iniciado",
                    },
                );
                if s.rehearsal {
                    self.chat.demo()
                } else if self.chat.demo {
                    self.chat.disconnect()
                }
                self.session = Some(s);
                self.message.clear();
                self.meter_time = None;
            }
            Err(msg) => {
                self.log.add("Inicio", msg);
                self.message = msg.into()
            }
        }
        ctx.request_repaint();
    }
    pub fn workspace(&mut self, ctx: &egui::Context, status: &str) {
        if self.confirm_stop.is_none() {
            self.shortcuts(ctx);
        }
        let mut action = None;
        let busy = self.session.is_some();
        egui::TopBottomPanel::top("header")
            .frame(Frame::none().inner_margin(14.).fill(PANEL))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (mark, _) = ui.allocate_exact_size(Vec2::splat(28.), egui::Sense::hover());
                    let p = ui.painter();
                    for (i, h) in [9., 19., 27., 16., 8.].into_iter().enumerate() {
                        p.rect_filled(
                            egui::Rect::from_center_size(
                                mark.center() + egui::vec2(i as f32 * 5.5 - 11., 0.),
                                egui::vec2(3.5, h),
                            ),
                            2.,
                            GREEN,
                        );
                    }
                    ui.label(
                        RichText::new("Rust Studio")
                            .size(23.)
                            .strong()
                            .color(Color32::WHITE),
                    );
                    ui.separator();
                    ui.colored_label(GREEN, status);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(s) = &mut self.session {
                            if s.stop.is_none()
                                && ui
                                    .add_sized(
                                        [145., 36.],
                                        Button::new("Detener").fill(Color32::from_rgb(166, 46, 68)),
                                    )
                                    .clicked()
                            {
                                self.ask_stop(false)
                            }
                        } else {
                            if ui
                                .add_sized(
                                    [160., 36.],
                                    Button::new(
                                        RichText::new(if self.review {
                                            "Cerrar revisión".into()
                                        } else {
                                            format!("Revisar directo ({})", self.routes.count())
                                        })
                                        .color(Color32::BLACK)
                                        .strong(),
                                    )
                                    .fill(GREEN),
                                )
                                .clicked()
                            {
                                self.review = !self.review;
                                if self.review && self.routes.url().is_err() {
                                    self.tab = 1;
                                }
                            }
                            if ui
                                .add_sized([94., 36.], Button::new("Grabar"))
                                .on_hover_text("Guardar una prueba MP4")
                                .clicked()
                            {
                                action = Some(Mode::Record)
                            }
                            if ui
                                .add_sized([94., 36.], Button::new("Ensayar"))
                                .on_hover_text("Probar sin emitir ni guardar vídeo")
                                .clicked()
                            {
                                action = Some(Mode::Rehearse)
                            }
                        }
                    });
                });
            });
        egui::TopBottomPanel::bottom("status")
            .frame(Frame::none().inner_margin(10.).fill(PANEL))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("Diagnóstico").clicked() {
                        self.show_log = true;
                    }
                    if ui.small_button("Atajos").clicked() {
                        self.hotkeys.open = true;
                    }
                    ui.colored_label(GREEN, if self.nvenc { "NVENC" } else { "x264" });
                    ui.separator();
                    if !self.message.is_empty() {
                        ui.label(&self.message);
                    } else if !busy && self.black_warning() {
                        ui.colored_label(
                            Color32::GOLD,
                            "La fuente parece negra. Revisa la ventana o cambia la captura.",
                        );
                    } else if !busy && self.scene_silent() {
                        ui.colored_label(Color32::GOLD, "Sin audio");
                    } else {
                        ui.label(if self.deck.current().card {
                            "Cartel"
                        } else if self.source.hwnd == 0 {
                            "Escritorio completo"
                        } else {
                            "Ventana seleccionada"
                        });
                    }
                    ui.separator();
                    ui.label(self.summary());
                });
            });
        egui::SidePanel::left("controls")
            .default_width(376.)
            .min_width(330.)
            .max_width((ctx.screen_rect().width() * 0.47).max(330.))
            .frame(Frame::none().inner_margin(14.).fill(PANEL))
            .show(ctx, |ui| {
                if busy {
                    if self.confirm_stop.is_some() || self.session.as_ref().unwrap().stop.is_some()
                    {
                        ui.disable();
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("live")
                        .show(ui, |ui| self.live_ui(ui));
                    return;
                }
                if self.review {
                    if self.review_ui(ui) {
                        action = Some(Mode::Live)
                    }
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    for (i, name) in ["Estudio", "Destinos", "Chat", "Escenas"]
                        .iter()
                        .enumerate()
                    {
                        ui.selectable_value(&mut self.tab, i, RichText::new(*name).strong());
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt(("section", self.tab))
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.tab {
                        1 => {
                            if ui.button("Vincular cuentas y chat").clicked() {
                                self.tab = 2;
                            }
                            self.routes.ui(ui)
                        }
                        2 => self.chat.ui(ui, None, &mut self.routes, false),
                        3 => self.scenes_ui(ui),
                        _ => self.settings_ui(ui),
                    });
            });
        if let Some(mode) = action {
            self.begin(mode, ctx);
        }
        self.panel(ctx);
    }
}

#[test]
fn layout_sizes() {
    for size in [[830., 590.], [1160., 750.]] {
        let ctx = egui::Context::default();
        style(&ctx);
        let mut app = Studio {
            cameras: vec!["Sin cámara".into()],
            mics: vec!["Sin micrófono".into()],
            ..Default::default()
        };
        for tab in [0, 1, 2, 3, 0] {
            app.tab = tab;
            app.review = tab == 1;
            app.vertical = tab == 2;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| app.workspace(ctx, "En espera"));
            assert!(!out.shapes.is_empty());
            for expected in [
                "Rust Studio",
                "Ensayar",
                "Grabar",
                "Activar vista previa",
                "Vista previa",
                "Destinos",
                "Escenas",
            ] {
                let visible = out.shapes.iter().any(|paint| {
                    let egui::Shape::Text(t) = &paint.shape else {
                        return false;
                    };
                    if t.galley.text() != expected {
                        return false;
                    }
                    let bounds = egui::Rect::from_min_size(t.pos, t.galley.size());
                    paint.clip_rect.expand(2.).contains_rect(bounds)
                        && bounds.right() <= size[0]
                        && bounds.bottom() <= size[1]
                });
                assert!(visible, "No se ve {expected} con {size:?} y pestaña {tab}");
            }
        }
    }
}
