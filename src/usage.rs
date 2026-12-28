//! Drive the same painted targets and state machine as Wayland. Use isolated
//! rows and app.checking so confirmation cannot dispatch system commands.
use crate::{
    app::{
        Action::{self, *},
        App, Layer, Op, Update,
    },
    data::Device,
    lists::Row,
    paint::*,
    ui,
};
use std::{os::unix::net::UnixStream, sync::mpsc};

struct Session {
    app: App,
    font: Type,
    pixels: Vec<u32>,
}
impl Session {
    fn new() -> Self {
        let dev = (0..9)
            .map(|i| Device::new(&format!("test{i}"), "CPU", "Test", ACCENT, vec!["Uso"]))
            .collect();
        let mut app = App::new(dev, true, UnixStream::pair().unwrap().0, mpsc::channel().0);
        app.width = 960;
        app.height = 602;
        app.hidden.clear();
        app.order = (0..9).collect();
        app.active = 0;
        let mut s = Self {
            app,
            font: Type::new(),
            pixels: Vec::new(),
        };
        s.paint();
        s
    }
    fn paint(&mut self) {
        let (w, h) = (self.app.width, self.app.height);
        self.pixels.resize((w * h) as usize, 0);
        let mut c = Canvas {
            w,
            h,
            p: &mut self.pixels,
            k: 1,
            font: &mut self.font,
        };
        let mut plots = vec![];
        ui::layout(&mut c, &mut self.app, &mut plots);
        for mut plot in plots {
            plot.draw(&mut c, &self.app.dev, 60., self.app.smooth);
        }
        ui::overlay(&mut c, &mut self.app);
    }
    fn target(&self, a: Action) -> Rect {
        self.app
            .hits
            .iter()
            .rev()
            .find(|(_, act)| *act == a)
            .unwrap_or_else(|| panic!("missing {a:?} in {:?}", self.app.hits))
            .0
    }
    fn press(&mut self, a: Action, right: bool) {
        let r = self.target(a);
        let (x, y) = if a == Cancel && !matches!(self.app.layer, Layer::Dialog(..) | Layer::Ask(..))
        {
            (8, 60)
        } else {
            r.mid()
        };
        self.app.move_to(x, y);
        assert_eq!(self.app.hit().1, a);
        self.app.act(self.app.hit().1, right);
    }
    fn click(&mut self, a: Action) {
        self.press(a, false);
        self.app.release();
        self.paint();
    }
    fn drag(&mut self, a: Action, x: i32, y: i32) {
        self.press(a, false);
        self.app.move_to(x, y);
        self.app.release();
        self.paint();
    }
    fn menu(&mut self, i: usize, op: Op) {
        self.press(Select(i), true);
        self.paint();
        assert!(matches!(self.app.layer, Layer::Menu(..)));
        if matches!(op, Op::Stop | Op::Continue | Op::Interrupt | Op::Hangup) {
            self.click(Signals);
            self.click(Signals);
            self.click(Signals);
        }
        self.click(Do(op));
        if op == Op::Info {
            assert!(matches!(self.app.layer, Layer::Dialog(..)));
            self.click(Cancel)
        } else {
            assert!(matches!(&self.app.layer,Layer::Ask(o,t,_) if *o==op && t.len()==1));
            assert!(self.app.checking);
            self.click(Confirm);
        }
        assert!(matches!(self.app.layer, Layer::None));
    }
    fn rows(&mut self, rows: Vec<Row>) {
        self.app.update(Update::Rows(self.app.page, rows));
        self.paint();
    }
}

#[test]
fn devices_settings_and_colors() {
    let mut s = Session::new();
    s.click(Options);
    for i in 0..5 {
        s.click(Speed(i));
        assert_eq!(s.app.speed, i)
    }
    let smooth = s.app.smooth;
    s.click(Smooth);
    assert_ne!(s.app.smooth, smooth);
    s.click(Smooth);
    s.click(Cancel);
    s.click(Pause);
    assert!(s.app.paused);
    s.app.key(57, None, false);
    assert!(!s.app.paused);
    s.drag(Scroll, 294, 555);
    assert_eq!(s.app.scroll[0], s.app.max_scroll());
    s.click(Device(8));
    assert_eq!(s.app.active, 8);
    s.click(Edit);
    let (x, y) = s.target(Grip(2)).mid();
    s.drag(Grip(0), x, y);
    assert_eq!(s.app.order[2], 0);
    s.click(Show(1));
    assert!(s.app.hidden.contains(&1));
    s.click(Device(1));
    assert!(s.app.hidden.is_empty());
    s.click(Color(0));
    let orig = s.app.dev[0].color;
    let r = s.target(Square);
    s.drag(Square, r.0 + r.2, r.1);
    let r = s.target(Hue);
    s.drag(Hue, r.0, r.1);
    assert_eq!(s.app.inks[0], 0xff0000);
    for ch in "abcdef".chars() {
        s.app.key(30, Some(ch), false)
    }
    assert_eq!(s.app.inks[0], 0xabcdef);
    s.app.key(14, None, false);
    s.app.key(30, Some('0'), false);
    assert_eq!(s.app.inks[0], 0xabcde0);
    s.click(Palette(orig));
    assert_eq!(s.app.inks[0], orig);
    s.click(Cancel);
    s.click(Edit);
    for action in [Move, Max, Min] {
        assert!(s.target(action).2 > 0)
    }
    s.click(Close);
    assert!(s.app.quit);
}

fn row(id: usize) -> Row {
    let mut row = Row {
        key: format!("pid:{id}"),
        name: format!("test-{id:02}"),
        ..Default::default()
    };
    row.nums[0] = id as f64;
    row.cols[0] = id.to_string();
    row
}
#[test]
fn apps_and_context_menu() {
    let mut s = Session::new();
    s.click(Tab(1));
    assert!(!s.app.focus);
    let child = std::process::Command::new("sleep")
        .arg("20")
        .spawn()
        .unwrap();
    let mut process = row(child.id() as usize);
    process.group = "Prueba".into();
    process.app_id = "demo".into();
    process.threads = 7;
    let mut rows = vec![process];
    rows.extend((1..25).map(row));
    s.rows(rows);
    for i in 0..8 {
        s.click(Sort(i));
        assert_eq!(s.app.models[0].order, i);
        let reverse = s.app.models[0].reverse;
        s.click(Sort(i));
        assert_ne!(s.app.models[0].reverse, reverse);
    }
    s.click(Heat);
    assert!(!s.app.models[0].heat);
    s.click(Heat);
    s.click(Expand);
    assert!(s.app.models[0].shown[1].open);
    s.click(Expand);
    s.click(Toggle(0));
    assert!(!s.app.models[0].shown[0].open);
    s.click(Toggle(0));
    s.click(Toggle(1));
    assert_eq!(s.app.models[0].shown[2].depth, 2);
    for op in [
        Op::Info,
        Op::Term,
        Op::Kill,
        Op::Stop,
        Op::Continue,
        Op::Interrupt,
        Op::Hangup,
    ] {
        s.menu(2, op)
    }
    s.click(Select(1));
    for op in [Op::Info, Op::Term, Op::Kill] {
        s.click(Do(op));
        if op == Op::Info {
            assert!(matches!(&s.app.layer,Layer::Dialog(_,b) if b.contains("Hilos   7")))
        }
        s.click(Cancel)
    }
    let mut child = child;
    child.kill().unwrap();
    child.wait().unwrap();
    s.click(Search);
    for ch in "prueba".chars() {
        s.app.key(30, Some(ch), false)
    }
    assert_eq!(s.app.models[0].shown.len(), 3);
    s.app.key(30, None, true);
    s.app.key(1, None, false);
    for key in [108, 109, 107, 103, 104, 102] {
        s.app.key(key, None, false);
        s.paint()
    }
    assert_eq!(s.app.scroll[1], 0);
    s.drag(Scroll, 944, 580);
    assert_eq!(s.app.scroll[1], s.app.max_scroll());
}
fn svc(i: usize) -> Row {
    let mut r = row(i);
    r.key = format!("true:test{i}.service");
    r.cols[0] = "Usuario".into();
    r.cols[1] = if i == 0 { "Activo" } else { "Inactivo" }.into();
    r
}
#[test]
fn services_and_stale_clicks() {
    let mut s = Session::new();
    s.click(Tab(2));
    s.rows((0..15).map(svc).collect());
    for i in 0..4 {
        s.click(Sort(i));
        s.click(Sort(i))
    }
    s.click(Sort(0));
    if s.app.models[1].reverse {
        s.click(Sort(0))
    }
    for (i, op) in [
        (0, Op::Info),
        (0, Op::Restart),
        (0, Op::Shutdown),
        (1, Op::Start),
    ] {
        s.menu(i, op);
        s.click(Select(i));
        s.click(Do(op));
        s.click(Cancel);
    }
    let (x, y) = s.target(Select(1)).mid();
    s.app.move_to(x, y);
    s.app.update(Update::Rows(2, vec![svc(1), svc(2)]));
    assert_eq!(s.app.hit().1, Select(0));
    s.app.act(s.app.hit().1, true);
    s.paint();
    assert_eq!(s.app.selected().unwrap().name, "test-01");
    s.rows(vec![svc(2)]);
    assert!(matches!(s.app.layer, Layer::None));
    s.click(Select(0));
    s.click(Select(0));
    assert!(matches!(s.app.layer, Layer::Dialog(..)));
    s.app.key(28, None, false);
    s.paint();
    s.click(Search);
    s.app.key(30, Some('ñ'), false);
    assert!(s.app.models[1].shown.is_empty());
    s.app.key(14, None, false);
    s.app.key(28, None, false);
    s.paint();
    s.click(Tab(0));
    s.app.key(33, None, true);
    assert_eq!(s.app.page, 1);
    assert!(s.app.focus);
}

fn capture(s: &Session, name: &str) {
    if std::env::var_os("ZERO_TEST_SHOTS").is_none() {
        return;
    }
    let mut img = format!("P6\n{} {}\n255\n", s.app.width, s.app.height).into_bytes();
    for pixel in &s.pixels {
        img.extend_from_slice(&pixel.to_be_bytes()[1..])
    }
    std::fs::create_dir_all("build").unwrap();
    std::fs::write(format!("build/{name}.ppm"), img).unwrap();
}

#[test]
fn popovers_isolate_background_and_match_lite() {
    let mut s = Session::new();
    s.app.height = 1032;
    let d = &mut s.app.dev[3];
    d.color = crate::data::DISK;
    d.ink = d.color;
    s.app.inks[3] = d.color;
    s.click(Edit);
    s.click(Color(3));
    assert_eq!(s.target(Square), Rect(71, 421, 288, 178));
    assert_eq!(s.target(Palette(0x16cabd)).2, 28);
    capture(&s, "picker");
    s.click(Palette(0x16cabd));
    assert_eq!(s.app.inks[3], 0x16cabd);
    s.click(Hex);
    s.app.key(1, None, false);
    s.paint();
    s.click(Edit);
    s.click(Tab(1));
    let mut r = row(std::process::id() as usize);
    r.app_id = "example-desktop".into();
    r.group = "Ejemplo".into();
    r.threads = 6;
    r.nums[1..].copy_from_slice(&[2., 128., 0., 0., 0., 16.]);
    let mut rows = vec![r];
    rows.extend((1..26).map(row));
    s.rows(rows);
    s.press(Select(1), true);
    s.paint();
    let info = s.target(Do(Op::Info));
    let before = s.pixels.clone();
    s.app.move_to(info.0 + 44, info.1 + 11);
    s.app.wheel(3);
    s.paint();
    assert_eq!(s.app.scroll[1], 0);
    for (i, (old, new)) in before.iter().zip(&s.pixels).enumerate() {
        if old != new {
            assert!(info.has((i % 960) as i32, (i / 960) as i32))
        }
    }
    capture(&s, "menu");
    s.click(Do(Op::Info));
    assert!(
        matches!(&s.app.layer,Layer::Dialog(t,b) if t=="Ejemplo · 1 proceso" && b.starts_with("example-desktop\n\nCPU") && b.contains("Memoria") && b.contains("TCP") && b.contains("Hilos   6"))
    );
    capture(&s, "details");
    s.click(Cancel);
    s.click(Tab(0));
    let d = &mut s.app.dev[0];
    d.title = "Wi-Fi".into();
    d.ink = crate::data::NET;
    d.fields = vec![("Señal", "76%".into())];
    s.paint();
    let lit = s.pixels.clone();
    s.app.dev[0].fields[0].1 = "0%".into();
    s.paint();
    assert!((932..953).any(|y| (326..347).any(|x| lit[y * 960 + x] != s.pixels[y * 960 + x])));
    s.app.dev[0].fields[0].1 = "76%".into();
    s.paint();
    capture(&s, "wifi");
}
