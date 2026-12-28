//! Software rasterizer. Coordinates in logical pixels, pixels in premultiplied ARGB.
use ab_glyph::{point, Font, FontRef, VariableFont};
use std::collections::HashMap;

pub const BG: u32 = 0x181818;
pub const SIDE: u32 = 0x202020;
pub const WHITE: u32 = 0xf5f5f6;
pub const DIM: u32 = 0xa4a4ad;
pub const TEXT: u32 = 0xc9c9ce;
pub const ACCENT: u32 = 0x338ae8;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect(pub i32, pub i32, pub i32, pub i32);
impl Rect {
    pub fn has(self, x: i32, y: i32) -> bool {
        x >= self.0 && x < self.0 + self.2 && y >= self.1 && y < self.1 + self.3
    }
    pub fn inset(self, n: i32) -> Self {
        Self(self.0 + n, self.1 + n, self.2 - 2 * n, self.3 - 2 * n)
    }
    pub fn scale(self, k: i32) -> Self {
        Self(self.0 * k, self.1 * k, self.2 * k, self.3 * k)
    }
    pub fn mid(self) -> (i32, i32) {
        (self.0 + self.2 / 2, self.1 + self.3 / 2)
    }
}

#[inline]
pub fn mix(a: u32, b: u32, n: u32) -> u32 {
    let i = 256 - n;
    let rb = ((a & 0xff00ff) * i + (b & 0xff00ff) * n) >> 8;
    let g = ((a & 0xff00) * i + (b & 0xff00) * n) >> 8;
    0xff000000 | (rb & 0xff00ff) | (g & 0xff00)
}
struct Mask {
    ox: i32,
    oy: i32,
    advance: f32,
    pixels: Vec<(i16, i16, u8)>,
}
pub struct Type {
    faces: [FontRef<'static>; 4],
    cache: HashMap<(char, i32, i32), Mask>,
}
impl Type {
    pub fn new() -> Self {
        let path = std::env::var("ZERO_FONT").unwrap_or_default();
        let bytes = [
            &path,
            "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ]
        .iter()
        .find_map(|p| std::fs::read(p).ok())
        .expect("Define ZERO_FONT con la ruta de una fuente TrueType");
        // A single shared backing allocation for the variable font weights.
        let base = FontRef::try_from_slice(bytes.leak()).expect("Fuente no compatible");
        let mut medium = base.clone();
        medium.set_variation(b"wght", 600.);
        let mut bold = base.clone();
        bold.set_variation(b"wght", 700.);
        let mut body = base.clone();
        // Match the apparent weight of the hinted 15 px table glyphs.
        body.set_variation(b"wght", 455.);
        Self {
            faces: [base, medium, bold, body],
            cache: HashMap::new(),
        }
    }
    fn get(&mut self, c: char, style: i32, k: i32) -> &Mask {
        let index = (style / 100) as usize;
        let size = style % 100;
        let px = size * k;
        self.cache.entry((c, style, k)).or_insert_with(|| {
            let f = &self.faces[index];
            let id = f.glyph_id(c);
            let factor = px as f32 / f.units_per_em().unwrap_or(1000.);
            let adv =
                f.h_advance_unscaled(id) * factor - if px >= 26 * k { 0.98 * k as f32 } else { 0. };
            let mut mask = Mask {
                ox: 0,
                oy: 0,
                advance: adv,
                pixels: Vec::new(),
            };
            if let Some(out) = f.outline_glyph(
                id.with_scale_and_position(f.height_unscaled() * factor, point(0., 0.)),
            ) {
                let b = out.px_bounds();
                mask.ox = b.min.x as i32;
                mask.oy = b.min.y as i32;
                out.draw(|x, y, a| {
                    if a > 0. {
                        mask.pixels
                            .push((x as i16, y as i16, (a * 255.).round() as u8))
                    }
                });
            }
            mask
        })
    }
}

pub struct Canvas<'a> {
    pub p: &'a mut [u32],
    pub w: i32,
    pub h: i32,
    pub k: i32,
    pub font: &'a mut Type,
}
impl Canvas<'_> {
    pub fn stride(&self) -> i32 {
        self.w * self.k
    }
    #[inline]
    pub fn dot(&mut self, x: i32, y: i32, ink: u32, alpha: u32) {
        let stride = self.stride();
        if x >= 0 && y >= 0 && x < stride && y < self.h * self.k {
            let d = &mut self.p[(y * stride + x) as usize];
            *d = mix(*d, ink, alpha);
        }
    }
    pub fn rect(&mut self, r: Rect, ink: u32) {
        let Rect(x, y, w, h) = r.scale(self.k);
        let stride = self.stride();
        let x1 = x.max(0);
        let x2 = (x + w).min(stride);
        if x2 <= x1 {
            return;
        }
        for j in y.max(0)..(y + h).min(self.h * self.k) {
            self.p[(j * stride + x1) as usize..(j * stride + x2) as usize].fill(ink | 0xff000000);
        }
    }
    pub fn rounded(&mut self, r: Rect, rad: i32, col: u32) {
        let Rect(x, y, w, h) = r.scale(self.k);
        let stride = self.stride();
        let radius = (rad * self.k).min(w / 2).min(h / 2).max(0);
        for j in y.max(0)..(y + h).min(self.h * self.k) {
            let dy = radius - (j - y).min(y + h - 1 - j);
            let edge = if dy > 0 {
                radius as f32 - ((radius * radius) as f32 - (dy as f32 - 0.5).powi(2)).sqrt()
            } else {
                0.
            };
            let pad = edge.ceil() as i32;
            let a = (x + pad).max(0);
            let b = (x + w - pad).min(stride);
            if a < b {
                self.p[(j * stride + a) as usize..(j * stride + b) as usize].fill(col | 0xff000000)
            }
            if pad > 0 {
                let coverage = ((pad as f32 - edge) * 256.) as u32;
                self.dot(x + pad - 1, j, col, coverage);
                self.dot(x + w - pad, j, col, coverage)
            }
        }
    }
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, thick: f32, col: u32) {
        let (x, y, u, v) = (x0 * self.k, y0 * self.k, x1 * self.k, y1 * self.k);
        let (dx, dy) = ((u - x) as f32, (v - y) as f32);
        let r = thick * self.k as f32 * 0.5 + 0.5;
        let pad = r.ceil() as i32;
        let norm = (dx * dx + dy * dy).max(1.);
        for j in y.min(v) - pad..=y.max(v) + pad {
            for i in x.min(u) - pad..=x.max(u) + pad {
                let (a, b) = ((i - x) as f32, (j - y) as f32);
                let t = ((a * dx + b * dy) / norm).clamp(0., 1.);
                let q = r - ((a - t * dx).powi(2) + (b - t * dy).powi(2)).sqrt();
                if q > 0. {
                    self.dot(i, j, col, (q.min(1.) * 256.) as u32)
                }
            }
        }
    }
    pub fn width(&mut self, s: &str, style: i32) -> i32 {
        (s.chars()
            .take(512)
            .map(|ch| self.font.get(ch, style, self.k).advance)
            .sum::<f32>()
            / self.k as f32)
            .ceil() as i32
    }
    // style = weight index * 100 + font size. align = -1 left, 0 center, 1 right.
    pub fn text(&mut self, r: Rect, s: &str, style: i32, color: u32, align: i32) {
        if s.is_empty() || r.2 < 4 {
            return;
        }
        let stride = self.stride();
        let k = self.k;
        let width = self.width(s, style);
        let clipped = width > r.2;
        let reserve = if clipped {
            self.width("…", style) * k
        } else {
            0
        };
        let mut pen = (r.0 + (r.2 - width).max(0) * (align + 1) / 2) * k;
        let end = (r.0 + r.2) * k;
        let baseline = (r.1 + r.3 / 2) * k + ((style % 100) * k * 37 + 50) / 100;
        let mut at = pen as f32;
        for ch in s.chars().take(512) {
            let last = clipped && at + self.font.get(ch, style, k).advance > (end - reserve) as f32;
            let m = self.font.get(if last { '…' } else { ch }, style, k);
            for &(dx, dy, alpha) in &m.pixels {
                let x = pen + m.ox + dx as i32;
                let y = baseline + m.oy + dy as i32;
                if x >= 0 && x < stride && x < end && y >= 0 && y < self.h * k {
                    let p = &mut self.p[(y * stride + x) as usize];
                    *p = mix(*p, color, alpha as u32);
                }
            }
            if last {
                break;
            }
            at += m.advance;
            pen = at.round() as i32;
        }
    }
    pub fn left(&mut self, r: Rect, s: &str, style: i32, color: u32) {
        self.text(r, s, style, color, -1)
    }
    pub fn center(&mut self, r: Rect, s: &str, style: i32, color: u32) {
        self.text(r, s, style, color, 0)
    }
    pub fn right(&mut self, r: Rect, s: &str, style: i32, color: u32) {
        self.text(r, s, style, color, 1)
    }
    // All icon data is premultiplied RGBA. Average 2x2 at scale 1 instead
    // of dropping alternate samples on small, detailed desktop icons.
    pub fn bitmap(&mut self, r: Rect, bytes: &[u8], side: usize) {
        let Rect(x, y, w, h) = r.scale(self.k);
        let stride = self.stride();
        if x < 0
            || y < 0
            || x + w > stride
            || y + h > self.h * self.k
            || w != h
            || w <= 0
            || bytes.len() != side * side * 4
        {
            return;
        }
        let w = w as usize;
        let src = bytes.as_chunks::<4>().0;
        for j in 0..w {
            for i in 0..w {
                let id = (j * side / w) * side + i * side / w;
                let [r, g, b, a] = if side == 2 * w {
                    std::array::from_fn(|ch| {
                        (src[id][ch] as u32
                            + src[id + 1][ch] as u32
                            + src[id + side][ch] as u32
                            + src[id + side + 1][ch] as u32
                            + 2)
                            / 4
                    })
                } else {
                    src[id].map(u32::from)
                };
                if a == 0 {
                    continue;
                }
                let target = &mut self.p[(j + y as usize) * stride as usize + x as usize + i];
                let pixel = (r << 16) | (g << 8) | b;
                *target = if a == 255 {
                    0xff000000 | pixel
                } else {
                    mix(*target, 0, a + (a >> 7)) + pixel
                };
            }
        }
    }
    pub fn logo(&mut self, x: i32, y: i32) {
        self.bitmap(
            Rect(x - 1, y - 3, 26, 26),
            include_bytes!("../assets/logo52.rgba"),
            52,
        )
    }
    // Supersample small symbols in the same 24-unit coordinates as Lite.
    fn symbol_mask(&mut self, r: Rect, ink: u32, coverage: impl Fn(f32, f32) -> u32) {
        let k = self.k;
        for y in 0..r.3 * k {
            for x in 0..r.2 * k {
                let mut sum = 0;
                for j in 0..4 {
                    for i in 0..4 {
                        sum += coverage(
                            (x as f32 + (i as f32 + 0.5) / 4.) / k as f32,
                            (y as f32 + (j as f32 + 0.5) / 4.) / k as f32,
                        );
                    }
                }
                if sum > 0 {
                    self.dot(r.0 * k + x, r.1 * k + y, ink, sum / 16)
                }
            }
        }
    }
    pub fn wifi(&mut self, x: i32, y: i32, strength: u32, ink: u32) {
        self.symbol_mask(Rect(x, y, 21, 21), ink, |u, v| {
            let (dx, dy) = (u - 10.5, 18. - v);
            if dx.abs() > dy * 0.95 {
                return 0;
            }
            let radius = dx.hypot(dy);
            let band = ((radius - 1.) / 4.5).round().max(0.) as u32;
            if band > 3 || (radius - 1. - 4.5 * band as f32).abs() > 1.5 {
                0
            } else if strength > band * 25 {
                256
            } else {
                64
            }
        })
    }
    pub fn marker(&mut self, x: i32, y: i32) {
        for (ink, half) in [(0x222222, 2.), (0xffffff, 1.)] {
            self.symbol_mask(Rect(x - 9, y - 9, 18, 18), ink, |u, v| {
                if ((u - 9.).hypot(v - 9.) - 7.).abs() <= half {
                    256
                } else {
                    0
                }
            })
        }
    }
    pub fn icon(&mut self, x: i32, y: i32, s: &str, c: u32) {
        let line = |p: &mut Self, a, b, u, v| p.line(x + a, y + b, x + u, y + v, 1.45, c);
        match s {
            "pulse" => {
                let points = [(-7, 1), (-4, 1), (-2, -5), (2, 5), (4, 0), (7, 0)];
                for l in points.windows(2) {
                    line(self, l[0].0, l[0].1, l[1].0, l[1].1)
                }
            }
            "apps" | "heat" => {
                for i in [-6, 1] {
                    for j in [-6, 1] {
                        self.rounded(Rect(x + i, y + j, 5, 5), 1, c);
                        if s == "apps" {
                            self.rect(
                                Rect(x + i + 1, y + j + 1, 3, 3),
                                if c == BG { 0xe3e3e3 } else { 0x252525 },
                            )
                        }
                    }
                }
            }
            "services" => self.symbol_mask(Rect(x - 8, y - 8, 16, 16), c, |u, v| {
                let (u, v) = (1.5 * u, 1.5 * v);
                for (yy, xx) in [(5., 8.), (12., 16.), (19., 10.)] {
                    let d = (u - xx).hypot(v - yy);
                    if (d - 2.).abs() <= 0.9
                        || ((v - yy).abs() <= 0.9
                            && (1.1..=22.9).contains(&u)
                            && (u - xx).abs() >= 2.)
                    {
                        return 256;
                    }
                }
                0
            }),
            "back" => {
                for i in 0..5 {
                    self.rect(Rect(x + 2 - i, y - 4 + i, 1, 9 - i * 2), c)
                }
            }
            "kill" => {
                self.line(x - 3, y - 3, x + 3, y + 3, 2., c);
                self.line(x - 3, y + 3, x + 3, y - 3, 2., c)
            }
            "pause" => {
                for i in [-3, 3] {
                    self.line(x + i, y - 5, x + i, y + 5, 2., c)
                }
            }
            "play" => {
                for i in 0..9 {
                    line(self, i - 4, -5 + i / 2, i - 4, 5 - i / 2)
                }
            }
            "stop" => self.rounded(Rect(x - 5, y - 5, 10, 10), 1, c),
            "menu" => {
                for i in [-6, 0, 6] {
                    self.line(x, y + i, x, y + i, 3., c)
                }
            }
            "min" => line(self, -5, 0, 5, 0),
            "max" => {
                self.rounded(Rect(x - 5, y - 5, 11, 11), 2, c);
                self.rounded(Rect(x - 4, y - 4, 9, 9), 1, BG)
            }
            "edit" => {
                self.line(x - 5, y + 5, x + 3, y - 3, 3.5, c);
                line(self, 4, -6, 6, -4)
            }
            "check" => {
                line(self, -6, 0, -2, 4);
                line(self, -2, 4, 6, -5)
            }
            "close" => {
                line(self, -5, -5, 5, 5);
                line(self, -5, 5, 5, -5)
            }
            "expanded" | "collapsed" => {
                for j in 0..5 {
                    let half = 4 - j;
                    let bar = if s == "expanded" {
                        Rect(x - half, y - 2 + j, half * 2 + 1, 1)
                    } else {
                        Rect(x - 2 + j, y - half, 1, half * 2 + 1)
                    };
                    self.rect(bar, c);
                }
            }
            "down" => {
                line(self, -4, -2, 0, 2);
                line(self, 0, 2, 4, -2)
            }
            "right" => {
                line(self, -2, -4, 2, 0);
                line(self, 2, 0, -2, 4)
            }
            "info" => self.symbol_mask(Rect(x - 7, y - 7, 14, 14), c, |u, v| {
                if (u - 7.).hypot(v - 7.) < 7.
                    && !((u - 7.).abs() < 1. && ((3.0..5.).contains(&v) || (6.0..11.).contains(&v)))
                {
                    256
                } else {
                    0
                }
            }),
            _ => self.center(Rect(x - 10, y - 11, 20, 22), s, 116, c),
        }
    }
}
#[test]
fn blending() {
    assert_eq!(mix(0, 0xffffff, 128), 0xff7f7f7f);
    assert_eq!(mix(0xffabcdef, 0x123456, 256), 0xff123456);
}
