//! A graph keeps the previous vertical extent of the stroke at each x.
//! Only the changed spans between the old and new profiles need to be repainted.
use crate::{
    data::{self, Device},
    paint::*,
};

pub struct Plot {
    area: Rect,
    device: usize,
    series: usize,
    top: f64,

    mini: bool,
    last: Vec<(i32, i32)>,
    points: Vec<(f32, f32)>,
    distances: Vec<f32>,
    grid: Vec<bool>,
    cols: Vec<(bool, i32)>,
    colors: [[u32; 256]; 2],
    cached: Option<(f64, bool)>,
    bounds: Vec<(i32, i32)>,
    mask: Vec<u8>,
    pub updated: f64,
}
fn maximum(d: &Device, i: usize) -> f64 {
    if d.id == "gpu" && i == 1 {
        if let Some(total) = d.vram_total_mib {
            return (total as f64 / 1024.).max(0.001);
        }
    }
    if (i == 0 && d.color != data::NET) || d.id == "cpu" || d.graphs[i] == "Temperatura" {
        100.
    } else {
        d.lines[i].iter().map(|v| v.1).fold(1., f64::max) * 1.1
    }
}
impl Plot {
    pub fn new(
        c: &mut Canvas,
        r: Rect,
        dev: usize,
        i: usize,
        d: &Device,
        mini: bool,
        bg: u32,
    ) -> Self {
        let radius = if mini { 5 } else { 8 };
        let ink = d.ink;
        c.rounded(r, radius, mix(bg, ink, if mini { 136 } else { 79 }));
        c.rounded(r.inset(1), radius - 1, bg);
        let area = r.inset(1).scale(c.k);
        let Rect(_, _, w, h) = area;
        let nx = ((r.2 + 26) / 52).max(3);
        let ny = ((r.3 + 16) / 33).max(2);
        let stripe = |p: i32, size: i32, n: i32| !mini && (p * n) % size < c.k * n && p > c.k;
        let rad = ((radius - 1) * c.k).min(w / 2).min(h / 2);
        let cols = (0..w)
            .map(|x| {
                let a = ((rad - x.min(w - 1 - x)) as f32 - 0.5).max(0.);
                let skip = rad - ((rad * rad) as f32 - a * a).sqrt().round() as i32;
                (stripe(x, w, nx), skip)
            })
            .collect();
        let base = [bg | 0xff000000, mix(bg, 0x90909a, 31)];
        Self {
            area,
            device: dev,
            series: i,
            top: maximum(d, i),

            mini,
            last: vec![(0, h); w.max(0) as usize],
            points: Vec::new(),
            distances: vec![f32::INFINITY; h.max(0) as usize],
            grid: (0..h).map(|y| stripe(y, h, ny)).collect(),
            cols,
            colors: base
                .map(|b| std::array::from_fn(|a| mix(b, ink, a as u32 + u32::from(a == 255)))),
            cached: None,
            bounds: Vec::new(),
            mask: Vec::new(),
            updated: -1e8,
        }
    }
    pub fn rescale(&mut self, devices: &[Device]) {
        self.top = maximum(&devices[self.device], self.series);
        self.cached = None;
        self.updated = -1e8;
    }
    pub fn draw(
        &mut self,
        c: &mut Canvas,
        devices: &[Device],
        frame: f64,
        smooth: bool,
    ) -> Option<Rect> {
        if self.mini && frame - self.updated < 0.185 {
            return None;
        }
        self.updated = frame;
        let Rect(left, top, w, h) = self.area;
        let stride = c.stride();
        if w < 2 || h < 2 || left < 0 || top < 0 || left + w > stride || top + h > c.h * c.k {
            return None;
        }
        let line = &devices[self.device].lines[self.series];
        // Anchor the mask at the newest sample. With a fixed anchor the
        // result is independent of which buffer or frame was painted first.
        let end = line.back().map_or(frame, |v| v.0);
        let anchor = if (0.0..=6.0).contains(&(end - frame)) {
            end
        } else {
            frame
        };
        let pad = w / 10 + 2;
        let key = (anchor, smooth);
        if self.cached != Some(key) {
            self.cached = Some(key);
            self.rasterize(devices, anchor, smooth, c.k, pad);
        }
        let shift = (anchor - frame) * w as f64 / 60.;
        let offset = pad as usize - shift.floor() as usize;
        let frac = (shift.fract() * 256.) as u32;
        let mut damage = (h, 0);
        for i in 0..w as usize {
            let (vertical, skip) = self.cols[i];
            let k = i + offset;
            let (lo, hi) = self.bounds[k];
            let (l, r) = if frac == 0 {
                (lo, hi)
            } else {
                self.bounds[k - 1]
            };
            let next = (lo.min(l), hi.max(r));
            let old = std::mem::replace(&mut self.last[i], next);
            let a = old.0.min(next.0).max(skip);
            let b = old.1.max(next.1).min(h - skip);
            if b <= a {
                continue;
            }
            damage.0 = damage.0.min(a);
            damage.1 = damage.1.max(b);
            let mut pixel = ((top + a) * stride + left) as usize + i;
            let start = k * h as usize;
            for j in a..b {
                let p = start + j as usize;
                let alpha = (self.mask[p] as u32 * (256 - frac)
                    + self.mask[p - h as usize] as u32 * frac
                    + 128)
                    >> 8;
                let grid = (vertical || self.grid[j as usize]) as usize;
                c.p[pixel] = self.colors[grid][alpha as usize];
                pixel += stride as usize;
            }
        }
        (damage.1 > damage.0).then_some(Rect(left, top + damage.0, w, damage.1 - damage.0))
    }
    fn rasterize(&mut self, devices: &[Device], frame: f64, smooth: bool, scale: i32, pad: i32) {
        let Rect(_, _, w, h) = self.area;
        let line = &devices[self.device].lines[self.series];
        let count = (w + pad) as usize;
        self.bounds.resize(count, (0, h));
        self.mask.resize(count * h as usize, 0);
        let k = scale as f32;
        let pen = if self.mini { 0.625 * k } else { 0.9 * k };
        let radius = pen + 0.5;
        let curved = smooth && !self.mini && w >= 280 * scale;
        let points = &mut self.points;
        points.clear();
        for &(t, v) in line {
            let x = ((1. + (t - frame) / 60.) * w as f64) as f32;
            let y = pen + (1. - (v / self.top).clamp(0., 1.) as f32) * (h as f32 - 2. * pen);
            if let Some(&(x0, y0)) = points.last() {
                let dx = x - x0;
                if dx <= 0. {
                    continue;
                }
                if curved && (y - y0).abs() > 0.25 {
                    // Flatten the original cubic with horizontal tangents.
                    // Bound subdivision by the vertical deviation as well
                    // as width. Nearly flat runs need very few segments.
                    let steps = (dx.min((5. * (y - y0).abs()).sqrt()).ceil() as i32).clamp(3, 24);
                    for j in 1..steps {
                        let u = j as f32 / steps as f32;
                        let s = u * u * (3. - 2. * u);
                        points.push((x0 + dx * (1.08 * u - 0.08 * s), y0 + (y - y0) * s));
                    }
                }
            }
            points.push((x, y));
            if x > w as f32 + radius {
                break;
            }
        }
        if let Some(&(x, y)) = points.last() {
            if x < w as f32 {
                points.push((w as f32, y))
            }
        }
        let solid = (pen - 0.5).powi(2);
        let outer = radius * radius;
        let mut first = 0;

        // Sweep the polyline from left to right. Max coverage gives round
        // joins without dark seams where adjacent segments share an endpoint.
        for i in 0..count {
            let x = i as f32 + 0.5 - pad as f32;
            while first + 1 < points.len() && points[first + 1].0 < x - radius {
                first += 1
            }
            let skip = 0;
            let (mut lo, mut hi, mut fill) = (h, 0, h);
            for pair in points[first..].windows(2) {
                let (x0, y0) = pair[0];
                if x0 > x + radius {
                    break;
                }
                let (x1, y1) = pair[1];
                let (dx, dy) = (x1 - x0, y1 - y0);
                let u = x - x0;
                let slope = dy / dx;
                if x0 <= x && x <= x1 {
                    fill = (y0 + u * slope).round() as i32
                }
                let ya = y0 + (u - radius).clamp(0., dx) * slope;
                let yb = y0 + (u + radius).clamp(0., dx) * slope;
                let a = ((ya.min(yb) - pen) as i32).max(skip);
                let b = ((ya.max(yb) + pen).ceil() as i32).min(h - skip);
                if a >= b {
                    continue;
                }
                lo = lo.min(a);
                hi = hi.max(b);
                let inv = 1. / (dx * dx + dy * dy);
                // Min squared distance is equivalent to max stroke coverage.
                // Resolve each pixel only once, even at overlapping joins.
                let cells = &mut self.distances[a as usize..b as usize];
                for (j, cell) in cells.iter_mut().enumerate() {
                    let v = (a as usize + j) as f32 + 0.5 - y0;
                    let t = ((u * dx + v * dy) * inv).clamp(0., 1.);
                    let (ex, ey) = (u - t * dx, v - t * dy);
                    let d = ex * ex + ey * ey;
                    if d < *cell {
                        *cell = d
                    }
                }
            }
            let next = (lo.min(fill), hi.max(fill));
            let old = std::mem::replace(&mut self.bounds[i], next);
            // Store coverage separately from the fixed grid. Empty and
            // filled regions are constant outside the union of both spans.
            let col = &mut self.mask[i * h as usize..(i + 1) * h as usize];
            for j in old.0.min(next.0)..old.1.max(next.1) {
                let d = std::mem::replace(&mut self.distances[j as usize], f32::INFINITY);
                let base = if j < fill { 0 } else { 100 };
                col[j as usize] = if d <= solid {
                    255
                } else if d >= outer {
                    base
                } else {
                    base + ((255 - base) as f32 * (radius - d.sqrt())) as u8
                };
            }
        }
    }
}

pub fn detail(c: &mut Canvas, mut plots: Option<&mut Vec<Plot>>, r: Rect, d: &Device, dev: usize) {
    let Rect(x, y, w, h) = r;
    let cpu = d.id == "cpu";
    let gh = (h as f32 * if cpu { 0.205 } else { 0.47 }).round() as i32;
    let y0 = if cpu { y + h - gh - 45 } else { y };
    if plots.is_none() {
        c.rect(Rect(x - 1, y0 - 2, w + 1, 23), BG);
    }
    c.left(Rect(x, y0, w - 130, 18), d.graphs[0], 215, TEXT);
    let label = if d.color == data::NET {
        data::rate(maximum(d, 0))
    } else {
        "100%".to_string()
    };
    c.right(Rect(x + w - 130, y0, 130, 18), &label, 13, WHITE);
    if let Some(plots) = plots.as_mut() {
        plots.push(Plot::new(c, Rect(x, y0 + 25, w, gh), dev, 0, d, false, BG));
        c.left(Rect(x, y0 + gh + 29, 120, 16), "60 segundos", 13, DIM);
        c.right(Rect(x + w - 102, y0 + gh + 29, 102, 16), "Ahora", 13, DIM);
    }
    let n = d.lines.len().saturating_sub(1);
    if n == 0 {
        return;
    }
    let cols = if !cpu {
        2
    } else if n <= 4 {
        n
    } else if n <= 12 {
        4
    } else {
        (2. * n as f32).sqrt().ceil() as usize
    };
    let rows = n.div_ceil(cols) as i32;
    let (start, end) = if cpu {
        if plots.is_some() {
            c.left(Rect(x, y, w, 18), "Procesadores lógicos", 215, TEXT);
        }
        (y + 27, y0 - 20)
    } else {
        (y0 + gh + 65, y + h)
    };
    let gap = if (end - start) / rows > 36 { 10 } else { 3 };
    let cw = (w + gap) / cols as i32 - gap;
    let ch = (end - start + gap) / rows - gap;
    for j in 0..n {
        let i = j + 1;
        let x = x + (j % cols) as i32 * (cw + gap);
        let y = start + (j / cols) as i32 * (ch + gap);
        let header = if ch >= 48 && cw > 80 { 23 } else { 0 };
        if header > 0 {
            if plots.is_none() {
                c.rect(Rect(x, y - 2, cw, 22), BG);
            }
            let title = if cpu {
                format!("CPU {j}")
            } else {
                d.graphs[i].to_owned()
            };
            let value = if cpu {
                data::pct(d.last(i))
            } else {
                d.last(i)
                    .map(|v| match d.graphs[i] {
                        "Temperatura" => format!("{v:.0} °C"),
                        "Frecuencia GPU" => format!("{v:.2} GHz"),
                        _ if d.id == "gpu" && i == 1 && d.vram_total_mib.is_some() => {
                            format!("{v:.1} / {:.1} GiB", maximum(d, i))
                        }
                        _ if d.id == "mem" || d.id == "gpu" => format!("{v:.1} GiB"),
                        _ => data::rate(v),
                    })
                    .unwrap_or_else(|| "—".into())
            };
            let vw = c.width(&value, 114).min(cw / 2);
            c.left(Rect(x + 1, y, cw - vw - 6, 16), &title, 14, TEXT);
            c.right(Rect(x + cw - vw - 1, y, vw + 1, 16), &value, 114, WHITE);
        }
        if let Some(plots) = plots.as_mut() {
            if ch - header > 5 && cw > 5 {
                plots.push(Plot::new(
                    c,
                    Rect(x, y + header, cw, ch - header),
                    dev,
                    i,
                    d,
                    false,
                    BG,
                ))
            }
        }
    }
}

#[test]
fn incremental_pixels_match_full_redraw() {
    let mut d = Device::new("cpu", "CPU", "test", ACCENT, vec!["Uso"]);
    for i in 0..150 {
        d.lines[0].push_back((i as f64 * 0.5, ((i * 31) % 101) as f64));
    }
    let devices = [d];
    let mut font = Type::new();
    for (width, mini, k) in [(80, true, 1), (204, false, 1), (340, false, 2)] {
        let r = Rect(3, 3, width, 60);
        let (w, h) = (width + 6, 66);
        let mut pixels = vec![0; (w * h * k * k) as usize];
        let mut c = Canvas {
            p: &mut pixels,
            w,
            h,
            k,
            font: &mut font,
        };
        let mut graph = Plot::new(&mut c, r, 0, 0, &devices[0], mini, BG);
        for frame in [
            0.1, 3.0, 50.3, 60.0, 60.24, 60.49, 69.2, 72.25, 74.1, 74.5, 76., 137.,
        ] {
            graph.draw(&mut c, &devices, frame, true);
            let mut scratch = vec![0; c.p.len()];
            let mut check = Canvas {
                p: &mut scratch,
                w,
                h,
                k,
                font: c.font,
            };
            let mut fresh = Plot::new(&mut check, r, 0, 0, &devices[0], mini, BG);
            fresh.draw(&mut check, &devices, frame, true);
            assert!(c.p == check.p, "width {width} frame {frame}");
        }
    }
}

#[test]
fn steep_line_has_fractional_horizontal_coverage() {
    let mut device = Device::new("cpu", "CPU", "test", ACCENT, vec!["Uso"]);
    device.lines[0].extend([(0., 0.), (30., 0.), (31., 100.), (60., 100.)]);
    let devices = [device];
    let mut font = Type::new();
    let mut pixels = vec![0; 122 * 102];
    let mut c = Canvas {
        p: &mut pixels,
        w: 122,
        h: 102,
        k: 1,
        font: &mut font,
    };
    let mut plot = Plot::new(&mut c, Rect(0, 0, 122, 102), 0, 0, &devices[0], false, BG);
    plot.draw(&mut c, &devices, 60., true);
    // A two-pixel run over ~98 rows must exhibit many intermediate
    // coverage levels, even away from the grid and both round joins.
    let colors: std::collections::HashSet<_> = (15..85).map(|y| c.p[y * 122 + 61]).collect();
    assert!(colors.len() > 24, "only {} shades", colors.len());
}
