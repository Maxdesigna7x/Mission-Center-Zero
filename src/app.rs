use crate::{
    data::{self, Device, Monitor},
    gpu,
    lists::{self, Model, Row},
    paint::Rect,
};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};

pub const SPEEDS: [u64; 5] = [250, 500, 1000, 2000, 5000];
pub const SPEED_NAMES: [&str; 5] = ["0,25 s", "0,5 s", "1 s", "2 s", "5 s"];
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Action {
    Tab(usize),
    Device(usize),
    Edit,
    Show(usize),
    Grip(usize),
    Color(usize),
    Options,
    Pause,
    Speed(usize),
    Smooth,
    Close,
    Max,
    Min,
    Move,
    Search,
    Heat,
    Expand,
    Sort(usize),
    Select(usize),
    Toggle(usize),
    Do(Op),
    Signals,
    Hex,
    Cancel,
    Confirm,
    Palette(u32),
    Hue,
    Square,
    Scroll,
    Ignore,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Op {
    Info,
    Term,
    Kill,
    Stop,
    Continue,
    Interrupt,
    Hangup,
    Start,
    Restart,
    Shutdown,
}
impl Op {
    pub fn title(self) -> &'static str {
        match self {
            Self::Info => "Propiedades",
            Self::Term => "Terminar",
            Self::Kill => "Forzar cierre",
            Self::Stop => "Suspender",
            Self::Continue => "Reanudar",
            Self::Interrupt => "Enviar SIGINT",
            Self::Hangup => "Enviar SIGHUP",
            Self::Start => "Iniciar",
            Self::Restart => "Reiniciar",
            Self::Shutdown => "Detener",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Term | Self::Shutdown => "stop",
            Self::Kill => "close",
            Self::Start | Self::Continue => "play",
            Self::Restart | Self::Hangup => "↻",
            Self::Interrupt => "stop",
            Self::Stop => "pause",
        }
    }
}
#[derive(Default)]
pub enum Layer {
    #[default]
    None,
    Settings,
    Color(usize),
    Menu(i32, i32, bool),
    Dialog(String, String),
    Ask(Op, Vec<Row>, String),
}
pub fn hue(h: f32, s: f32, v: f32) -> u32 {
    let sector = h.clamp(0., 1.) * 6.;
    let f = |n: f32| {
        let a = (n + sector) % 6.;
        (255. * v * (1. - s * a.min(4. - a).clamp(0., 1.))).round() as u32
    };
    (f(5.) << 16) | (f(3.) << 8) | f(1.)
}
fn hsv(c: u32) -> (f32, f32, f32) {
    let r = (c >> 16) as f32 / 255.;
    let g = ((c >> 8) & 255) as f32 / 255.;
    let b = (c & 255) as f32 / 255.;
    let v = r.max(g).max(b);
    let d = v - r.min(g).min(b);
    if d == 0. {
        return (0., 0., v);
    }
    let h = if r == v {
        (g - b) / d
    } else if g == v {
        2. + (b - r) / d
    } else {
        4. + (r - g) / d
    };
    (h.rem_euclid(6.) / 6., d / v, v)
}
pub struct App {
    pub dev: Vec<Device>,
    pub active: usize,
    pub page: usize,
    pub order: Vec<usize>,
    pub hidden: HashSet<usize>,
    pub speed: usize,
    pub smooth: bool,
    pub paused: bool,
    pub edit: bool,
    pub layer: Layer,
    pub models: [Model; 2],
    pub focus: bool,
    pub search: [String; 2],
    pub scroll: [usize; 3],
    pub cursor: (i32, i32),
    pub hits: Vec<(Rect, Action)>,
    pub generation: u64,
    pub layout_id: u64,
    pub time: f64,
    pub drag: Option<Action>,
    pub rgb: (f32, f32, f32),
    pub hex: String,
    pub hex_selected: bool,
    query_id: u64,
    pub eco: bool,
    pub quit: bool,
    pub checking: bool,
    pub width: i32,
    pub height: i32,
    last_click: Option<(Instant, String)>,
    prefs: PathBuf,
    pub inks: Vec<u32>,
    command: Option<Sender<(usize, u64, bool, bool)>>,
    pub notices: Sender<Update>,
    pub wake: UnixStream,
}
pub enum Update {
    Devices(Vec<Device>),
    Rows(usize, Vec<Row>),
    Notice(String),
    Details(u64, String),
}
impl App {
    pub fn new(
        dev: Vec<Device>,
        checking: bool,
        wake: UnixStream,
        notices: Sender<Update>,
    ) -> Self {
        let prefs = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
            })
            .join("mission-center-zero/settings");
        let inks = dev.iter().map(|d| d.color).collect();
        let mut a = Self {
            dev,
            active: 0,
            page: 0,
            order: vec![],
            hidden: HashSet::new(),
            speed: 1,
            smooth: true,
            paused: false,
            edit: false,
            layer: Layer::None,
            models: [
                Model {
                    order: 3,
                    reverse: true,
                    heat: true,
                    ..Default::default()
                },
                Model {
                    svc: true,
                    ..Default::default()
                },
            ],
            focus: false,
            search: Default::default(),
            scroll: [0; 3],
            cursor: (-1, -1),
            hits: vec![],
            generation: 1,
            layout_id: 1,
            time: -100.,
            drag: None,
            rgb: (0., 0., 0.),
            hex: String::new(),
            hex_selected: false,
            query_id: 0,
            eco: true,
            quit: false,
            checking,
            width: 1200,
            height: 900,
            last_click: None,
            prefs,
            inks,
            command: None,
            notices,
            wake,
        };
        if let Ok(s) = fs::read_to_string(&a.prefs) {
            for line in s.lines() {
                let mut args = line.split_whitespace();
                let Some(id) = args.next() else { continue };
                if id == "@refresh" {
                    a.speed = args
                        .next()
                        .and_then(|s| s.parse().ok())
                        .filter(|i: &usize| *i < 5)
                        .unwrap_or(1);
                    a.smooth = args.next() != Some("off");
                } else if let Some(i) = a.dev.iter().position(|d| d.id == id) {
                    if !a.order.contains(&i) {
                        a.order.push(i)
                    }
                    if args.next() == Some("hide") {
                        a.hidden.insert(i);
                    }
                    if let Some(rgb) = args
                        .next()
                        .and_then(|v| u32::from_str_radix(v, 16).ok())
                        .filter(|v| *v <= 0xffffff)
                    {
                        a.inks[i] = rgb;
                        a.dev[i].ink = rgb;
                    }
                }
            }
        }
        for i in 0..a.dev.len() {
            if !a.order.contains(&i) {
                a.order.push(i)
            }
        }
        if a.hidden.len() == a.dev.len() {
            a.hidden.clear()
        }
        a.active = *a.order.iter().find(|i| !a.hidden.contains(i)).unwrap();
        a.advance();
        a
    }
    fn save(&self) {
        if self.checking {
            return;
        }
        let mut text = format!(
            "@refresh {} {}\n",
            self.speed,
            if self.smooth { "on" } else { "off" }
        );
        for &i in &self.order {
            text.push_str(&format!(
                "{} {} {:06x}\n",
                self.dev[i].id,
                if self.hidden.contains(&i) {
                    "hide"
                } else {
                    "show"
                },
                self.inks[i]
            ))
        }
        let tmp = self.prefs.with_extension(std::process::id().to_string());
        if let Err(e) = fs::create_dir_all(self.prefs.parent().unwrap())
            .and_then(|_| fs::write(&tmp, text))
            .and_then(|_| fs::rename(&tmp, &self.prefs))
        {
            eprintln!("Preferencias: {e}")
        }
    }
    pub fn advance(&mut self) {
        if self.paused {
            return;
        }
        let end = self.dev[0].stamp;
        self.time = if self.smooth {
            (data::clock() - SPEEDS[self.speed] as f64 / 1000.)
                .min(end)
                .max(self.time)
        } else {
            end
        }
    }
    pub fn animating(&self) -> bool {
        self.smooth
            && !self.paused
            && self.page == 0
            && self.time < self.dev[0].stamp
            && matches!(self.layer, Layer::None)
    }
    pub fn dirty(&mut self) {
        self.generation += 1;
        self.layout_id = self.generation;
    }
    pub fn update(&mut self, msg: Update) {
        match msg {
            Update::Devices(mut d) => {
                if self.paused {
                    return;
                }
                for (v, ink) in d.iter_mut().zip(&self.inks) {
                    v.ink = *ink
                }
                let reuse = matches!(self.layer, Layer::None)
                    && self.dev[self.active].extra.is_empty() == d[self.active].extra.is_empty()
                    && self.dev[self.active].lines.len() == d[self.active].lines.len();
                self.dev = d;
                if self.page != 0 {
                    return;
                }
                self.advance();
                if reuse {
                    // The data changed, but the hit targets and graph geometry did not.
                    self.generation += 1;
                    return;
                }
            }
            Update::Rows(p, rows) => {
                if self.paused || p != self.page {
                    return;
                }
                let m = &mut self.models[p - 1];
                // A sample can arrive between presentation and a pointer press.
                // Keep each painted hit bound to its row identity until repaint.
                let keys: Vec<_> = self
                    .hits
                    .iter()
                    .map(|(_, action)| match action {
                        Action::Select(i) | Action::Toggle(i) => {
                            m.shown.get(*i).map(|r| r.key.clone())
                        }
                        _ => None,
                    })
                    .collect();
                // Keep the group membership and values the user clicked on.
                // Dismiss the menu if its target vanishes.
                if matches!(self.layer, Layer::Menu(..))
                    && rows.iter().any(|r| {
                        r.key == m.selected
                            || (!r.app_id.is_empty()
                                && m.selected.strip_prefix("app:") == Some(&r.app_id))
                    })
                {
                    return;
                }
                m.raw = rows;
                m.sort();
                if !m.shown.iter().any(|r| r.key == m.selected) {
                    m.selected.clear();
                    if matches!(self.layer, Layer::Menu(..)) {
                        self.layer = Layer::None;
                        self.hits.clear()
                    }
                }
                for ((_, action), key) in self.hits.iter_mut().zip(keys) {
                    if let Action::Select(i) | Action::Toggle(i) = action {
                        if let Some(j) = key.and_then(|k| m.shown.iter().position(|r| r.key == k)) {
                            *i = j;
                        } else {
                            *action = Action::Ignore
                        }
                    }
                }
            }
            Update::Details(id, text) => {
                if id != self.query_id {
                    return;
                }
                if let Layer::Dialog(_, body) = &mut self.layer {
                    if body == "Consultando systemd…" {
                        *body = text
                    }
                }
            }
            Update::Notice(s) => {
                self.hits.clear();
                self.layer = Layer::Dialog("Mission Center".into(), s)
            }
        }
        self.dirty()
    }
    fn current(&self) -> (usize, u64, bool, bool) {
        (
            if self.paused { 3 } else { self.page },
            SPEEDS[self.speed],
            self.eco && self.page != 1 && self.dev[self.active].id != "gpu",
            self.page == 0 && self.dev[self.active].color == data::NET,
        )
    }
    pub fn start(&mut self, monitor: Monitor) {
        let (tx, rx) = mpsc::channel();
        self.command = Some(tx);
        let notices = self.notices.clone();
        let wake = self.wake.try_clone().unwrap();
        let init = self.current();
        std::thread::spawn(move || worker(monitor, notices, wake, rx, init));
    }
    pub fn hit(&self) -> (Rect, Action) {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.has(self.cursor.0, self.cursor.1))
            .copied()
            .unwrap_or((Rect::default(), Action::Ignore))
    }
    pub fn move_to(&mut self, x: i32, y: i32) {
        let before = self.hit().1;
        self.cursor = (x, y);
        match self.drag {
            Some(Action::Square | Action::Hue) => self.choose(),
            Some(Action::Scroll) => {
                let top = if self.page == 0 {
                    100
                } else if self.page == 1 {
                    205
                } else {
                    163
                };
                let frac =
                    ((y - top) as f32 / (self.height - top - 47).max(1) as f32).clamp(0., 1.);
                self.scroll[self.page] = (self.max_scroll() as f32 * frac).round() as usize;
                self.dirty()
            }
            _ if self.hit().1 != before => self.dirty(),
            _ => (),
        }
    }
    pub fn release(&mut self) {
        if let Some(a) = self.drag.take() {
            if let Action::Grip(i) = a {
                if let Action::Grip(j) | Action::Device(j) | Action::Show(j) | Action::Color(j) =
                    self.hit().1
                {
                    let x = self.order.iter().position(|v| *v == i).unwrap();
                    let y = self.order.iter().position(|v| *v == j).unwrap();
                    self.order.remove(x);
                    self.order.insert(y, i);
                }
            }
            self.save();
            self.dirty()
        }
    }
    pub fn visible(&self) -> usize {
        if self.page == 0 {
            ((self.height - 141) / 79).max(1) as usize
        } else {
            ((self.height - if self.page == 1 { 252 } else { 210 }) / 42).max(1) as usize
        }
    }
    pub fn max_scroll(&self) -> usize {
        let n = if self.page == 0 {
            self.dev.len() - if self.edit { 0 } else { self.hidden.len() }
        } else {
            self.models[self.page - 1].shown.len()
        };
        n.saturating_sub(self.visible())
    }
    pub fn wheel(&mut self, n: i32) {
        if !matches!(self.layer, Layer::None) {
            return;
        }
        let max = self.max_scroll();
        self.hits.clear();
        self.scroll[self.page] = (self.scroll[self.page] as i32)
            .saturating_add(n)
            .clamp(0, max as i32) as usize;
        self.dirty()
    }
    fn search_changed(&mut self) {
        let m = &mut self.models[self.page - 1];
        self.hits.clear();
        m.query = self.search[self.page - 1].to_lowercase();
        m.sort();
        m.selected.clear();
        self.scroll[self.page] = 0;
        self.dirty()
    }
    pub fn key(&mut self, key: u32, ch: Option<char>, ctrl: bool) {
        if key == 1 {
            if matches!(self.layer, Layer::Menu(_, _, true)) {
                self.act(Action::Signals, false)
            } else if !matches!(self.layer, Layer::None) {
                self.act(Action::Cancel, false)
            } else if self.focus {
                self.focus = false;
                self.search[self.page - 1].clear();
                self.search_changed()
            } else if self.edit {
                self.act(Action::Edit, false)
            } else {
                self.quit = true
            }
            return;
        }
        if let Layer::Color(i) = self.layer {
            if key == 28 {
                self.act(Action::Cancel, false);
                return;
            }
            if ctrl && key == 30 {
                self.hex_selected = true;
                self.dirty();
                return;
            }
            if key == 14 || ch.is_some_and(|c| c.is_ascii_hexdigit()) {
                if self.hex_selected {
                    self.hex.clear()
                }
                self.hex_selected = false;
            }
            if key == 14 {
                self.hex.pop();
            }
            if let Some(c) = ch.filter(char::is_ascii_hexdigit) {
                if self.hex.len() == 6 {
                    self.hex.clear()
                }
                self.hex.push(c);
                if self.hex.len() == 6 {
                    self.set_color(i, u32::from_str_radix(&self.hex, 16).unwrap());
                }
            }
            self.dirty();
            return;
        }
        if !matches!(self.layer, Layer::None) {
            if key == 28 && matches!(self.layer, Layer::Dialog(..)) {
                self.act(Action::Cancel, false)
            }
            return;
        }
        if ctrl {
            match key {
                2..=4 => self.act(Action::Tab((key - 2) as usize), false),
                33 => {
                    if self.page == 0 {
                        self.act(Action::Tab(1), false)
                    }
                    self.act(Action::Search, false)
                }
                30 if self.focus => {
                    self.search[self.page - 1].clear();
                    self.search_changed()
                }
                _ => (),
            }
        } else if self.focus {
            let s = &mut self.search[self.page - 1];
            if key == 14 {
                s.pop();
            } else if key == 28 {
                self.focus = false
            } else if let Some(c) = ch.filter(|c| !c.is_control()) {
                if s.len() < 96 {
                    s.push(c)
                }
            }
            self.search_changed()
        } else {
            match key {
                57 => self.act(Action::Pause, false),
                103 => self.wheel(-1),
                108 => self.wheel(1),
                104 => self.wheel(-(self.visible() as i32)),
                109 => self.wheel(self.visible() as i32),
                102 => self.wheel(-100000),
                107 => self.wheel(100000),
                _ => (),
            }
        }
    }
    fn set_color(&mut self, i: usize, c: u32) {
        self.dev[i].ink = c;
        self.inks[i] = c;
        self.rgb = hsv(c);
        self.hex = format!("{c:06X}");
        self.dirty()
    }
    fn choose(&mut self) {
        let Layer::Color(i) = self.layer else { return };
        let Some((r, _)) = self.hits.iter().find(|(_, a)| Some(*a) == self.drag) else {
            return;
        };
        let x = ((self.cursor.0 - r.0) as f32 / (r.2 - 1) as f32).clamp(0., 1.);
        let y = ((self.cursor.1 - r.1) as f32 / (r.3 - 1) as f32).clamp(0., 1.);
        if self.drag == Some(Action::Hue) {
            self.rgb.0 = x
        } else {
            self.rgb.1 = x;
            self.rgb.2 = 1. - y
        }
        self.hex_selected = false;
        let c = hue(self.rgb.0, self.rgb.1, self.rgb.2);
        self.dev[i].ink = c;
        self.inks[i] = c;
        self.hex = format!("{c:06X}");
        self.dirty()
    }
    pub fn selected(&self) -> Option<&Row> {
        if self.page == 0 {
            return None;
        }
        let m = &self.models[self.page - 1];
        m.shown.iter().find(|r| r.key == m.selected)
    }
    pub fn allowed(&self, op: Op) -> bool {
        let Some(r) = self.selected() else {
            return false;
        };
        if self.page == 2 {
            return match op {
                Op::Start => r.cols[1] != "Activo",
                Op::Shutdown => r.cols[1] == "Activo",
                Op::Restart | Op::Info => true,
                _ => false,
            };
        }
        if op == Op::Info {
            return !r.header;
        }
        let can = |r: &Row| {
            let pid = r.nums[0] as u32;
            pid > 1 && pid != std::process::id() && lists::owned(pid)
        };
        if r.key.starts_with("app:") {
            self.models[0].query.is_empty()
                && self.models[0]
                    .raw
                    .iter()
                    .filter(|v| v.app_id == r.app_id)
                    .all(can)
        } else {
            can(r)
        }
    }
    fn operation(&mut self, op: Op) {
        if !self.allowed(op) {
            return;
        }
        let r = self.selected().unwrap().clone();
        if op == Op::Info {
            if self.page == 2 {
                let title = format!("{} · {}", r.name, r.cols[0]);
                if self.checking {
                    self.layer = Layer::Dialog(title, format!("{} · {}", r.cols[1], r.cols[2]));
                    return;
                }
                self.query_id += 1;
                let id = self.query_id;
                let tx = self.notices.clone();
                let Ok(mut wake) = self.wake.try_clone() else {
                    return;
                };
                self.layer = Layer::Dialog(title, "Consultando systemd…".into());
                std::thread::spawn(move || {
                    let _ = tx.send(Update::Details(id, lists::service_info(&r)));
                    let _ = wake.write(&[1]);
                });
            } else if r.nums[0] < 0. {
                self.layer=Layer::Dialog(r.name,"Aplicación web de Chrome. Comparte procesos con el navegador. Puedes cerrarla desde su ventana.".into());
            } else {
                let (title, path) = if r.key.starts_with("app:") {
                    let count = self.models[0]
                        .raw
                        .iter()
                        .filter(|v| v.app_id == r.app_id && v.nums[0] > 0.)
                        .count();
                    (
                        format!(
                            "{} · {count} {}",
                            r.name,
                            if count == 1 { "proceso" } else { "procesos" }
                        ),
                        r.app_id,
                    )
                } else {
                    let pid = r.nums[0] as u32;
                    (
                        format!("{}  ·  PID {pid}", r.name),
                        fs::read_link(format!("/proc/{pid}/exe"))
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|_| "—".into()),
                    )
                };
                let body=format!("{}\n\nCPU   {}     ·     Memoria   {}\nDisco   {}     ·     TCP   {}\nGPU   {}     ·     VRAM   {}\nHilos   {}",path,r.cols[1],r.cols[2],r.cols[3],r.cols[4],r.cols[5],r.cols[6],r.threads);
                self.layer = Layer::Dialog(title, body);
            }
        } else {
            let mut desc = r.name.clone();
            let targets = if r.key.starts_with("app:") {
                let group: Vec<Row> = self.models[0]
                    .raw
                    .iter()
                    .filter(|v| v.app_id == r.app_id)
                    .cloned()
                    .collect();
                desc.push_str(&format!(" · {} procesos", group.len()));
                group
            } else {
                desc.push_str(&format!(" · {}", r.cols[0]));
                vec![r]
            };
            self.layer = Layer::Ask(op, targets, desc);
        }
    }
    fn confirm(&mut self) {
        let Layer::Ask(op, targets, _) = std::mem::take(&mut self.layer) else {
            return;
        };
        if self.checking || targets.is_empty() {
            return;
        }
        let tx = self.notices.clone();
        let mut wake = self.wake.try_clone().unwrap();
        std::thread::spawn(move || {
            let result = match op {
                Op::Start | Op::Restart | Op::Shutdown => {
                    let Some((user, unit)) = targets[0].key.split_once(':') else {
                        return;
                    };
                    if !unit.ends_with(".service") {
                        return;
                    }
                    let verb = match op {
                        Op::Start => "start",
                        Op::Restart => "restart",
                        _ => "stop",
                    };
                    std::process::Command::new("/usr/bin/systemctl")
                        .args([
                            if user == "true" { "--user" } else { "--system" },
                            verb,
                            "--",
                            unit,
                        ])
                        .output()
                        .map_err(|e| e.to_string())
                        .and_then(|out| {
                            if out.status.success() {
                                Ok(())
                            } else {
                                Err(String::from_utf8_lossy(&out.stderr).into_owned())
                            }
                        })
                }
                _ => targets.iter().try_for_each(|r| {
                    lists::signal(
                        r,
                        match op {
                            Op::Term => libc::SIGTERM,
                            Op::Kill => libc::SIGKILL,
                            Op::Continue => libc::SIGCONT,
                            Op::Stop => libc::SIGSTOP,
                            Op::Interrupt => libc::SIGINT,
                            Op::Hangup => libc::SIGHUP,
                            _ => 0,
                        },
                    )
                }),
            };
            if let Err(err) = result {
                let _ = tx.send(Update::Notice(err));
                let _ = wake.write(&[1]);
            }
        });
    }
    pub fn act(&mut self, action: Action, right: bool) {
        use Action::*;
        if self.page == 0
            && matches!(
                action,
                Search | Select(_) | Toggle(_) | Sort(_) | Expand | Heat | Do(_)
            )
        {
            return;
        }
        let before = self.current();
        if right && !matches!(action, Select(_)) {
            if !matches!(self.layer, Layer::None) {
                self.act(Cancel, false)
            }
            self.last_click = None;
            return;
        }
        // Drop obsolete targets while waiting for the next frame.
        if !matches!(
            action,
            Grip(_) | Square | Hue | Scroll | Ignore | Search | Pause | Heat | Select(_)
        ) {
            self.hits.clear();
        }
        if !matches!(action, Select(_)) {
            self.last_click = None
        }
        self.focus = action == Search;
        match action {
            Tab(i) => {
                self.page = i;
                self.paused = false;
                self.layer = Layer::None;
                self.last_click = None;
                self.drag = None;
                self.advance()
            }
            Edit => {
                self.edit = !self.edit;
                self.scroll[0] = 0;
                self.save()
            }
            Show(i) | Device(i) if self.edit => {
                if !self.hidden.remove(&i) && self.hidden.len() + 1 < self.dev.len() {
                    self.hidden.insert(i);
                }
                if self.hidden.contains(&self.active) {
                    self.active = *self
                        .order
                        .iter()
                        .find(|j| !self.hidden.contains(j))
                        .unwrap()
                }
                self.save();
            }
            Device(i) => self.active = i,
            Grip(_) | Scroll => self.drag = Some(action),
            Color(i) => {
                self.hex_selected = true;
                self.set_color(i, self.inks[i]);
                self.layer = Layer::Color(i)
            }
            Hex => self.hex_selected = true,
            Signals => {
                if let Layer::Menu(_, _, sub) = &mut self.layer {
                    *sub = !*sub
                }
            }
            Palette(c) => {
                self.hex_selected = false;
                if let Layer::Color(i) = self.layer {
                    self.set_color(i, c)
                }
            }
            Hue | Square => {
                self.drag = Some(action);
                self.choose()
            }
            Options => self.layer = Layer::Settings,
            Speed(i) => {
                self.speed = i;
                self.save()
            }
            Smooth => {
                self.smooth = !self.smooth;
                self.advance();
                self.save()
            }
            Pause => {
                self.paused = !self.paused;
                self.advance()
            }
            Close => self.quit = true,
            Cancel => {
                if matches!(self.layer, Layer::Color(_)) {
                    self.save()
                }
                self.layer = Layer::None
            }
            Confirm => self.confirm(),
            Heat => self.models[0].heat = !self.models[0].heat,
            Expand => {
                let m = &mut self.models[0];
                m.closed.clear();
                if m.expanded.is_empty() {
                    m.expanded = m
                        .raw
                        .iter()
                        .filter(|r| !r.app_id.is_empty())
                        .map(|r| format!("app:{}", r.app_id))
                        .collect()
                } else {
                    m.expanded.clear()
                }
                m.sort()
            }
            Sort(i) => {
                let m = &mut self.models[self.page - 1];
                m.reverse = if m.order == i {
                    !m.reverse
                } else {
                    self.page == 1 && i >= 2
                };
                m.order = i;
                m.sort();
                self.scroll[self.page] = 0
            }
            Select(i) | Toggle(i) => {
                let m = &mut self.models[self.page - 1];
                let Some(row) = m.shown.get(i) else { return };
                if right && row.header {
                    return;
                }
                let key = row.key.clone();
                if matches!(action, Toggle(_)) {
                    let set = if row.header {
                        &mut m.closed
                    } else {
                        &mut m.expanded
                    };
                    if !set.remove(&key) {
                        set.insert(key);
                    }
                    m.sort()
                } else {
                    m.selected = key.clone();
                    let double = self
                        .last_click
                        .as_ref()
                        .is_some_and(|(at, k)| *k == key && at.elapsed().as_millis() < 360);
                    self.last_click = (!right && !double).then(|| (Instant::now(), key));
                    if right {
                        self.layer = Layer::Menu(self.cursor.0, self.cursor.1, false)
                    } else if double {
                        self.operation(Op::Info)
                    }
                    if !matches!(self.layer, Layer::None) {
                        self.hits.clear()
                    }
                }
            }
            Do(op) => self.operation(op),
            _ => (),
        }
        if self.current() != before {
            if let Some(tx) = &self.command {
                let _ = tx.send(self.current());
            }
        }
        self.dirty()
    }
}

fn worker(
    mut monitor: Monitor,
    tx: Sender<Update>,
    mut wake: UnixStream,
    rx: Receiver<(usize, u64, bool, bool)>,
    (mut page, mut ms, mut shared, mut network): (usize, u64, bool, bool),
) {
    let mut tracker = lists::Tracker::default();
    let mut gpu = gpu::Sampler::default();
    let mut due = Instant::now();
    let mut initial = true;
    let mut native = false;
    loop {
        let cmd = if page == 3 {
            rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(due.saturating_duration_since(Instant::now()))
        };
        match cmd {
            Ok((p, m, share, net)) => {
                if page == 3 || ms != m || share != shared || network != net {
                    due = Instant::now()
                }
                page = p;
                ms = m;
                shared = share;
                network = net;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            _ => (),
        }
        if page == 3 {
            continue;
        }
        if Instant::now() >= due {
            due = Instant::now() + Duration::from_millis(ms);
            // Stay native after the first detailed query to avoid driver churn.
            let sample = if shared && !native {
                data::sidebar_gpu()
            } else {
                None
            };
            let sample = sample.unwrap_or_else(|| {
                native = true;
                gpu.sample()
            });
            monitor.update(Some(&sample), initial, network);
            initial = false;
            if tx.send(Update::Devices(monitor.devices.clone())).is_err() {
                return;
            }
            let _ = wake.write(&[1]);
        }
        if page != 0 {
            let rows = if page == 1 {
                tracker.processes(gpu.nvidia.as_ref())
            } else {
                lists::services()
            };
            if tx.send(Update::Rows(page, rows)).is_err() {
                return;
            }
            let _ = wake.write(&[1]);
        }
    }
}

#[test]
fn colors_roundtrip() {
    for c in [0x338ae8, 0x64d0ff, 0xff4848, 0xaabbcc, 0, 0xffffff] {
        let (h, s, v) = hsv(c);
        assert_eq!(hue(h, s, v), c);
    }
}
