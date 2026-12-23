use super::*;
use std::{io::Read, sync::Mutex};
pub type Picture = Arc<PreviewBuffer>;
#[derive(Default)]
pub struct PreviewBuffer {
    latest: Mutex<Option<egui::ColorImage>>,
    #[cfg(test)]
    pub frames: AtomicU64,
}
impl PreviewBuffer {
    pub fn lock(
        &self,
    ) -> std::sync::LockResult<std::sync::MutexGuard<'_, Option<egui::ColorImage>>> {
        self.latest.lock()
    }
}

pub fn read(
    child: &mut Child,
    portrait: bool,
    stacked: bool,
    ctx: Option<egui::Context>,
) -> Picture {
    let mut stream = child.stdout.take().unwrap();
    let image = Picture::default();
    let dst = image.clone();
    thread::spawn(move || {
        let mut size = if portrait { [288, 512] } else { [512, 288] };
        if stacked {
            size[1] += size[0] * 9 / 16;
        }
        let mut buf = vec![0; size[0] * size[1] * 3];
        while stream.read_exact(&mut buf).is_ok() {
            let frame = egui::ColorImage::from_rgb(size, &buf);
            *dst.lock().unwrap() = Some(frame);
            #[cfg(test)]
            dst.frames.fetch_add(1, Ordering::Relaxed);
            if let Some(ctx) = &ctx {
                ctx.request_repaint();
            }
        }
    });
    image
}
pub struct Monitor {
    pub child: Child,
    pub image: Picture,
}
impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Studio {
    pub fn video(&self, c: &mut Command, filter: &str, monitor: bool) {
        let fps = self.fps();
        let mut graph = format!("[0:v]{filter},fps={fps}");
        if self.camera > 0 {
            let idx = if monitor {
                1
            } else if self.desktop && self.mic != 0 {
                3
            } else {
                2
            };
            if self.camera == 1 {
                c.args([
                    "-re",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("testsrc2=size=640x360:rate={fps}"),
                ]);
            } else if cfg!(test) {
                c.args(["-re", "-f", "lavfi", "-i", "color=red:size=640x480:rate=30"]);
            } else {
                c.args([
                    "-rtbufsize",
                    "16M",
                    "-f",
                    "dshow",
                    "-i",
                    &format!("video={}", self.cameras[self.camera]),
                ]);
            }
            let (x, y, w, h) = self.placement.pixels(self.vertical, self.hd);
            let (w, h) = if monitor {
                if self.vertical {
                    (288, 162)
                } else {
                    (512, 288)
                }
            } else {
                (w, h)
            };
            graph.push_str(&format!("[base];[{idx}:v]setpts=PTS-STARTPTS,scale={w}:{h}:force_original_aspect_ratio=increase:force_divisible_by=2,crop={w}:{h},setsar=1[cam];[base]"));
            if !monitor {
                graph.push_str(&format!("[cam]overlay={x}:{y}:eof_action=pass"));
            }
        }
        if !monitor {
            graph.push_str(",split=2[main][small];[small]null");
            // End the second output on WASAPI EOF too. The clock is entirely outside the picture.
            if self.desktop {
                graph.push_str(&format!("[view];[1:a]showwaves=s=16x16:r={fps}[clock];[view][clock]overlay=x=W:y=H:shortest=1"));
            }
        }
        let size = if self.vertical { "288:512" } else { "512:288" };
        if monitor && self.camera > 0 {
            graph.push_str(&format!("scale={size}:flags=fast_bilinear[screen];[screen][cam]vstack=inputs=2,fps={fps},format=rgb24[preview]"));
        } else {
            graph.push_str(&format!(
                ",scale={size}:flags=fast_bilinear,format=rgb24[preview]"
            ));
        }
        c.args(["-filter_complex_threads", "2", "-filter_complex", &graph]);
    }
    pub fn output(c: &mut Command) {
        c.args([
            "-map",
            "[preview]",
            "-c:v",
            "rawvideo",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ]);
    }
    pub fn monitor(&self) -> Result<Monitor, &'static str> {
        let mut c = ff();
        c.args([
            "-loglevel",
            "error",
            "-threads",
            "1",
            "-f",
            "gdigrab",
            "-framerate",
            &self.fps().to_string(),
            "-i",
            "desktop",
        ]);
        self.video(&mut c, &self.filter(), true);
        Self::output(&mut c);
        let mut child = c
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "No se pudo abrir la vista previa.")?;
        let image = read(
            &mut child,
            self.vertical,
            self.camera > 0,
            self.repaint.clone(),
        );
        Ok(Monitor { child, image })
    }
    pub fn panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("preview")
            .default_width(450.)
            .min_width(300.)
            .max_width((ctx.screen_rect().width() - 480.).max(300.))
            .frame(
                egui::Frame::none()
                    .inner_margin(18.)
                    .fill(Color32::from_rgb(24, 30, 43)),
            )
            .show(ctx, |ui| {
                ui.heading("Vista previa");
                ui.add_space(10.);
                let busy = self.session.is_some();
                ui.add_enabled_ui(!busy, |ui| {
                    ui.label("Cámara sobre el vídeo");
                    egui::ComboBox::from_id_salt("cam")
                        .width(ui.available_width())
                        .selected_text(&self.cameras[self.camera])
                        .show_ui(ui, |ui| {
                            for (i, name) in self.cameras.iter().enumerate() {
                                ui.selectable_value(&mut self.camera, i, name);
                            }
                        });
                    if self.cameras.len() == 2 {
                        ui.weak("Windows no detectó una cámara.");
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Buscar cámaras").clicked() {
                            self.cameras = devices("video");
                            self.camera = 0;
                        }
                        if ui
                            .add_enabled(
                                self.camera > 0,
                                egui::Button::new(if self.editing {
                                    "Listo"
                                } else {
                                    "Editar cámara"
                                }),
                            )
                            .clicked()
                        {
                            self.editing = !self.editing;
                            self.want_preview = true;
                        }
                        if self.editing && ui.button("Restablecer").clicked() {
                            self.placement = Default::default();
                        }
                    });
                    if self.editing {
                        ui.colored_label(
                            GREEN,
                            "Arrastra el marco para moverlo o una esquina para cambiar el tamaño.",
                        );
                    }
                });
                ui.add_space(12.);
                let settings = (
                    self.vertical,
                    self.hd,
                    self.crop,
                    self.camera,
                    self.fps_index,
                );
                if self.monitor.is_some() && self.settings != settings {
                    self.monitor = None;
                    self.texture = None;
                    self.want_preview = true;
                }
                self.settings = settings;
                if !busy
                    && ui
                        .button(if self.want_preview {
                            "Cerrar vista previa"
                        } else {
                            "Ver antes de emitir"
                        })
                        .clicked()
                {
                    self.want_preview = !self.want_preview;
                }
                if self.camera == 0 || !self.want_preview || busy {
                    self.editing = false;
                }
                if !self.want_preview || busy {
                    self.monitor = None;
                } else if self.monitor.is_none() {
                    match self.monitor() {
                        Ok(m) => self.monitor = Some(m),
                        Err(e) => {
                            self.want_preview = false;
                            self.message = e.into();
                        }
                    }
                }
                if self
                    .monitor
                    .as_mut()
                    .is_some_and(|m| matches!(m.child.try_wait(), Ok(Some(_))))
                {
                    self.monitor = None;
                    self.want_preview = false;
                    self.message =
                        "Revisa los permisos de cámara o cierra otras aplicaciones que la usen."
                            .into();
                }
                let picture = self
                    .session
                    .as_ref()
                    .map(|s| &s.image)
                    .or_else(|| self.monitor.as_ref().map(|m| &m.image));
                if let Some(pic) = picture {
                    // Also detect a failed capture when no frames arrive.
                    ctx.request_repaint_after(Duration::from_millis(500));
                    if let Some(img) = pic.lock().unwrap().take() {
                        if let Some(t) = &mut self.texture {
                            t.set(img, Default::default());
                        } else {
                            self.texture =
                                Some(ctx.load_texture("preview", img, Default::default()));
                        }
                    }
                } else {
                    self.texture = None;
                }
                ui.add_space(8.);
                let ratio = if self.vertical { 9. / 16. } else { 16. / 9. };
                let width = ui
                    .available_width()
                    .min((ui.available_height() - 70.).max(150.) * ratio);
                let preparing = picture.is_some();
                ui.vertical_centered(|ui| {
                    let (rect, _) = ui
                        .allocate_exact_size(Vec2::new(width, width / ratio), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 6., Color32::BLACK);
                    if let Some(t) = &self.texture {
                        let stacked = !busy && self.camera > 0;
                        let cut = if stacked {
                            if self.vertical {
                                512. / 674.
                            } else {
                                0.5
                            }
                        } else {
                            1.
                        };
                        ui.painter().image(
                            t.id(),
                            rect,
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., cut)),
                            Color32::WHITE,
                        );
                        if stacked {
                            self.placement.paint(
                                ui,
                                rect,
                                t.id(),
                                egui::Rect::from_min_max(egui::pos2(0., cut), egui::pos2(1., 1.)),
                                self.editing,
                            );
                        }
                    } else {
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            if preparing {
                                "Preparando vídeo…"
                            } else {
                                "Vista previa apagada"
                            },
                            egui::FontId::proportional(15.),
                            Color32::GRAY,
                        );
                    }
                    ui.label(format!(
                        "Salida {}p · Vista previa y vídeo a {} FPS",
                        if self.hd { 1080 } else { 720 },
                        self.fps()
                    ));
                });
            });
    }
}
