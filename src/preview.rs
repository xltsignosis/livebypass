use super::*;
use std::{io::Read, sync::Mutex};
pub type Picture = Arc<PreviewBuffer>;
#[derive(Default)]
pub struct PreviewBuffer {
    paused: std::sync::atomic::AtomicBool,
    latest: Mutex<Option<egui::ColorImage>>,
    #[cfg(test)]
    pub frames: AtomicU64,
}
impl PreviewBuffer {
    pub fn pause(&self, paused: bool) {
        if self.paused.swap(paused, Ordering::AcqRel) != paused && paused {
            self.latest.lock().unwrap().take();
        }
    }
    pub fn lock(
        &self,
    ) -> std::sync::LockResult<std::sync::MutexGuard<'_, Option<egui::ColorImage>>> {
        self.latest.lock()
    }
}

// Use the same dimensions for the filter graph, raw frame reader and UI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub width: usize,
    pub height: usize,
    pub camera_height: usize,
    pub extra: usize,
}
impl Layout {
    fn size(self) -> [usize; 2] {
        [self.width + self.extra, self.height + self.camera_height]
    }
    fn cut(self) -> f32 {
        self.height as f32 / self.size()[1] as f32
    }
}
impl Studio {
    pub fn layout(&self, monitor: bool, dual: bool) -> Layout {
        let max_width = if self.hd { 1920 } else { 1280 };
        let target = if self.full_preview {
            max_width
        } else {
            self.preview_width.clamp(960, max_width)
        };
        let (width, height) = if self.vertical && !dual {
            (target * 9 / 16, target)
        } else {
            (target, target * 9 / 16)
        };
        let short = |n: usize| ((n * 9 + 16) / 32) * 2;
        Layout {
            width,
            height,
            camera_height: if monitor && self.camera != 0 {
                short(width)
            } else {
                0
            },
            extra: if dual { short(height) } else { 0 },
        }
    }
}
#[test]
#[ignore = "Vista previa con webcam lenta y escritorio a 60 FPS"]
fn slow_camera_preview() {
    let app = Studio {
        camera: 2,
        cameras: vec!["Off".into(), "Demo".into(), "test:slow".into()],
        fps_index: 6,
        ..Default::default()
    };
    let monitor = app.monitor().unwrap();
    let start = Instant::now();
    while monitor.image.frames.load(Ordering::Relaxed) < 60 {
        assert!(start.elapsed() < Duration::from_secs(8));
        thread::sleep(Duration::from_millis(50));
    }
    let before = monitor.image.frames.load(Ordering::Relaxed);
    thread::sleep(Duration::from_secs(3));
    let frames = monitor.image.frames.load(Ordering::Relaxed) - before;
    assert!(frames > 150, "{frames} capturados en tres segundos");
    assert!((80..=120).contains(
        &monitor
            .camera
            .as_ref()
            .unwrap()
            .camera_rate
            .load(Ordering::Relaxed)
    ));
}
pub fn read(child: &mut Child, layout: Layout, ctx: Option<egui::Context>) -> Picture {
    let mut stream = child.stdout.take().unwrap();
    let image = Picture::default();
    let dst = image.clone();
    thread::spawn(move || {
        let size = layout.size();
        let mut buf = vec![0; size[0] * size[1] * 3];
        while stream.read_exact(&mut buf).is_ok() {
            // Keep draining stdout even while hidden so encoding cannot stall.
            if dst.paused.load(Ordering::Acquire) {
                continue;
            }
            let frame = egui::ColorImage::from_rgb(size, &buf);
            {
                let mut latest = dst.lock().unwrap();
                if dst.paused.load(Ordering::Acquire) {
                    continue;
                }
                *latest = Some(frame);
            }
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
    camera: Option<crate::capture::Capture>,
    _capture: Option<crate::capture::Capture>,
    started: Instant,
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
    pub fn video(
        &self,
        c: &mut Command,
        monitor: bool,
        dual: bool,
        render: bool,
    ) -> Result<Option<crate::capture::Capture>, &'static str> {
        let mut camera = None;
        let fps = self.fps();
        let layout = self.layout(monitor, dual);
        let size = format!("{}:{}", layout.width, layout.height);
        let mut graph = format!("[0:v]{},fps={fps}", self.filter(self.vertical));
        let caption = chat::Highlight::filter(c, fps);
        if self.camera > 0 {
            if self.camera == 1 {
                c.args([
                    "-re",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("testsrc2=size=640x360:rate={fps}"),
                ]);
            } else if cfg!(test)
                && !self.cameras.get(self.camera).is_some_and(|name| {
                    name == "test:slow"
                        || std::env::var("LIVEBYPASS_TEST_CAMERA").as_ref() == Ok(name)
                })
            {
                c.args(["-re", "-f", "lavfi", "-i", "color=red:size=640x480:rate=30"]);
            } else {
                camera = Some(self.webcam(c, &self.cameras[self.camera], monitor, dual)?);
            }
        }
        let camera_index = if monitor || render { 1 } else { 2 };
        let inputs = self.deck.current().layer_inputs(
            c,
            camera_index + usize::from(self.camera > 0),
            dual,
            fps,
        );
        if !dual {
            graph.insert_str(0, &inputs);
            self.deck
                .current()
                .overlay_layers(&mut graph, "single", self.vertical, self.hd);
        }
        if dual {
            graph = format!("{inputs}[0:v]fps={fps},split=2[wide_in][tall_in];");
            if self.camera > 0 {
                let idx = camera_index;
                graph.push_str(&format!(
                    "[{idx}:v]setpts=PTS-STARTPTS,split=2[wide_camera][tall_camera];"
                ));
            }
            for (vertical, name, output, dimensions, position) in [
                (false, "wide", "main", size.clone(), self.placement),
                (
                    true,
                    "tall",
                    "portrait",
                    format!("{}:{}", layout.extra, layout.height),
                    self.portrait_placement,
                ),
            ] {
                graph.push_str(&format!("[{name}_in]{}", self.filter(vertical)));
                self.deck
                    .current()
                    .overlay_layers(&mut graph, name, vertical, self.hd);
                if self.camera > 0 {
                    graph.push_str(&self.deck.current().compose(
                        name,
                        &format!("{name}_camera"),
                        position.pixels(vertical, self.hd),
                        render,
                    ));
                }
                if render {
                    graph.push_str(&format!("[{name}_out];"));
                    continue;
                }
                graph.push_str(&format!(",{caption},split=2[{output}][{name}_small];[{name}_small]scale={dimensions}:flags=bicubic,setsar=1[{name}_preview];"));
            }
            if render {
                graph.push_str("[tall_out]transpose=clock[rot];[wide_out][rot]hstack=inputs=2");
            } else {
                graph.push_str("[wide_preview][tall_preview]hstack=inputs=2");
            }
        } else if self.camera > 0 {
            let idx = camera_index;
            let position = if self.vertical {
                self.portrait_placement
            } else {
                self.placement
            };
            if monitor {
                let (w, h) = (layout.width, layout.camera_height);
                graph.push_str(&format!("[base];[{idx}:v]setpts=PTS-STARTPTS,scale={w}:{h}:force_original_aspect_ratio=increase:force_divisible_by=2,crop={w}:{h},setsar=1[cam];[base]"));
            } else {
                graph.push_str(&self.deck.current().compose(
                    "single",
                    &format!("{idx}:v"),
                    position.pixels(self.vertical, self.hd),
                    render,
                ));
            }
        }
        if render {
            graph.push_str(",format=yuv420p[render]");
            c.args([
                "-filter_complex_threads",
                "2",
                "-filter_complex",
                &graph,
                "-map",
                "[render]",
                "-c:v",
                "rawvideo",
                "-threads",
                "1",
                "-f",
                "rawvideo",
                "pipe:1",
            ]);
            return Ok(camera);
        }
        if !monitor {
            if !dual {
                graph.push_str(&format!(",{caption},split=2[main][small];[small]null"));
            }
            // End the second output on WASAPI EOF too. The clock is entirely outside the picture.
            if self.mixed_audio() {
                graph.push_str(&format!("[view];[1:a]showwaves=s=16x16:r={fps}[clock];[view][clock]overlay=x=W:y=H:shortest=1"));
            }
        }

        if dual {
            graph.push_str(",format=rgb24[preview]");
        } else if monitor && self.camera > 0 {
            graph.push_str(&format!("scale={size}:flags=bicubic[screen];[screen][cam]vstack=inputs=2,fps={fps},format=rgb24[preview]"));
        } else {
            graph.push_str(&format!(
                ",scale={size}:flags=bicubic,format=rgb24[preview]"
            ));
        }
        c.args(["-filter_complex_threads", "2", "-filter_complex", &graph]);
        Ok(camera)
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
        self.deck.current().validate_layers()?;
        let mut c = ff();
        c.args(["-loglevel", "error", "-threads", "1"]);
        let capture = self.capture_input(&mut c)?;
        let camera = self.video(&mut c, true, false, false)?;
        Self::output(&mut c);
        let mut child = c
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "No se pudo abrir la vista previa.")?;
        if let Some(window) = &capture {
            let _ = window.client.send(child.id());
        }
        if let Some(cam) = &camera {
            let _ = cam.client.send(child.id());
        }
        let image = read(&mut child, self.layout(true, false), self.repaint.clone());
        Ok(Monitor {
            camera,
            child,
            image,
            _capture: capture,
            started: Instant::now(),
        })
    }
    pub fn camera_controls(&mut self, ui: &mut egui::Ui) {
        egui::ComboBox::from_id_salt("cam")
            .width(ui.available_width())
            .truncate()
            .selected_text(&self.cameras[self.camera])
            .show_ui(ui, |ui| {
                for (i, name) in self.cameras.iter().enumerate() {
                    if ui.selectable_value(&mut self.camera, i, name).changed() && i > 0 {
                        self.want_preview = true;
                    }
                }
            });
        if self.cameras.len() == 2 {
            ui.weak("Windows no detectó una cámara.");
        }
        if let Some(cam) = self.monitor.as_ref().and_then(|m| m.camera.as_ref()) {
            let rate = cam.camera_rate.load(Ordering::Relaxed);
            if rate > 0 {
                ui.weak(format!(
                    "Webcam · {:.1} FPS  ·  Salida · {} FPS",
                    rate as f64 / 10.,
                    self.fps()
                ));
            }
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
                if self.vertical {
                    self.portrait_placement = Default::default();
                } else {
                    self.placement = Default::default();
                }
            }
        });
    }
    pub fn panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().frame(egui::Frame::none().inner_margin(18.).fill(Color32::from_rgb(14,17,24))).show(ctx,|ui|{
        let busy=self.session.is_some();
        ui.horizontal_wrapped(|ui|{
        ui.heading("Vista previa");
        if busy {
            if ui.button(if self.hide_preview {"Mostrar vídeo"}else{"Ocultar vídeo"}).on_hover_text("Reduce el trabajo de la interfaz sin cambiar la salida.").clicked(){
                self.hide_preview=!self.hide_preview;
            }
        }
        if !busy{
            ui.separator();
            ui.selectable_value(&mut self.vertical,false,"16:9  Horizontal");
            ui.selectable_value(&mut self.vertical,true,"9:16  Vertical");
        }});
        if self.editing && !busy && self.camera>0{ui.colored_label(GREEN,"Arrastra para mover · Esquinas para ajustar · Flechas para afinar · Mayús para mover libremente");}
                if !busy{
                    let w=ui.available_width();
                    let h=(ui.available_height()-110.).max(150.);
                    let long=if self.vertical{h.min(w*16./9.)}else{w.min(h*16./9.)};
                    let target=((long*ctx.pixels_per_point()/32.).ceil() as usize*32).clamp(960,1920);
                    if !ctx.input(|i|i.pointer.any_down())||self.preview_width==0{self.preview_width=target;}
                }
                let settings = (
                    self.vertical,
                    self.hd,
                    self.crop,
                    self.camera,
                    self.fps_index,
                    self.source.hwnd,self.layout(true,false).width,
                );
                if self.monitor.is_some() && self.settings != settings {
                    self.monitor = None;
                    self.texture = None;
                    self.want_preview = true;
                }
                self.settings = settings;
                if !busy && self.want_preview && ui.button("Cerrar vista previa").clicked(){self.want_preview=false;}
                if self.camera == 0 || !self.want_preview || busy {
                    self.editing = false;
                }
                if !self.want_preview || busy {
                    self.monitor = None;
                } else if self.monitor.is_none() {
                    match self.monitor() {
                        Ok(m) => {self.monitor = Some(m);self.preview_error.clear();},
                        Err(e) => {
                            self.want_preview = false;
                            self.preview_error = e.into();
                        }
                    }
                }
                let hidden=(busy && self.hide_preview) || ctx.input(|i|i.viewport().minimized==Some(true));
                if let Some(m)=self.monitor.as_mut(){
                    if hidden || m.image.paused.load(Ordering::Acquire){m.started=Instant::now();}
                }
                if self
                    .monitor
                    .as_mut()
                    .is_some_and(|m| m.camera.as_ref().is_some_and(capture::Capture::stopped) || matches!(m.child.try_wait(), Ok(Some(_))) || (self.texture.is_none() && m.started.elapsed()>Duration::from_secs(9) && m.image.lock().unwrap().is_none()))
                {
                    self.monitor = None;
                    self.want_preview = false;
                    self.preview_error = if self.source.hwnd!=0{"No llegó imagen. Restaura la ventana o cambia el modo de captura. Si usas cámara, revisa sus permisos."}else{"No llegó imagen. Revisa la captura y la cámara."}.into();
                }
                if !busy && !self.preview_error.is_empty(){ui.colored_label(Color32::GOLD,&self.preview_error);}
                let dual=self.session.as_ref().is_some_and(|s|s.dual);
                let layout=self.layout(!busy,dual);
                let picture = self
                    .session
                    .as_ref()
                    .map(|s| &s.image)
                    .or_else(|| self.monitor.as_ref().map(|m| &m.image));
                if let Some(pic)=picture {pic.pause(hidden);}
                if hidden {
                    self.texture=None;
                    ui.centered_and_justified(|ui|ui.weak("Vista previa oculta · La salida continúa"));
                    return;
                }
                if let Some(pic) = picture {
                    // Also detect a failed capture when no frames arrive.
                    ctx.request_repaint_after(Duration::from_millis(500));
                    // Release the frame slot before the GPU upload so a slow UI
                    // cannot hold up the FFmpeg output reader.
                    let next=pic.lock().unwrap().take();
                    if let Some(img) = next {
                        if !busy {
                    if is_black(&img,layout){self.dark_since.get_or_insert_with(Instant::now);}else{self.dark_since=None;}
                }
                        if let Some(t) = &mut self.texture {
                            t.set(img, Default::default());
                        } else {
                            self.texture =
                                Some(ctx.load_texture("preview", img, Default::default()));
                        }
                    }
                } else {
                    self.texture = None;self.dark_since=None;
                }
                ui.add_space(8.);

                if dual {
                    ui.colored_label(GREEN, "Horizontal 16:9     |     Vertical 9:16");
                }
                let ratio=(layout.width+layout.extra) as f32/layout.height as f32;
                let width = ui
                    .available_width()
                    .min((ui.available_height() - 70.).max(150.) * ratio);
                let preparing = picture.is_some();
                ui.add_space(((ui.available_height()-width/ratio-55.)*0.5).max(0.));
                ui.vertical_centered(|ui| {
                    let (rect, _) = ui
                        .allocate_exact_size(Vec2::new(width, width / ratio), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 6., Color32::BLACK);
                    if let Some(t) = &self.texture {
                        let stacked = !busy && self.camera > 0;
                        let cut=layout.cut();
                        ui.painter().image(
                            t.id(),
                            rect,
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., cut)),
                            Color32::WHITE,
                        );
                        if stacked {
                            (if self.vertical {
                                &mut self.portrait_placement
                            } else {
                                &mut self.placement
                            })
                            .paint(
                                ui,
                                rect,
                                t.id(),
                                egui::Rect::from_min_max(egui::pos2(0., cut), egui::pos2(1., 1.)),
                                self.editing,
                                self.deck.current(),
                                if self.vertical {if self.hd {1080.} else {720.}} else if self.hd {1920.} else {1280.},
                            );
                        }
                    } else {
                        let p=ui.painter_at(rect);
                        p.rect_filled(rect,6.,Color32::from_rgb(20,25,34));
                        let grid=Color32::from_rgb(38,45,56);
                        for x in (0..rect.width() as usize).step_by(20){
                            for y in (0..rect.height() as usize).step_by(20){
                                p.circle_filled(rect.min+egui::vec2(x as f32+10.,y as f32+10.),1.,grid);
                            }
                        }
                        p.rect_stroke(rect.shrink(1.),6.,(1.,Color32::from_rgb(48,57,71)));
                        if preparing{
                            p.text(rect.center(),egui::Align2::CENTER_CENTER,"Preparando vídeo…",egui::FontId::proportional(15.),Color32::LIGHT_GRAY);
                        }else{
                            let button=egui::Rect::from_center_size(rect.center(),egui::vec2(182_f32.min(rect.width()-8.),40.));
                            let response=ui.interact(button,ui.id().with("play"),egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                            p.rect_filled(button,8.,if response.hovered(){Color32::from_rgb(42,83,79)}else{Color32::from_rgb(31,54,57)});
                            p.rect_stroke(button,8.,(1.,Color32::from_rgb(59,126,111)));
                            let origin=button.left_center()+egui::vec2(21.,0.);
                            p.add(egui::Shape::convex_polygon(vec![origin+egui::vec2(-4.,-6.),origin+egui::vec2(6.,0.),origin+egui::vec2(-4.,6.)],GREEN,egui::Stroke::NONE));
                            p.text(button.center()+egui::vec2(9.,0.),egui::Align2::CENTER_CENTER,"Activar vista previa",egui::FontId::proportional(14.),GREEN);
                            if response.clicked(){self.want_preview=true;ctx.request_repaint();}
                        }
                    }
                    ui.add_space(8.);
                    ui.label(format!(
                        "Salida {}p    /    {} FPS    /    Vista {} × {}",
                        if self.hd { 1080 } else { 720 },
                        self.fps(),layout.width+layout.extra,layout.height
                    ));
                });
            });
    }
}

fn is_black(image: &egui::ColorImage, layout: Layout) -> bool {
    // Ignore the extra camera texture stacked below the source in editor mode.
    image
        .pixels
        .iter()
        .take(layout.width * layout.height)
        .step_by(131)
        .all(|p| p.r() < 10 && p.g() < 10 && p.b() < 10)
}
#[test]
fn black_screen_check() {
    let layout = Studio {
        camera: 1,
        ..Default::default()
    }
    .layout(true, false);
    let mut image = egui::ColorImage::new(layout.size(), Color32::BLACK);
    image.pixels[layout.width * layout.height..].fill(Color32::WHITE);
    assert!(is_black(&image, layout));
    image.pixels[..layout.width * layout.height].fill(GREEN);
    assert!(!is_black(&image, layout));
}

#[test]
fn preview_dimensions() {
    let mut app = Studio {
        hd: true,
        full_preview: true,
        ..Default::default()
    };
    assert_eq!(app.layout(true, false).size(), [1920, 1080]);
    app.vertical = true;
    assert_eq!(app.layout(false, false).size(), [1080, 1920]);
    app.camera = 1;
    assert_eq!(app.layout(true, false).size(), [1080, 2528]);
    app.full_preview = false;
    app.preview_width = 1152;
    assert_eq!(app.layout(true, false).size(), [648, 1516]);
    assert_eq!(app.layout(false, true).size(), [1516, 648]);
}
