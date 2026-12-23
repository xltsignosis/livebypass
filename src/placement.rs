use super::*;
use egui::{CursorIcon, Rect, Sense};

// Position is a fraction of the remaining space, so a change in aspect ratio
// preserves alignment to the edges. Width is relative to the whole canvas.
#[derive(Clone, Copy)]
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
    ) {
        let r = self.rect(canvas);
        if edit {
            let id = ui.id().with("camera");
            let body = ui
                .interact(r, id, Sense::drag())
                .on_hover_cursor(CursorIcon::Grab);
            if body.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                self.set_rect(canvas, r.translate(body.drag_delta()));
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
        ui.painter().image(tex, r, uv, Color32::WHITE);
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
