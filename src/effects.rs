use crate::scenes::Scene;
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum Mask {
    #[default]
    Rectangle,
    Rounded,
    Circle,
}

impl Mask {
    pub fn radius(self, h: f32) -> f32 {
        match self {
            Self::Rectangle => 0.,
            Self::Rounded => h * 0.16,
            Self::Circle => h * 0.5,
        }
    }
}

impl Scene {
    // Only the camera changes per frame. FFmpeg holds the single-frame masks
    // and shadow for the lifetime of each renderer.
    pub fn compose(
        &self,
        name: &str,
        input: &str,
        (x, y, w, h): (u32, u32, u32, u32),
        recover: bool,
    ) -> String {
        let eof = if recover {
            "shortest=1"
        } else {
            "eof_action=pass"
        };
        let (x, w) = if self.mask == Mask::Circle {
            (x + (w - h) / 4 * 2, h)
        } else {
            (x, w)
        };
        let mut graph=format!("[{name}_base];[{input}]setpts=PTS-STARTPTS,scale={w}:{h}:force_original_aspect_ratio=increase:force_divisible_by=2,crop={w}:{h},setsar=1");
        if self.mask == Mask::Rectangle && !self.shadow {
            graph.push_str(&format!(
                "{}[{name}_cam];[{name}_base][{name}_cam]overlay={x}:{y}:{eof}",
                self.border.filter()
            ));
            return graph;
        }
        let radius = self.mask.radius(h as f32).round() as u32;
        let inset = self.border.pixels.min(16) as u32;
        // Signed distance to a rounded box. Pixel centres give a one-pixel antialiased edge.
        let dx = format!("abs(X+0.5-W/2)-W/2+{radius}");
        let dy = format!("abs(Y+0.5-H/2)-H/2+{radius}");
        let dist = format!("hypot(max({dx},0),max({dy},0))+min(max({dx},{dy}),0)-{radius}");
        let alpha = |n: u32| format!("clip(0.5-({dist})-{n},0,1)");
        graph.push_str(&format!("[{name}_raw];color=s={w}x{h}:r=1:d=1,format=gray,geq=lum='255*{}'[{name}_alpha];[{name}_raw][{name}_alpha]alphamerge[{name}_cam];",alpha(inset)));
        let mut base = format!("{name}_base");
        let mut layer = |id: &str, color: String, opacity: u32, blur: bool| {
            let (left, top) = if blur {
                (x as i32 - 24, y as i32 - 16)
            } else {
                (x as i32, y as i32)
            };
            let soften = if blur {
                ",pad=iw+48:ih+48:24:24:color=black@0,gblur=sigma=8:planes=8"
            } else {
                ""
            };
            graph.push_str(&format!("color=c={color}:s={w}x{h}:r=1:d=1,format=yuva420p,geq=lum='lum(X,Y)':cb='cb(X,Y)':cr='cr(X,Y)':a='{opacity}*{}'{soften}[{name}_{id}];[{base}][{name}_{id}]overlay={left}:{top}[{name}_{id}_out];",alpha(0)));
            base = format!("{name}_{id}_out");
        };
        if self.shadow {
            layer("shade", "black".into(), 165, true);
        }
        if inset > 0 {
            let [r, g, b] = self.border.color;
            layer("rim", format!("0x{r:02x}{g:02x}{b:02x}"), 255, false);
        }
        graph.push_str(&format!("[{base}][{name}_cam]overlay={x}:{y}:{eof}"));
        graph
    }
}
