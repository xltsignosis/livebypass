use super::*;
use egui::{CursorIcon, Rect, Sense};

// Position is a fraction of the remaining space, so a change in aspect ratio
// preserves alignment to the edges. Width is relative to the whole canvas.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub width: f32,
}
impl Default for Placement {
    fn default() -> Self {
        Self {
            x: 0.975,
            y: 0.96,
            width: 0.23,
        }
    }
}
impl Placement {
    fn rect(self, canvas: Rect) -> Rect {
        let size = Vec2::new(1., 9. / 16.) * self.width * canvas.width();
        Rect::from_min_size(
            canvas.min + (canvas.size() - size) * Vec2::new(self.x, self.y),
            size,
        )
    }
    pub fn pixels(self, vertical: bool, hd: bool) -> (u32, u32, u32, u32) {
        let (mut w, mut h) = if hd { (1920, 1080) } else { (1280, 720) };
        if vertical {
            std::mem::swap(&mut w, &mut h);
        }
        let width = ((w as f32 * self.width / 2.).round() as u32) * 2;
        let height = ((width as f32 * 9. / 32.).round() as u32) * 2;
        let x = (((w - width) as f32 * self.x / 2.).round() as u32) * 2;
        let y = (((h - height) as f32 * self.y / 2.).round() as u32) * 2;
        (x, y, width, height)
    }
    fn set_rect(&mut self, canvas: Rect, rect: Rect) {
        let space = canvas.size() - rect.size();
        self.width = (rect.width() / canvas.width()).clamp(0.12, 1.);
        self.x = ((rect.left() - canvas.left()) / space.x.max(0.01)).clamp(0., 1.);
        self.y = ((rect.top() - canvas.top()) / space.y.max(0.01)).clamp(0., 1.);
    }
    fn snap(&mut self, canvas: Rect) {
        let space = canvas.size() - self.rect(canvas).size();
        for (v, range) in [(&mut self.x, space.x), (&mut self.y, space.y)] {
            if range <= 0. {
                continue;
            }
            let target = (*v * 2.).round() * 0.5;
            if (*v - target).abs() * range <= 6. {
                *v = target
            }
        }
    }
    fn resized(canvas: Rect, anchor: egui::Pos2, point: egui::Pos2, dir: Vec2) -> Rect {
        let limit = Vec2::new(
            if dir.x > 0. {
                canvas.right() - anchor.x
            } else {
                anchor.x - canvas.left()
            },
            if dir.y > 0. {
                canvas.bottom() - anchor.y
            } else {
                anchor.y - canvas.top()
            },
        );
        let axis = dir * Vec2::new(1., 9. / 16.);
        let max = limit.x.min(limit.y * 16. / 9.).max(0.);
        let width = ((point - anchor).dot(axis) / axis.length_sq())
            .clamp((canvas.width() * 0.12).min(max), max);
        Rect::from_two_pos(anchor, anchor + axis * width)
    }
    pub fn paint(
        &mut self,
        ui: &mut egui::Ui,
        canvas: Rect,
        tex: egui::TextureId,
        uv: Rect,
        edit: bool,
        scene: &scenes::Scene,
        output_width: f32,
    ) {
        let r = self.rect(canvas);
        if edit {
            let id = ui.id().with("camera");
            let body = ui
                .interact(r, id, Sense::drag())
                .on_hover_cursor(CursorIcon::Grab);
            if !ui.ctx().wants_keyboard_input() && !body.dragged() {
                let delta = ui.input(|i| {
                    let key = |k| i.key_pressed(k) as u8 as f32;
                    Vec2::new(
                        key(egui::Key::ArrowRight) - key(egui::Key::ArrowLeft),
                        key(egui::Key::ArrowDown) - key(egui::Key::ArrowUp),
                    ) * (if i.modifiers.shift { 10. } else { 1. })
                });
                if delta != Vec2::ZERO {
                    self.set_rect(canvas, r.translate(delta));
                }
            }
            if body.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                let origin = if body.drag_started() {
                    ui.data_mut(|d| d.insert_temp(id.with("start"), r));
                    r
                } else {
                    ui.data(|d| d.get_temp::<Rect>(id.with("start")))
                        .unwrap_or(r)
                };
                let delta =
                    ui.input(
                        |i| match (i.pointer.press_origin(), i.pointer.interact_pos()) {
                            (Some(p), Some(q)) => q - p,
                            _ => Vec2::ZERO,
                        },
                    );
                self.set_rect(canvas, origin.translate(delta));
                if !ui.input(|i| i.modifiers.shift) {
                    self.snap(canvas);
                    if self.x == 0.5 {
                        ui.painter()
                            .vline(canvas.center().x, canvas.y_range(), (1., GREEN));
                    }
                    if self.y == 0.5 {
                        ui.painter()
                            .hline(canvas.x_range(), canvas.center().y, (1., GREEN));
                    }
                }
            }
            let corners = [
                r.left_top(),
                r.right_top(),
                r.right_bottom(),
                r.left_bottom(),
            ];
            for (i, p) in corners.iter().enumerate() {
                let handle = ui
                    .interact(
                        Rect::from_center_size(*p, Vec2::splat(16.)),
                        id.with(i),
                        Sense::drag(),
                    )
                    .on_hover_cursor(if i % 2 == 0 {
                        CursorIcon::ResizeNwSe
                    } else {
                        CursorIcon::ResizeNeSw
                    });
                if handle.dragged() {
                    if let Some(point) = handle.interact_pointer_pos() {
                        let anchor = corners[(i + 2) % 4];
                        let dir = Vec2::new((p.x - anchor.x).signum(), (p.y - anchor.y).signum());
                        self.set_rect(canvas, Self::resized(canvas, anchor, point, dir));
                    }
                }
            }
        }
        let r = self.rect(canvas);
        let border = scene.border;
        let (area, uv) = if scene.mask == effects::Mask::Circle {
            (
                Rect::from_center_size(r.center(), Vec2::splat(r.height())),
                Rect::from_center_size(uv.center(), Vec2::new(uv.width() * 9. / 16., uv.height())),
            )
        } else {
            (r, uv)
        };
        let radius = scene.mask.radius(area.height());
        let painter = ui.painter_at(canvas);
        let scale = canvas.width() / output_width;
        if scene.shadow {
            for i in 0..12 {
                let spread = i as f32 * scale * 1.5;
                painter.rect_filled(
                    area.translate(Vec2::new(0., 8. * scale)).expand(spread),
                    radius + spread,
                    Color32::from_black_alpha(17),
                );
            }
        }
        let mut image = egui::epaint::RectShape::filled(area, radius, Color32::WHITE);
        image.fill_texture_id = tex;
        image.uv = uv;
        painter.add(image);
        if border.pixels > 0 {
            let width = border.pixels as f32 * canvas.width() / output_width;
            let [red, green, blue] = border.color;
            ui.painter().rect_stroke(
                area.shrink(width / 2.),
                (radius - width / 2.).max(0.),
                (width, Color32::from_rgb(red, green, blue)),
            );
        }
        if edit {
            ui.painter().rect_stroke(r, 0., (2., GREEN));
            for p in [
                r.left_top(),
                r.left_bottom(),
                r.right_top(),
                r.right_bottom(),
            ] {
                ui.painter().circle(p, 5., Color32::WHITE, (2., GREEN));
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;
    #[test]
    fn align_near_guides() {
        let canvas = Rect::from_min_size(pos2(0., 0.), Vec2::new(640., 360.));
        let mut p = Placement {
            x: 0.49,
            y: 0.99,
            width: 0.3,
        };
        p.snap(canvas);
        assert_eq!((p.x, p.y), (0.5, 1.));
        p.x = 0.4;
        p.snap(canvas);
        assert_eq!(p.x, 0.4);
    }
    #[test]
    fn bounds() {
        for vertical in [true, false] {
            for hd in [true, false] {
                let (w, h) = match (vertical, hd) {
                    (true, true) => (1080, 1920),
                    (true, false) => (720, 1280),
                    (false, true) => (1920, 1080),
                    _ => (1280, 720),
                };
                let canvas = Rect::from_min_size(pos2(10., 10.), Vec2::new(w as f32, h as f32));
                let mut p = Placement::default();
                for point in [pos2(-10., -10.), pos2(4000., 4000.)] {
                    p.set_rect(
                        canvas,
                        Placement::resized(canvas, canvas.left_top(), point, Vec2::splat(1.)),
                    );
                    let (x, y, a, b) = p.pixels(vertical, hd);
                    assert!(x + a <= w && y + b <= h && a > 0 && b > 0);
                }
            }
        }
    }
}
