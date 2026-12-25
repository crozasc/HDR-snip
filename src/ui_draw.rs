use windows::Win32::Foundation::RECT;

#[derive(Debug, Clone, Copy)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
}

pub struct Canvas<'a> {
    buf: &'a mut [u8],
    width: i32,
    height: i32,
    /// Zona tocada desde que se creó, con los bordes derecho e inferior incluidos.
    drawn: Option<[i32; 4]>,
}

impl<'a> Canvas<'a> {
    pub fn new(buf: &'a mut [u8], width: i32, height: i32) -> Self {
        Self {
            buf,
            width,
            height,
            drawn: None,
        }
    }

    fn mark(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        if x0 > x1 || y0 > y1 {
            return;
        }
        let d = self.drawn.get_or_insert([x0, y0, x1, y1]);
        *d = [d[0].min(x0), d[1].min(y0), d[2].max(x1), d[3].max(y1)];
    }

    /// Rectángulo que contiene todo lo dibujado.
    pub fn drawn(&self) -> RECT {
        let [x0, y0, x1, y1] = self.drawn.unwrap_or([0, 0, -1, -1]);
        RECT {
            left: x0,
            top: y0,
            right: x1 + 1,
            bottom: y1 + 1,
        }
    }

    #[inline(always)]
    fn blend_px(&mut self, x: i32, y: i32, col: Rgba, coverage: f32) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height || coverage <= 0.002 {
            return;
        }
        let alpha = (col.a as f32 * (1.0 / 255.0)) * coverage.min(1.0);
        if alpha <= 0.002 {
            return;
        }
        let idx = ((y * self.width + x) * 4) as usize;
        if alpha >= 0.998 {
            self.buf[idx] = col.b;
            self.buf[idx + 1] = col.g;
            self.buf[idx + 2] = col.r;
            self.buf[idx + 3] = 255;
        } else {
            let inv = 1.0 - alpha;
            let db = self.buf[idx] as f32;
            let dg = self.buf[idx + 1] as f32;
            let dr = self.buf[idx + 2] as f32;
            self.buf[idx] = (col.b as f32 * alpha + db * inv + 0.5) as u8;
            self.buf[idx + 1] = (col.g as f32 * alpha + dg * inv + 0.5) as u8;
            self.buf[idx + 2] = (col.r as f32 * alpha + dr * inv + 0.5) as u8;
            self.buf[idx + 3] = 255;
        }
    }

    #[inline(always)]
    fn sd_round_rect(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
        let r = r.min(hw).min(hh).max(0.0);
        let qx = (px - cx).abs() - hw + r;
        let qy = (py - cy).abs() - hh + r;
        let out = qx.max(0.0).hypot(qy.max(0.0));
        let inside = qx.max(qy).min(0.0);
        out + inside - r
    }

    /// Pinta con `col` la zona indicada (recortada al lienzo). `coverage` recibe el centro de cada
    /// píxel y devuelve cuánto lo cubre la figura.
    #[inline(always)]
    fn shade(&mut self, area: [f32; 4], col: Rgba, coverage: impl Fn(f32, f32) -> f32) {
        let x0 = (area[0].floor() as i32).max(0);
        let y0 = (area[1].floor() as i32).max(0);
        let x1 = (area[2].ceil() as i32).min(self.width - 1);
        let y1 = (area[3].ceil() as i32).min(self.height - 1);
        self.mark(x0, y0, x1, y1);
        for py in y0..=y1 {
            for px in x0..=x1 {
                self.blend_px(px, py, col, coverage(px as f32 + 0.5, py as f32 + 0.5));
            }
        }
    }

    pub fn draw_soft_shadow(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        offset_y: f32,
        blur: f32,
        max_alpha: f32,
    ) {
        if w <= 0.0 || h <= 0.0 || blur <= 0.5 {
            return;
        }
        let y = y + offset_y;
        let (hw, hh) = (w * 0.5, h * 0.5);
        let (cx, cy) = (x + hw, y + hh);
        let inv_blur = 1.0 / blur;
        let area = [x - blur, y - blur, x + w + blur, y + h + blur];
        self.shade(area, Rgba::rgb(0, 0, 0), |fx, fy| {
            let sd = Self::sd_round_rect(fx, fy, cx, cy, hw, hh, r);
            let t = (1.0 - sd.max(0.0) * inv_blur).clamp(0.0, 1.0);
            let falloff = t * t * (3.0 - 2.0 * t);
            max_alpha * falloff * falloff
        });
    }

    pub fn fill_round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, col: Rgba) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let (hw, hh) = (w * 0.5, h * 0.5);
        let (cx, cy) = (x + hw, y + hh);
        self.shade([x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0], col, |fx, fy| {
            0.5 - Self::sd_round_rect(fx, fy, cx, cy, hw, hh, r)
        });
    }

    pub fn stroke_round_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        thickness: f32,
        col: Rgba,
    ) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let half_t = thickness * 0.5;
        let (cx, cy) = (x + w * 0.5, y + h * 0.5);
        let hw = (w * 0.5 - half_t).max(0.0);
        let hh = (h * 0.5 - half_t).max(0.0);
        let ir = (r - half_t).max(0.0);
        self.shade([x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0], col, |fx, fy| {
            0.5 + half_t - Self::sd_round_rect(fx, fy, cx, cy, hw, hh, ir).abs()
        });
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, col: Rgba) {
        let reach = radius + 1.0;
        self.shade([cx - reach, cy - reach, cx + reach, cy + reach], col, |fx, fy| {
            0.5 - ((fx - cx).hypot(fy - cy) - radius)
        });
    }

    pub fn fill_rect_i32(&mut self, x: i32, y: i32, w: i32, h: i32, col: Rgba) {
        if w <= 0 || h <= 0 || col.a == 0 {
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w - 1).min(self.width - 1);
        let y1 = (y + h - 1).min(self.height - 1);
        self.mark(x0, y0, x1, y1);
        for py in y0..=y1 {
            for px in x0..=x1 {
                self.blend_px(px, py, col, 1.0);
            }
        }
    }

    pub fn draw_line_aa(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, col: Rgba) {
        let half_t = thickness * 0.5;
        let pad = half_t + 1.5;
        let (vx, vy) = (x1 - x0, y1 - y0);
        let len_sq = (vx * vx + vy * vy).max(1e-6);
        let area = [x0.min(x1) - pad, y0.min(y1) - pad, x0.max(x1) + pad, y0.max(y1) + pad];
        self.shade(area, col, |fx, fy| {
            let t = (((fx - x0) * vx + (fy - y0) * vy) / len_sq).clamp(0.0, 1.0);
            0.5 + half_t - (fx - (x0 + t * vx)).hypot(fy - (y0 + t * vy))
        });
    }

    pub fn draw_icon_copy(&mut self, cx: f32, cy: f32, s: f32, col: Rgba) {
        let t = (1.55 * s).max(1.2);

        self.stroke_round_rect(
            cx - 2.0 * s,
            cy - 2.0 * s,
            8.0 * s,
            8.0 * s,
            2.0 * s,
            t,
            col,
        );

        let bx = cx - 5.2 * s;
        let by = cy - 5.2 * s;
        self.draw_line_aa(bx, by + 6.4 * s, bx, by + 1.4 * s, t, col);
        self.draw_line_aa(bx, by + 1.4 * s, bx + 1.4 * s, by, t, col);
        self.draw_line_aa(bx + 1.4 * s, by, bx + 6.4 * s, by, t, col);
    }

    pub fn draw_icon_save(&mut self, cx: f32, cy: f32, s: f32, col: Rgba) {
        let t = (1.55 * s).max(1.2);

        self.draw_line_aa(cx, cy - 5.5 * s, cx, cy + 1.6 * s, t, col);
        self.draw_line_aa(cx - 3.0 * s, cy - 1.3 * s, cx, cy + 1.8 * s, t, col);
        self.draw_line_aa(cx + 3.0 * s, cy - 1.3 * s, cx, cy + 1.8 * s, t, col);

        let (l, r) = (cx - 5.4 * s, cx + 5.4 * s);
        let (top, base) = (cy + 2.4 * s, cy + 5.2 * s);
        self.draw_line_aa(l, top, l, base, t, col);
        self.draw_line_aa(l, base, r, base, t, col);
        self.draw_line_aa(r, base, r, top, t, col);
    }

    pub fn draw_icon_fullscreen(&mut self, cx: f32, cy: f32, s: f32, col: Rgba) {
        let t = (1.55 * s).max(1.2);
        let d = 5.2 * s;
        let leg = 3.1 * s;

        self.draw_line_aa(cx - d, cy - d + leg, cx - d, cy - d, t, col);
        self.draw_line_aa(cx - d, cy - d, cx - d + leg, cy - d, t, col);

        self.draw_line_aa(cx + d - leg, cy - d, cx + d, cy - d, t, col);
        self.draw_line_aa(cx + d, cy - d, cx + d, cy - d + leg, t, col);

        self.draw_line_aa(cx - d, cy + d - leg, cx - d, cy + d, t, col);
        self.draw_line_aa(cx - d, cy + d, cx - d + leg, cy + d, t, col);

        self.draw_line_aa(cx + d - leg, cy + d, cx + d, cy + d, t, col);
        self.draw_line_aa(cx + d, cy + d, cx + d, cy + d - leg, t, col);
    }

    pub fn draw_icon_close(&mut self, cx: f32, cy: f32, s: f32, col: Rgba) {
        let t = (1.75 * s).max(1.3);
        let d = 4.0 * s;
        self.draw_line_aa(cx - d, cy - d, cx + d, cy + d, t, col);
        self.draw_line_aa(cx + d, cy - d, cx - d, cy + d, t, col);
    }

    pub fn draw_icon_return(&mut self, cx: f32, cy: f32, s: f32, col: Rgba) {
        let t = (1.35 * s).max(1.1);
        let rx = cx + 3.2 * s;
        let lx = cx - 3.2 * s;
        let ty = cy - 2.6 * s;
        let by = cy + 0.7 * s;
        self.draw_line_aa(rx, ty, rx, by, t, col);
        self.draw_line_aa(rx, by, lx, by, t, col);
        self.draw_line_aa(lx, by, lx + 2.2 * s, by - 2.1 * s, t, col);
        self.draw_line_aa(lx, by, lx + 2.2 * s, by + 2.1 * s, t, col);
    }

    /// Lupa: amplía los píxeles de `src` (del mismo tamaño que el lienzo) alrededor de `center`.
    /// `cells` es impar y `cell` es el lado de cada píxel ampliado.
    pub fn draw_loupe(
        &mut self,
        src: &[u8],
        center: (i32, i32),
        at: (i32, i32),
        cells: i32,
        cell: i32,
    ) {
        let side = cells * cell;
        let ((cx, cy), (x, y)) = (center, at);
        self.fill_rect_i32(x - 2, y - 2, side + 4, side + 4, Rgba::rgb(17, 19, 23));
        self.fill_rect_i32(x - 1, y - 1, side + 2, side + 2, Rgba::rgb(229, 231, 235));
        for row in 0..cells {
            for col in 0..cells {
                let (sx, sy) = (cx - cells / 2 + col, cy - cells / 2 + row);
                let inside = (0..self.width).contains(&sx) && (0..self.height).contains(&sy);
                let color = if inside {
                    let i = ((sy * self.width + sx) * 4) as usize;
                    Rgba::rgb(src[i + 2], src[i + 1], src[i])
                } else {
                    Rgba::rgb(17, 19, 23)
                };
                self.fill_rect_i32(x + col * cell, y + row * cell, cell, cell, color);
            }
        }
        // Marco del píxel central, claro y oscuro para que se vea sobre cualquier color.
        let (mx, my) = (x + cells / 2 * cell, y + cells / 2 * cell);
        for (out, col) in [(2, Rgba::rgb(0, 0, 0)), (1, Rgba::rgb(255, 255, 255))] {
            let (l, t, s) = (mx - out, my - out, cell + out * 2);
            self.fill_rect_i32(l, t, s, 1, col);
            self.fill_rect_i32(l, t + s - 1, s, 1, col);
            self.fill_rect_i32(l, t, 1, s, col);
            self.fill_rect_i32(l + s - 1, t, 1, s, col);
        }
    }

    pub fn draw_corner_bracket(
        &mut self,
        corner_x: i32,
        corner_y: i32,
        dx: i32,
        dy: i32,
        leg: i32,
        thick: i32,
    ) {
        let halo = Rgba::new(0, 0, 0, 190);
        let white = Rgba::rgb(255, 255, 255);

        let back = |at: i32, dir: i32| if dir > 0 { at } else { at - leg + thick };
        let (hx, hy) = (back(corner_x, dx), corner_y);
        let (vx, vy) = (corner_x, back(corner_y, dy));

        self.fill_rect_i32(hx - 1, hy - 1, leg + 2, thick + 2, halo);
        self.fill_rect_i32(vx - 1, vy - 1, thick + 2, leg + 2, halo);

        self.fill_rect_i32(hx, hy, leg, thick, white);
        self.fill_rect_i32(vx, vy, thick, leg, white);
    }
}
