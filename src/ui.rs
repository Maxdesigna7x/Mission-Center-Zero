use crate::{
    app::{hue, Action, Action::*, App, Layer, Op, SPEED_NAMES},
    data,
    lists::Row,
    paint::*,
    plots::{self, Plot},
};

fn hot(a: &mut App, r: Rect, act: Action) -> bool {
    a.hits.push((r, act));
    matches!(a.layer, Layer::None) && r.has(a.cursor.0, a.cursor.1)
}
fn button(
    c: &mut Canvas,
    a: &mut App,
    r: Rect,
    icon: &str,
    act: Action,
    selected: bool,
    enabled: bool,
) {
    let hover = enabled && hot(a, r, act);
    if selected {
        c.rounded(r, 7, 0x426388);
        c.rounded(r.inset(1), 6, 0x263c58)
    } else if hover {
        c.rounded(r, 7, if act == Close { 0xb14542 } else { 0x353536 })
    }
    let (x, y) = r.mid();
    c.icon(
        x,
        y,
        icon,
        if !enabled {
            0x4a4a4d
        } else if selected {
            0x99caff
        } else if hover {
            WHITE
        } else {
            TEXT
        },
    )
}

pub fn layout(c: &mut Canvas, a: &mut App, plots: &mut Vec<Plot>) {
    let (w, h) = (c.w, c.h);
    a.width = w;
    a.height = h;
    a.hits.clear();
    plots.clear();
    c.p.fill(0);
    c.rounded(Rect(0, 0, w, h), 12, 0x323234);
    c.rounded(Rect(1, 1, w - 2, h - 2), 11, BG);
    c.rect(Rect(1, 54, w - 2, 1), 0x2b2b2b);
    hot(a, Rect(1, 1, w - 2, 53), Move);
    if w > 945 {
        c.logo(13, 17);
        c.left(Rect(46, 5, 124, 44), "Mission Center", 216, WHITE);
        c.rounded(Rect(173, 18, 39, 18), 5, 0x24334a);
        c.center(Rect(173, 18, 39, 18), "Zero", 211, 0x8bc0ff)
    } else {
        c.logo(12, 17);
        c.left(Rect(43, 5, 120, 44), "Mission Center", 214, WHITE)
    }
    let mut x = w / 2 - 206;
    c.rounded(Rect(x, 8, 412, 39), 9, 0x242424);
    x += 3;
    for (i, (name, icon, width)) in [
        ("Rendimiento", "pulse", 140),
        ("Aplicaciones", "apps", 144),
        ("Servicios", "services", 118),
    ]
    .iter()
    .enumerate()
    {
        let r = Rect(x, 11, *width, 33);
        let hover = hot(a, r, Tab(i));
        if i == a.page || hover {
            c.rounded(r, 7, if i == a.page { 0xe2e2e2 } else { 0x333334 })
        }
        let ink = if i == a.page { BG } else { TEXT };
        c.icon(x + 20, 27, icon, ink);
        c.left(Rect(x + 35, 10, *width - 39, 34), name, 115, ink);
        x += *width + 2
    }
    for (i, (ic, act)) in [
        ("close", Close),
        ("max", Max),
        ("min", Min),
        (if a.paused { "play" } else { "pause" }, Pause),
        ("menu", Options),
    ]
    .iter()
    .enumerate()
    {
        button(
            c,
            a,
            Rect(w - 46 - 37 * i as i32, 11, 33, 33),
            ic,
            *act,
            *act == Pause && a.paused,
            true,
        )
    }
    if a.page == 0 {
        performance(c, a, Some(plots))
    } else {
        table(c, a)
    }
}

fn scrollbar(c: &mut Canvas, a: &mut App, r: Rect) {
    let max = a.max_scroll();
    if max == 0 {
        return;
    }
    let h = (r.3 * a.visible() as i32 / (max + a.visible()) as i32).max(25);
    let y = (r.3 - h) * a.scroll[a.page] as i32 / max as i32;
    let hover = hot(a, r, Scroll);
    c.rounded(
        Rect(r.0 + 3, r.1 + y, if hover { 6 } else { 4 }, h),
        2,
        if hover { 0x85858a } else { 0x515156 },
    );
}
pub fn refresh(c: &mut Canvas, a: &mut App) {
    let n = a.hits.len();
    performance(c, a, None);
    a.hits.truncate(n);
}
fn performance(c: &mut Canvas, a: &mut App, mut plots: Option<&mut Vec<Plot>>) {
    let (w, h) = (c.w, c.h);
    let side = if w < 940 { 250 } else { 300 };
    if plots.is_some() {
        c.rounded(Rect(1, 55, side - 1, h - 56), 11, SIDE);
        c.rect(Rect(1, 55, side - 1, h - 80), SIDE);
        c.rect(Rect(30, h - 23, side - 30, 22), SIDE);
        c.rect(Rect(side, 55, 1, h - 56), 0x2e2e2e);
        c.left(Rect(17, 64, 175, 34), "Dispositivos", 216, WHITE);
        button(
            c,
            a,
            Rect(side - 59, 64, 42, 33),
            if a.edit { "check" } else { "edit" },
            Edit,
            false,
            true,
        );
        a.scroll[0] = a.scroll[0].min(a.max_scroll());
    }
    let mut n = 0;
    for pos in 0..a.order.len() {
        let i = a.order[pos];
        if !a.edit && a.hidden.contains(&i) {
            continue;
        }
        n += 1;
        if n <= a.scroll[0] {
            continue;
        }
        let y = 101 + 79 * (n - 1 - a.scroll[0]) as i32;
        if y + 76 > h - 40 {
            break;
        }
        let row = Rect(9, y, side - 17, 76);
        let hover = hot(a, row, Device(i));
        let bg = if a.drag == Some(Grip(i)) {
            0x25456a
        } else if a.active == i {
            0x323234
        } else if hover {
            0x292929
        } else {
            SIDE
        };
        if plots.is_some() {
            c.rounded(row, 9, bg);
        }
        let (mx, mw, tx, limit) = if a.edit {
            if plots.is_some() {
                hot(a, Rect(10, y, 31, 76), Grip(i));
                for dx in [0, 4] {
                    for dy in [0, 4, 8] {
                        c.line(25 + dx, y + 33 + dy, 25 + dx, y + 33 + dy, 2.5, TEXT)
                    }
                }
                let sw = Rect(side - 97, y + 27, 22, 22);
                hot(a, sw, Color(i));
                c.rounded(sw, 5, a.inks[i]);
                let on = !a.hidden.contains(&i);
                let toggle = Rect(side - 63, y + 27, 44, 22);
                hot(a, toggle, Show(i));
                c.rounded(toggle, 11, if on { 0x357ee4 } else { 0x414145 });
                c.rounded(
                    Rect(toggle.0 + if on { 24 } else { 2 }, y + 29, 18, 18),
                    9,
                    WHITE,
                );
            }
            (44, 52, 101, side - 203)
        } else {
            (19, 80, 104, side - 119)
        };
        let d = &a.dev[i];
        if let Some(p) = plots.as_mut() {
            p.push(Plot::new(c, Rect(mx, y + 9, mw, 58), i, 0, d, true, bg));
        } else {
            c.rect(Rect(tx - 1, y + 7, limit + 1, 62), bg);
        }
        let title = if !a.edit && matches!(d.color, data::NET | data::DISK) {
            format!("{} ({})", d.title, d.id)
        } else {
            d.title.clone()
        };
        let field = |s: &str| {
            d.fields
                .iter()
                .find(|f| f.0 == s)
                .map(|f| f.1.as_str())
                .unwrap_or("—")
        };
        let mut sub = d.sub.clone();
        let mut value = d.value.clone();
        if d.color == data::NET {
            if d.value == "Sin conexión" {
                sub = "Interfaz inactiva".into()
            } else {
                sub = format!("↑  {}", field("Subida"));
                value = format!("↓  {}", field("Descarga"))
            }
        } else if field("Temperatura") != "—" {
            value.push_str(&format!("  ({})", field("Temperatura")))
        }
        c.left(Rect(tx, y + 8, limit, 21), &title, 116, WHITE);
        c.left(Rect(tx, y + 29, limit, 19), &sub, 14, 0xe4e4e8);
        c.left(Rect(tx, y + 48, limit, 19), &value, 14, WHITE);
    }
    if plots.is_some() {
        scrollbar(c, a, Rect(side - 10, 100, 10, h - 147));
        c.rect(Rect(1, h - 43, side - 1, 1), 0x303030);
        c.rounded(
            Rect(18, h - 27, 11, 11),
            6,
            if a.paused { 0xeac076 } else { 0x50ce96 },
        );
        let status = format!(
            "{}   ·   {}{}",
            if a.paused { "En pausa" } else { "En vivo" },
            SPEED_NAMES[a.speed],
            if a.smooth { "   ·   Suavizado" } else { "" }
        );
        c.left(Rect(42, h - 39, side - 49, 34), &status, 14, DIM);
    }
    let d = &a.dev[a.active];
    let x = side + 26;
    let width = w - 26 - x;
    if plots.is_none() {
        c.rect(
            Rect(
                x - 2,
                66,
                width + 3,
                if d.extra.is_empty() { 58 } else { 81 },
            ),
            BG,
        );
        c.rect(Rect(x - 2, h - 127, width + 3, 119), BG);
    }
    let size = if width >= 600 { 229 } else { 223 };
    let tw = c.width(&d.title, size).min(width / 3);
    let vw = c.width(&d.value, size).min(width / 3);
    c.left(Rect(x, 73, tw + 2, 38), &d.title, size, WHITE);
    c.right(
        Rect(x + width - vw - 2, 73, vw + 2, 38),
        &d.value,
        size,
        WHITE,
    );
    let gap = tw.max(vw) + 12;
    c.center(
        Rect(x + gap, 73, width - 2 * gap, 38),
        &d.model,
        size,
        WHITE,
    );
    let gy = if !d.extra.is_empty() {
        c.center(Rect(x, 113, width, 23), &d.extra, 16, 0xb7b7bd);
        153
    } else {
        128
    };
    plots::detail(c, plots, Rect(x, gy, width, h - 153 - gy), d, a.active);
    c.rect(Rect(x, h - 135, width, 1), 0x303032);
    let step = (width + 12) / 4;
    for (j, (key, val)) in d.fields.iter().take(8).enumerate() {
        let left = x + (j % 4) as i32 * step;
        let top = h - 121 + (j / 4) as i32 * 57;
        c.left(Rect(left, top, step - 9, 18), key, 14, DIM);
        let wifi = d.title == "Wi-Fi" && key.contains("Señal");
        let pad = if wifi { 26 } else { 0 };
        if wifi {
            c.wifi(
                left,
                top + 21,
                val.trim_end_matches('%').parse().unwrap_or(0),
                d.ink,
            )
        }
        c.left(
            Rect(left + pad, top + 20, step - 9 - pad, 24),
            val,
            119,
            WHITE,
        );
    }
}

fn table(c: &mut Canvas, a: &mut App) {
    let (w, h) = (c.w, c.h);
    let svc = a.page == 2;
    let idx = a.page - 1;
    let title = if svc { "Servicios" } else { "Aplicaciones" };
    let heading = 229;
    let tw = c.width(title, heading);
    c.left(Rect(23, 72, tw + 1, 42), title, heading, WHITE);
    let m = &a.models[idx];
    let count = if svc {
        format!("{} de {}", m.shown.len(), m.raw.len())
    } else {
        let apps = m
            .raw
            .iter()
            .filter(|r| !r.group.is_empty())
            .map(|r| &r.app_id)
            .collect::<std::collections::HashSet<_>>()
            .len();
        format!(
            "{} programas · {} procesos",
            apps,
            m.raw.iter().filter(|r| r.nums[0] > 0.).count()
        )
    };
    let bx = w - 235;
    c.left(Rect(33 + tw, 72, bx - tw - 246, 42), &count, 14, DIM);
    let entry = Rect(w - 211, 73, 188, 42);
    hot(a, entry, Search);
    c.rounded(entry, 8, if a.focus { ACCENT } else { 0x38383b });
    c.rounded(entry.inset(1), 7, 0x232324);
    let empty = a.search[idx].is_empty();
    let s = if !empty {
        &a.search[idx]
    } else if svc {
        "Buscar servicio"
    } else {
        "Buscar nombre o PID"
    };
    c.left(entry.inset(12), s, 14, if empty { DIM } else { WHITE });
    if a.focus {
        let caret = if empty { 0 } else { c.width(s, 14).min(161) };
        c.rect(Rect(entry.0 + 11 + caret, 85, 1, 18), WHITE)
    }
    let ops: &[Op] = if svc {
        &[Op::Shutdown, Op::Restart, Op::Start, Op::Info]
    } else {
        &[Op::Kill, Op::Term, Op::Info]
    };
    for (j, &op) in ops.iter().enumerate() {
        let enabled = a.allowed(op);
        button(
            c,
            a,
            Rect(bx - 17 - j as i32 * 42, 73, 34, 42),
            op.icon(),
            Do(op),
            false,
            enabled,
        )
    }
    if !svc {
        button(
            c,
            a,
            Rect(bx - 143, 73, 34, 42),
            "down",
            Expand,
            false,
            true,
        );
        button(
            c,
            a,
            Rect(bx - 185, 73, 34, 42),
            "heat",
            Heat,
            a.models[0].heat,
            true,
        );
    }
    let cols: &[&str] = if svc {
        &["Nombre", "Ámbito", "Estado", "Detalle"]
    } else {
        &[
            "Nombre", "PID", "CPU", "Memoria", "Disco", "Red TCP", "GPU", "VRAM",
        ]
    };
    let cw = if svc {
        ((w - 200) / 5).clamp(112, 146)
    } else {
        ((w - 253) / 7).clamp(82, 101)
    };
    let first = w - 46 - cw * (cols.len() as i32 - 1);
    c.rounded(Rect(23, 125, w - 46, 38), 7, 0x252526);
    c.rect(Rect(23, 148, w - 46, 15), 0x252526);
    for (j, &title) in cols.iter().enumerate() {
        let r = if j == 0 {
            Rect(23, 125, first, 38)
        } else {
            Rect(23 + first + cw * (j - 1) as i32, 125, cw, 38)
        };
        if hot(a, r, Sort(j)) {
            c.rounded(r, 5, 0x343437)
        }
        let m = &a.models[idx];
        let label = if m.order == j {
            format!("{} {}", title, if m.reverse { "↓" } else { "↑" })
        } else {
            title.into()
        };
        if j == 0 {
            c.left(Rect(35, 125, first - 16, 36), &label, 114, TEXT)
        } else {
            c.center(r, &label, if cw < 80 { 112 } else { 114 }, TEXT)
        }
    }
    a.scroll[a.page] = a.scroll[a.page].min(a.max_scroll());
    let colors = [
        0,
        0,
        data::BLUE,
        data::MEM,
        data::DISK,
        data::NET,
        data::GREEN,
        data::GREEN,
    ];
    let start = if svc { 163 } else { 205 };
    let model = &a.models[idx];
    let total = (!svc).then(|| Row::sum("Total".into(), "total".into(), &model.raw, true, false));
    let rows = model
        .shown
        .iter()
        .enumerate()
        .skip(a.scroll[a.page])
        .take(a.visible());
    for (j, r) in total.iter().map(|r| (usize::MAX, r)).chain(rows) {
        let fixed = j == usize::MAX;
        let y = if fixed {
            163
        } else {
            start + 42 * (j - a.scroll[a.page]) as i32
        };
        let area = Rect(23, y, w - 46, 42);
        let base = if fixed {
            0x2c2c30
        } else if model.selected == r.key {
            0x243958
        } else if matches!(a.layer, Layer::None) && area.has(a.cursor.0, a.cursor.1) {
            0x303034
        } else if r.header {
            0x232b36
        } else if j % 2 == 1 {
            0x1d1d1e
        } else {
            BG
        };
        c.rect(area, base);
        if !fixed {
            a.hits.push((area, Select(j)))
        }
        let left = 35 + r.depth as i32 * 18;
        let mut name_x = left;
        if !svc && !fixed {
            if r.header || r.key.starts_with("app:") {
                a.hits.push((Rect(left - 7, y, 24, 42), Toggle(j)));
                c.icon(
                    left + 5,
                    y + 21,
                    if r.open { "expanded" } else { "collapsed" },
                    WHITE,
                );
            }
            name_x += 17;
            if !r.header {
                let area = Rect(name_x, y + 11, 20, 20);
                if r.icon == "mission-center-zero" {
                    c.bitmap(area, include_bytes!("../assets/logo40.rgba"), 40)
                } else if let Some(bitmap) = &r.bitmap {
                    c.bitmap(area, bitmap, crate::icons::SIDE)
                } else {
                    c.icon(
                        name_x + 10,
                        y + 21,
                        if r.group.is_empty() {
                            "services"
                        } else {
                            "apps"
                        },
                        0x99afc3,
                    )
                }
                name_x += 28;
            }
        }
        let style = if fixed || r.header { 215 } else { 315 };
        c.left(
            Rect(name_x, y - 1, 23 + first - name_x - 5, 42),
            &r.name,
            style,
            WHITE,
        );
        for k in 1..cols.len() {
            let cell = Rect(23 + first + cw * (k - 1) as i32, y, cw, 42);
            let num = r.nums[k - 1];
            if !svc && !r.header && model.heat && k > 1 && num > 0. {
                let max = [1., 1., 20., 1024., 10485760., 1048576., 30., 512.][k];
                if num / max > 0.01 {
                    c.rounded(
                        cell.inset(2),
                        4,
                        mix(base, colors[k], (19. + (num / max).min(1.) * 82.) as u32),
                    );
                }
            }
            let ink = if svc && k == 2 {
                match r.cols[1].as_str() {
                    "Activo" => 0x50ce96,
                    "Fallido" => 0xff6969,
                    _ => DIM,
                }
            } else {
                WHITE
            };
            let value_style = if cw < 96 && c.width(&r.cols[k - 1], style) > cw - 3 {
                style - 1
            } else {
                style
            };
            c.center(
                Rect(cell.0 + 1, y, cell.2 - 2, 40),
                &r.cols[k - 1],
                value_style,
                ink,
            )
        }
    }
    if model.raw.is_empty() {
        c.center(
            Rect(30, start + 25, w - 60, 38),
            "Esperando datos…",
            16,
            DIM,
        )
    } else if model.shown.is_empty() {
        c.center(Rect(30, start + 25, w - 60, 38), "Sin resultados", 16, DIM)
    }
    scrollbar(c, a, Rect(w - 22, start, 10, h - start - 47));
    c.left(Rect(23,h-42,w-46,28),if svc{"Servicios de systemd  ·  Sistema y sesión de usuario"}else{"CPU sobre el total del equipo  ·  Memoria proporcional (RSS si no hay acceso)  ·  TCP y disco en ambos sentidos"},14,DIM);
}

fn panel(c: &mut Canvas, hits: &mut Vec<(Rect, Action)>, r: Rect) {
    c.rounded(r.inset(-1), 11, 0x444448);
    c.rounded(r, 10, 0x242426);
    hits.push((r, Ignore))
}
pub fn overlay(c: &mut Canvas, a: &mut App) {
    if matches!(a.layer, Layer::None) {
        return;
    }
    let (w, h) = (c.w, c.h);
    a.hits.clear();
    a.hits.push((Rect(0, 0, w, h), Cancel));
    let over = |r: Rect| r.has(a.cursor.0, a.cursor.1);
    match &a.layer {
        Layer::Settings => {
            let x = w - 392;
            panel(c, &mut a.hits, Rect(x, 54, 236, 292));
            c.left(
                Rect(x + 18, 62, 210, 32),
                "Intervalo de actualización",
                114,
                WHITE,
            );
            for (i, name) in SPEED_NAMES.iter().enumerate() {
                let y = 97 + 37 * i as i32;
                let r = Rect(x + 8, y, 220, 35);
                a.hits.push((r, Speed(i)));
                if over(r) {
                    c.rounded(r, 6, 0x38383b)
                }
                c.rounded(
                    Rect(x + 19, y + 10, 15, 15),
                    8,
                    if i == a.speed { ACCENT } else { 0x58585d },
                );
                c.rounded(
                    Rect(x + 23, y + 14, 7, 7),
                    4,
                    if i == a.speed { WHITE } else { 0x252526 },
                );
                c.left(Rect(x + 46, y, 152, 34), name, 15, WHITE)
            }
            c.rect(Rect(x + 13, 287, 210, 1), 0x454549);
            a.hits.push((Rect(x + 10, 291, 216, 50), Smooth));
            c.left(Rect(x + 18, 291, 160, 50), "Suavizar gráficas", 114, WHITE);
            c.rounded(
                Rect(x + 177, 305, 42, 22),
                11,
                if a.smooth { ACCENT } else { 0x454549 },
            );
            c.rounded(
                Rect(x + if a.smooth { 199 } else { 179 }, 307, 18, 18),
                9,
                WHITE,
            );
        }
        Layer::Color(i) => {
            let side = if w < 940 { 250 } else { 300 };
            let anchor = side - 86;
            let cy = 139
                + (a.order
                    .iter()
                    .position(|v| v == i)
                    .unwrap()
                    .saturating_sub(a.scroll[0]) as i32)
                    * 79;
            let x = anchor - 159;
            let below = cy + 321 < h;
            let y = if below { cy + 29 } else { cy - 321 }.clamp(8, h - 300);
            panel(c, &mut a.hits, Rect(x, y, 320, 292));
            for j in 0..12 {
                let yy = if below { y - 12 + j } else { y + 303 - j };
                c.rect(Rect(anchor - j - 1, yy, 2 * j + 3, 1), 0x444448);
                c.rect(Rect(anchor - j, yy, 2 * j + 1, 1), 0x242426);
            }
            let sq = Rect(x + 16, y + 16, 288, 178);
            let strip = Rect(x + 18, y + 201, 284, 28);
            a.hits.extend([(sq, Square), (strip, Hue)]);
            for (rect, bar) in [(sq, false), (Rect(x + 18, y + 209, 284, 12), true)] {
                let Rect(l, t, width, height) = rect.scale(c.k);
                let radius = (if bar { 6 } else { 9 }) * c.k;
                for v in 0..height {
                    let dy = (radius - v.min(height - 1 - v)).max(0) as f32;
                    let pad = (radius as f32
                        - ((radius * radius) as f32 - (dy - 0.5).max(0.).powi(2)).sqrt())
                    .round() as i32;
                    for u in pad..width - pad {
                        let f = u as f32 / (width - 1) as f32;
                        let ink = if bar {
                            hue(f, 1., 1.)
                        } else {
                            hue(a.rgb.0, f, 1. - v as f32 / (height - 1) as f32)
                        };
                        let n = ((t + v) * c.stride() + l + u) as usize;
                        c.p[n] = ink | 0xff000000;
                    }
                }
            }
            c.marker(
                sq.0 + ((a.rgb.1 * 287.).round() as i32).clamp(9, 279),
                sq.1 + (((1. - a.rgb.2) * 177.).round() as i32).clamp(9, 169),
            );
            c.marker(
                strip.0 + ((a.rgb.0 * 283.).round() as i32).clamp(5, 279),
                y + 215,
            );
            let chip = Rect(x + 16, y + 239, 34, 34);
            c.rounded(chip, 5, mix(a.inks[*i], WHITE, 65));
            c.rounded(chip.inset(1), 4, a.inks[*i]);
            let original = a.dev[*i].color;
            let alt = match original {
                data::MEM => 0xfe8324,
                data::DISK => 0x16cabd,
                data::NET => 0x783dd9,
                data::GREEN => 0x20bf6b,
                _ => original,
            };
            let entry = Rect(x + 58, y + 236, if original == alt { 211 } else { 176 }, 40);
            a.hits.push((entry, Hex));
            c.rounded(entry, 8, if a.hex.len() == 6 { 0x294f76 } else { 0xf17461 });
            c.rounded(entry.inset(2), 6, 0x232324);
            let code = format!("#{}", a.hex);
            let tw = c.width(&code, 115);
            if a.hex_selected {
                c.rect(Rect(x + 71, y + 247, tw, 18), 0x225594)
            } else {
                c.rect(Rect(x + 71 + tw, y + 247, 1, 18), WHITE)
            }
            c.left(Rect(x + 71, y + 236, 150, 40), &code, 115, WHITE);
            for (j, color) in [original, alt].into_iter().enumerate() {
                if j == 1 && original == alt {
                    break;
                }
                let btn = Rect(entry.0 + entry.2 + 7 + j as i32 * 35, y + 236, 28, 40);
                c.rounded(btn, 7, if over(btn) { 0x48484a } else { 0x343436 });
                c.rounded(Rect(btn.0 + 4, btn.1 + 10, 20, 20), 5, color);
                a.hits.push((btn, Palette(color)));
            }
        }
        Layer::Menu(mx, my, sub) => {
            let Some(row) = a.selected() else { return };
            let web = row.nums[0] < 0.;
            let term = if row.key.starts_with("app:") {
                "Terminar aplicación"
            } else {
                "Terminar proceso"
            };
            let info = ("Propiedades", "info", Do(Op::Info));
            let items: &[(&str, &str, Action)] = if a.page == 2 {
                &[
                    ("Iniciar", "play", Do(Op::Start)),
                    ("Reiniciar", "↻", Do(Op::Restart)),
                    ("Detener", "stop", Do(Op::Shutdown)),
                    info,
                ]
            } else if web {
                &[info]
            } else if *sub {
                &[
                    ("Volver", "back", Signals),
                    ("Suspender · STOP", "pause", Do(Op::Stop)),
                    ("Reanudar · CONT", "play", Do(Op::Continue)),
                    ("Interrumpir · INT", "stop", Do(Op::Interrupt)),
                    ("SIGHUP", "↻", Do(Op::Hangup)),
                ]
            } else {
                &[
                    (term, "stop", Do(Op::Term)),
                    ("Forzar cierre", "kill", Do(Op::Kill)),
                    ("Enviar señal", "collapsed", Signals),
                    info,
                ]
            };
            let height = 13 + items.len() as i32 * 45 + if web { 0 } else { 10 };
            let x = (mx - 111).clamp(6, w - 228);
            let y = if my + height + 8 < h {
                my + 2
            } else {
                my - height - 2
            }
            .clamp(6, h - height - 6);
            let panel = Rect(x, y, 222, height);
            c.rounded(panel, 12, 0x39393b);
            c.rounded(panel.inset(1), 11, 0x202021);
            a.hits.push((panel, Ignore));
            let mut top = y + 7;
            for (j, &(title, icon, action)) in items.iter().enumerate() {
                if j > 0 && (action == Do(Op::Info) || (*sub && j == 1)) {
                    c.rect(Rect(x + 13, top + 4, 196, 1), 0x414144);
                    top += 10;
                }
                let r = Rect(x + 7, top, 208, 44);
                let ok = match action {
                    Do(op) => a.allowed(op),
                    Signals => *sub || a.allowed(Op::Stop),
                    _ => false,
                };
                if ok {
                    a.hits.push((r, action));
                    if over(r) {
                        c.rounded(r, 6, 0x39393c)
                    }
                }
                c.icon(x + 27, top + 22, icon, if ok { 0xbfc2c7 } else { 0x707073 });
                c.left(
                    Rect(x + 45, top, 160, 44),
                    title,
                    14,
                    if ok { WHITE } else { 0x737377 },
                );
                top += 45;
            }
        }
        Layer::Dialog(title, body) => {
            for p in c.p.iter_mut() {
                *p = mix(*p, 0, 78)
            }
            let max = (w - 112).min(660);
            let mut lines = Vec::new();
            for s in body.lines() {
                let mut part = String::new();
                for ch in s.chars().take(2048) {
                    part.push(ch);
                    if c.width(&part, 14) > max {
                        part.pop();
                        lines.push(std::mem::take(&mut part));
                        part.push(ch)
                    }
                }
                lines.push(part);
            }
            lines.truncate(((h - 135) / 17) as usize);
            let bw = lines.iter().map(|s| c.width(s, 14)).max().unwrap_or(0);
            let width = (c.width(title, 221).max(bw) + 62).clamp(320, w - 40);
            let height = 103 + 17 * lines.len() as i32;
            let (x, y) = ((w - width) / 2, (h - height) / 2);
            let box_r = Rect(x, y, width, height);
            c.rounded(box_r, 12, 0x323234);
            c.rounded(box_r.inset(1), 11, BG);
            a.hits.push((box_r, Ignore));
            c.center(Rect(x + 18, y + 14, width - 36, 38), title, 221, 0xeeeeee);
            for (j, s) in lines.iter().enumerate() {
                c.left(
                    Rect((w - bw) / 2, y + 57 + 17 * j as i32, bw + 2, 17),
                    s,
                    14,
                    0xeeeeee,
                )
            }
            let close = Rect(x + 4, y + height - 35, width - 8, 31);
            if over(close) {
                c.rounded(close, 8, 0x303030)
            }
            c.center(close, "Cerrar", 14, TEXT);
            a.hits.push((close, Cancel));
        }
        Layer::Ask(..) => {
            for v in c.p.iter_mut() {
                *v = mix(*v, 0, 122)
            }
            let x = w / 2 - 244;
            let y = h / 2 - 134;
            panel(c, &mut a.hits, Rect(x, y, 488, 268));
            let (title, body, verb) = match &a.layer {
                Layer::Ask(op, _, target) => {
                    ("Confirmar acción", target.as_str(), Some(op.title()))
                }
                _ => unreachable!(),
            };
            c.left(Rect(x + 23, y + 13, 442, 43), title, 221, WHITE);
            for (j, s) in body.lines().take(5).enumerate() {
                c.left(Rect(x + 23, y + 59 + j as i32 * 26, 442, 25), s, 15, TEXT)
            }
            let close = Rect(x + if verb.is_some() { 172 } else { 323 }, y + 208, 141, 40);
            c.rounded(close, 8, 0x39393c);
            c.center(
                close,
                if verb.is_some() { "Cancelar" } else { "Cerrar" },
                115,
                WHITE,
            );
            a.hits.push((close, Cancel));
            if let Some(op) = verb {
                let accept = Rect(x + 323, y + 208, 141, 40);
                c.rounded(accept, 8, 0xac383c);
                c.center(accept, op, 115, WHITE);
                a.hits.push((accept, Confirm))
            }
        }
        Layer::None => (),
    }
}

#[test]
fn refreshed_sample_matches_a_clean_frame() {
    use std::{os::unix::net::UnixStream, sync::mpsc};
    let mut cpu = data::Device::new("cpu", "CPU", "Test", ACCENT, vec!["Uso"; 9]);
    cpu.value = "100%".into();
    cpu.fields = vec![
        ("Velocidad", "3.88 GHz".into()),
        ("Temperatura", "100 °C".into()),
    ];
    for line in &mut cpu.lines {
        line.extend([(0., 1.), (0.5, 99.), (1., 20.)]);
    }
    let mem = data::Device::new(
        "mem",
        "Memoria",
        "RAM",
        data::MEM,
        vec!["Uso", "Disponible", "Caché"],
    );
    for (w, h, k, active, edit) in [
        (1200, 900, 1, 0, false),
        (835, 602, 1, 0, true),
        (1000, 720, 2, 1, true),
    ] {
        let mut font = Type::new();
        let mut app = App::new(
            vec![cpu.clone(), mem.clone()],
            true,
            UnixStream::pair().unwrap().0,
            mpsc::channel().0,
        );
        assert!(app.eco);
        app.active = active;
        app.edit = edit;
        app.hidden.clear();
        let mut pixels = vec![0; (w * h * k * k) as usize];
        let mut c = Canvas {
            p: &mut pixels,
            w,
            h,
            k,
            font: &mut font,
        };
        let mut graphs = Vec::new();
        layout(&mut c, &mut app, &mut graphs);
        for p in &mut graphs {
            p.draw(&mut c, &app.dev, 1., true);
        }
        let hits = app.hits.clone();
        let mut sample = app.dev.clone();
        sample[0].value = "5%".into();
        sample[0].fields[1].1 = "54 °C".into();
        for d in &mut sample {
            for line in &mut d.lines {
                line.push_back((1.5, 5.));
            }
        }
        app.update(crate::app::Update::Devices(sample));
        refresh(&mut c, &mut app);
        for p in &mut graphs {
            p.rescale(&app.dev);
            p.draw(&mut c, &app.dev, 1.5, true);
        }
        assert_eq!(app.hits, hits);
        let actual = c.p.to_vec();
        layout(&mut c, &mut app, &mut graphs);
        for p in &mut graphs {
            p.draw(&mut c, &app.dev, 1.5, true);
        }
        let bad = actual
            .iter()
            .zip(c.p.iter())
            .position(|(x, y)| x != y)
            .map(|i| (i % c.stride() as usize, i / c.stride() as usize));
        assert_eq!(bad, None, "{w}x{h} at scale {k}");
    }
}
