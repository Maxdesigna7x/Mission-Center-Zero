//! Linux window backend. The Wayland protocol is handled by the Rust client.
//! There is no GTK, compositor-specific shell API or libwayland dependency.
use crate::{
    app::{Action, App},
    data,
    paint::{Canvas, Type},
    plots::Plot,
    ui,
};
use memmap2::MmapMut;
use std::{
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsFd, AsRawFd, FromRawFd},
        unix::{fs::FileExt, net::UnixStream},
    },
    sync::mpsc,
    time::{Duration, Instant},
};
use wayland_client::{
    backend::WaylandError,
    delegate_noop,
    protocol::{
        wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat,
        wl_shm, wl_shm_pool, wl_surface,
    },
    Connection, Dispatch, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::{
    wp::cursor_shape::v1::client::{
        wp_cursor_shape_device_v1 as cursor, wp_cursor_shape_manager_v1 as manager,
    },
    xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};
type Q = QueueHandle<Window>;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Edge = xdg_toplevel::ResizeEdge;
type Shape = cursor::Shape;

struct Slot {
    pixels: MmapMut,
    pool: wl_shm_pool::WlShmPool,
    size: (i32, i32),
    handle: wl_buffer::WlBuffer,
    in_use: bool,
    generation: u64,
    plots: Vec<Plot>,
    layout_id: u64,
}
impl Slot {
    fn new(shm: &wl_shm::WlShm, q: &Q, w: i32, h: i32) -> io::Result<Self> {
        let needed = w
            .checked_mul(h)
            .and_then(|n| n.checked_mul(4))
            .filter(|n| *n > 0 && *n < 512 * 1024 * 1024)
            .ok_or_else(|| io::Error::other("Superficie demasiado grande"))?;
        // Reserve in 1 MiB steps. Only the visible part of the mapping is
        // touched. Most drag events only need a new buffer view, not a memfd.
        let bytes = (needed + 0xfffff) & !0xfffff;
        // SAFETY: memfd_create returns a new descriptor owned only by this File.
        let raw = unsafe { libc::memfd_create(c"mc-zero".as_ptr(), libc::MFD_CLOEXEC) };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let file = unsafe { File::from_raw_fd(raw) };
        file.set_len(bytes as u64)?;
        // The private file is never truncated. Compositor access is read-only and
        // no mutable slice is used between surface.commit and wl_buffer.release.
        let pixels = unsafe { MmapMut::map_mut(&file)? };
        let pool = shm.create_pool(file.as_fd(), bytes, q, ());
        let handle = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, q, ());
        Ok(Self {
            pool,
            size: (w, h),
            pixels,
            handle,
            in_use: false,
            generation: 0,
            plots: vec![],
            layout_id: 0,
        })
    }
    fn fit(&mut self, shm: &wl_shm::WlShm, q: &Q, w: i32, h: i32) -> io::Result<()> {
        debug_assert!(!self.in_use);
        if self.size == (w, h) {
            return Ok(());
        }
        let bytes = w as i64 * h as i64 * 4;
        let capacity = self.pixels.len() as i64;
        if bytes > capacity || capacity > bytes * 2 {
            *self = Self::new(shm, q, w, h)?;
        } else {
            self.handle.destroy();
            self.handle = self
                .pool
                .create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, q, ());
            self.size = (w, h);
            self.generation = 0;
            self.layout_id = 0;
            self.plots.clear();
        }
        Ok(())
    }
    fn bytes(&self) -> usize {
        self.size.0 as usize * self.size.1 as usize * 4
    }
    fn draw(&mut self, app: &mut App, font: &mut Type, k: i32, s: &wl_surface::WlSurface) -> bool {
        debug_assert!(!self.in_use);
        // mmap is page aligned and sized to a whole number of ARGB pixels.
        let len = self.bytes();
        let (head, p, tail) = unsafe { self.pixels[..len].align_to_mut::<u32>() };
        assert!(head.is_empty() && tail.is_empty());
        let mut c = Canvas {
            p,
            w: app.width,
            h: app.height,
            k,
            font,
        };
        let full = self.generation != app.generation;
        if full {
            if self.layout_id == app.layout_id && app.page == 0 {
                ui::refresh(&mut c, app);
                for plot in &mut self.plots {
                    plot.rescale(&app.dev);
                }
            } else {
                ui::layout(&mut c, app, &mut self.plots);
                self.layout_id = app.layout_id;
            }
            self.generation = app.generation;
        }
        let mut changed = full;
        for plot in &mut self.plots {
            if let Some(r) = plot.draw(&mut c, &app.dev, app.time, app.smooth) {
                if !full {
                    s.damage_buffer(r.0, r.1, r.2, r.3)
                }
                changed = true
            }
        }
        if full {
            ui::overlay(&mut c, app);
            s.damage_buffer(0, 0, c.w * k, c.h * k)
        }
        changed
    }
    fn snapshot(&self, path: &str, w: i32, h: i32) -> io::Result<()> {
        let mut f = io::BufWriter::new(File::create(path)?);
        write!(f, "P6\n{w} {h}\n255\n")?;
        for p in self.pixels[..self.bytes()].as_chunks::<4>().0 {
            f.write_all(&[p[2], p[1], p[0]])?
        }
        f.flush()
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        self.handle.destroy();
        self.pool.destroy()
    }
}

#[derive(Clone, Copy)]
struct Configure {
    width: i32,
    height: i32,
    max: bool,
    suspended: bool,
}

struct Window {
    app: App,
    font: Type,
    slots: Vec<Slot>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    surface: Option<wl_surface::WlSurface>,
    shm: Option<wl_shm::WlShm>,
    top: Option<xdg_toplevel::XdgToplevel>,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    manager: Option<manager::WpCursorShapeManagerV1>,
    shape: Option<cursor::WpCursorShapeDeviceV1>,
    serial: u32,
    last_shape: Option<Shape>,
    last_move: Option<Instant>,
    scale: i32,
    pending: Option<Configure>,
    normal_size: (i32, i32),
    max: bool,
    ready: bool,
    waiting: bool,
    suspended: bool,
    mods: u32,
    keys: Vec<[Option<char>; 2]>,
    next: Instant,
    rendered: u64,
}
impl Window {
    fn resize(&mut self, w: i32, h: i32, scale: i32) {
        if (self.app.width, self.app.height, self.scale) != (w, h, scale) {
            self.app.width = w;
            self.app.height = h;
            self.scale = scale;
            // Busy buffers stay untouched until wl_buffer.release. Multiple
            // configures in one dispatch are coalesced before the next draw.
            self.app.dirty()
        }
    }
    fn edge(&self) -> Edge {
        let (x, y) = self.app.cursor;
        if !matches!(self.app.layer, crate::app::Layer::None) || self.max || x < 0 || y < 0 {
            return Edge::None;
        }
        let (l, r, t, b) = (
            x < 5,
            x >= self.app.width - 5,
            y < 5,
            y >= self.app.height - 5,
        );
        match (l, r, t, b) {
            (true, _, true, _) => Edge::TopLeft,
            (true, _, _, true) => Edge::BottomLeft,
            (_, true, true, _) => Edge::TopRight,
            (_, true, _, true) => Edge::BottomRight,
            (true, _, _, _) => Edge::Left,
            (_, true, _, _) => Edge::Right,
            (_, _, true, _) => Edge::Top,
            (_, _, _, true) => Edge::Bottom,
            _ => Edge::None,
        }
    }
    fn update_cursor(&mut self) {
        let Some(dev) = &self.shape else { return };
        let shape = match self.edge() {
            Edge::Left | Edge::Right => Shape::EwResize,
            Edge::Top | Edge::Bottom => Shape::NsResize,
            Edge::TopLeft | Edge::BottomRight => Shape::NwseResize,
            Edge::TopRight | Edge::BottomLeft => Shape::NeswResize,
            _ => match self.app.hit().1 {
                Action::Move | Action::Ignore => Shape::Default,
                Action::Search | Action::Hex => Shape::Text,
                Action::Hue | Action::Square => Shape::Crosshair,
                Action::Grip(_) => Shape::Grab,
                _ => Shape::Pointer,
            },
        };
        if self.serial != 0 && self.last_shape != Some(shape) {
            dev.set_shape(self.serial, shape);
            self.last_shape = Some(shape)
        }
    }
    fn click(&mut self, button: u32, serial: u32) {
        let (Some(seat), Some(top)) = (&self.seat, &self.top) else {
            return;
        };
        let mut act = self.app.hit().1;
        if let (273, Action::Toggle(i)) = (button, act) {
            act = Action::Select(i)
        }
        if button == 273 {
            if act == Action::Move {
                top.show_window_menu(seat, serial, self.app.cursor.0, self.app.cursor.1)
            } else {
                self.app.act(act, true)
            }
            return;
        }
        if button != 272 {
            return;
        }
        let edge = self.edge();
        if edge != Edge::None {
            top.resize(seat, serial, edge);
            return;
        }
        match act {
            Action::Min => top.set_minimized(),
            Action::Max | Action::Move => {
                if act == Action::Max
                    || self
                        .last_move
                        .take()
                        .is_some_and(|at| at.elapsed().as_millis() < 360)
                {
                    if self.max {
                        top.unset_maximized()
                    } else {
                        top.set_maximized()
                    }
                } else {
                    self.last_move = Some(Instant::now());
                    top._move(seat, serial)
                }
            }
            _ => self.app.act(act, false),
        }
    }
    fn can_draw(&self) -> bool {
        self.ready
            && !self.waiting
            && !self.suspended
            && (self.slots.len() < 2 || self.slots.iter().any(|s| !s.in_use))
    }
    fn render(&mut self, q: &Q, preview: Option<&str>) -> Result<bool> {
        if !self.can_draw() {
            return Ok(false);
        }
        let full = self.rendered != self.app.generation;
        if !full && (!self.app.animating() || Instant::now() < self.next) {
            return Ok(false);
        }
        self.app.advance();
        self.next = Instant::now() + Duration::from_millis(60);
        let s = self.surface.as_ref().unwrap();
        let (w, h) = (self.app.width * self.scale, self.app.height * self.scale);
        let idx = if let Some(i) = self.slots.iter().position(|b| !b.in_use) {
            i
        } else {
            self.slots
                .push(Slot::new(self.shm.as_ref().unwrap(), q, w, h)?);
            self.slots.len() - 1
        };
        let slot = &mut self.slots[idx];
        slot.fit(self.shm.as_ref().unwrap(), q, w, h)?;
        if !slot.draw(&mut self.app, &mut self.font, self.scale, s) {
            return Ok(false);
        }
        if let Some(path) = preview {
            slot.snapshot(path, w, h)?
        }
        // A changed slot can have a different damage history from the last commit.
        if self.slots.len() > 1 {
            s.damage_buffer(0, 0, w, h)
        }
        s.set_buffer_scale(self.scale);
        s.attach(Some(&self.slots[idx].handle), 0, 0);
        s.frame(q, ());
        s.commit();
        self.waiting = true;
        self.slots[idx].in_use = true;
        self.rendered = self.app.generation;
        self.update_cursor();
        Ok(true)
    }
}

delegate_noop!(Window:ignore wl_compositor::WlCompositor);
delegate_noop!(Window:ignore wl_shm::WlShm);
delegate_noop!(Window:ignore wl_shm_pool::WlShmPool);
delegate_noop!(Window:ignore manager::WpCursorShapeManagerV1);
delegate_noop!(Window:ignore cursor::WpCursorShapeDeviceV1);

impl Dispatch<wl_registry::WlRegistry, ()> for Window {
    fn event(
        w: &mut Self,
        r: &wl_registry::WlRegistry,
        e: wl_registry::Event,
        _: &(),
        _: &Connection,
        q: &Q,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version: v,
        } = e
        {
            match interface.as_str() {
                "wl_compositor" if v >= 4 => {
                    let comp = r.bind::<wl_compositor::WlCompositor, _, _>(name, v.min(6), q, ());
                    w.surface = Some(comp.create_surface(q, ()))
                }
                "wl_shm" => w.shm = Some(r.bind(name, 1, q, ())),
                "xdg_wm_base" => w.wm = Some(r.bind(name, v.min(6), q, ())),
                "wl_seat" if w.seat.is_none() => w.seat = Some(r.bind(name, v.min(7), q, ())),
                "wp_cursor_shape_manager_v1" => w.manager = Some(r.bind(name, 1, q, ())),
                _ => (),
            }
        }
    }
}
impl Dispatch<wl_surface::WlSurface, ()> for Window {
    fn event(
        w: &mut Self,
        _: &wl_surface::WlSurface,
        e: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &Q,
    ) {
        if let wl_surface::Event::PreferredBufferScale { factor } = e {
            w.resize(w.app.width, w.app.height, factor.clamp(1, 4))
        }
    }
}
impl Dispatch<wl_buffer::WlBuffer, ()> for Window {
    fn event(
        w: &mut Self,
        b: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &Q,
    ) {
        if let Some(s) = w.slots.iter_mut().find(|s| s.handle == *b) {
            s.in_use = false
        }
    }
}
impl Dispatch<wl_callback::WlCallback, ()> for Window {
    fn event(
        w: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &Q,
    ) {
        w.waiting = false
    }
}
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Window {
    fn event(
        _: &mut Self,
        b: &xdg_wm_base::XdgWmBase,
        e: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &Q,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            b.pong(serial)
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for Window {
    fn event(
        w: &mut Self,
        x: &xdg_surface::XdgSurface,
        e: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &Q,
    ) {
        if let xdg_surface::Event::Configure { serial } = e {
            // xdg_toplevel state belongs to this serial, not to the frame
            // that may still be rendered between the two configure events.
            if let Some(next) = w.pending.take() {
                if !w.max {
                    w.normal_size = (w.app.width, w.app.height);
                }
                let (rw, rh) = w.normal_size;
                let width = if next.width > 0 { next.width } else { rw };
                let height = if next.height > 0 { next.height } else { rh };
                w.max = next.max;
                w.suspended = next.suspended;
                w.resize(width.clamp(835, 8192), height.clamp(602, 8192), w.scale);
            }
            x.ack_configure(serial);
            w.ready = true;
            w.app.dirty()
        }
    }
}
impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Window {
    fn event(
        w: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        e: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &Q,
    ) {
        match e {
            xdg_toplevel::Event::Close => w.app.quit = true,
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                let has = |s: xdg_toplevel::State| {
                    states
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .copied()
                        .any(|b| b == (s as u32).to_ne_bytes())
                };
                w.pending = Some(Configure {
                    width,
                    height,
                    max: has(xdg_toplevel::State::Maximized),
                    suspended: has(xdg_toplevel::State::Suspended),
                });
            }
            xdg_toplevel::Event::ConfigureBounds { width, height }
                if !w.ready && width > 0 && height > 0 =>
            {
                w.resize(
                    width.clamp(835, w.app.width),
                    height.clamp(602, w.app.height),
                    w.scale,
                )
            }
            _ => (),
        }
    }
}
impl Dispatch<wl_seat::WlSeat, ()> for Window {
    fn event(w: &mut Self, s: &wl_seat::WlSeat, e: wl_seat::Event, _: &(), _: &Connection, q: &Q) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = e
        {
            if caps.contains(wl_seat::Capability::Pointer) {
                if w.pointer.is_none() {
                    let p = s.get_pointer(q, ());
                    w.shape = w.manager.as_ref().map(|m| m.get_pointer(&p, q, ()));
                    w.pointer = Some(p)
                }
            } else if let Some(p) = w.pointer.take() {
                if let Some(d) = w.shape.take() {
                    d.destroy()
                }
                if p.version() >= 3 {
                    p.release()
                }
            }
            if caps.contains(wl_seat::Capability::Keyboard) {
                if w.keyboard.is_none() {
                    w.keyboard = Some(s.get_keyboard(q, ()))
                }
            } else if let Some(k) = w.keyboard.take() {
                if k.version() >= 3 {
                    k.release()
                }
            }
        }
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for Window {
    fn event(
        w: &mut Self,
        _: &wl_pointer::WlPointer,
        e: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &Q,
    ) {
        use wl_pointer::Event::*;
        match e {
            Enter {
                serial,
                surface_x,
                surface_y,
                ..
            } => {
                w.serial = serial;
                w.last_shape = None;
                w.app.move_to(surface_x as i32, surface_y as i32)
            }
            Motion {
                surface_x,
                surface_y,
                ..
            } => w.app.move_to(surface_x as i32, surface_y as i32),
            Leave { .. } => {
                w.serial = 0;
                w.app.move_to(-1, -1)
            }
            Button {
                serial,
                button,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } => w.click(button, serial),
            Button { .. } => w.app.release(),
            Axis {
                axis: WEnum::Value(wl_pointer::Axis::VerticalScroll),
                value,
                ..
            } if value != 0. => w
                .app
                .wheel(value.signum() as i32 * if w.app.page == 0 { 1 } else { 3 }),
            _ => (),
        }
        w.update_cursor();
    }
}
fn symbol(s: &str) -> Option<char> {
    let s = s.trim();
    // Recent Mutter/XKB keymaps serialize printable keysyms numerically.
    if let Some(hex) = s.strip_prefix("0x") {
        let v = u32::from_str_radix(hex, 16).ok()?;
        return match v {
            0x20..=0x7e | 0xa0..=0xff => char::from_u32(v),
            0x01000100..=0x0110ffff => char::from_u32(v - 0x01000000),
            _ => None,
        };
    }
    if let Some(hex) = s.strip_prefix('U').filter(|s| s.len() >= 4) {
        return char::from_u32(u32::from_str_radix(hex, 16).ok()?);
    }
    if s.len() == 1 {
        return s.chars().next();
    }
    Some(match s {
        "space" => ' ',
        "minus" => '-',
        "underscore" => '_',
        "period" => '.',
        "comma" => ',',
        "slash" => '/',
        "colon" => ':',
        "semicolon" => ';',
        "ntilde" => 'ñ',
        "Ntilde" => 'Ñ',
        "plus" => '+',
        "equal" => '=',
        "at" => '@',
        "numbersign" => '#',
        "asterisk" => '*',
        _ => return None,
    })
}
// Common level 1/2 symbols from the compositor's XKB text keymap.
// Search only needs plain text, without linking xkbcommon.
fn keymap(s: &str) -> Vec<[Option<char>; 2]> {
    let mut keys = vec![[None; 2]; 256];
    let mut codes = std::collections::HashMap::new();
    for line in s.lines().map(str::trim) {
        if line.starts_with('<') {
            if let Some((name, code)) = line.split_once('=') {
                if let Ok(v) = code.trim().trim_end_matches(';').parse::<usize>() {
                    if (8..264).contains(&v) {
                        codes.insert(name.trim(), v - 8);
                    }
                }
            }
        }
    }
    for entry in s.split("key ").skip(1) {
        let Some((name, rest)) = entry.split_once('{') else {
            continue;
        };
        let Some(&code) = codes.get(name.trim()) else {
            continue;
        };
        let definition = rest.split('}').next().unwrap_or("");
        let group = definition
            .split_once("symbols[Group1]")
            .map_or(definition, |(_, s)| s);
        let Some((_, syms)) = group.split_once('[') else {
            continue;
        };
        let mut names = syms.split(']').next().unwrap_or("").split(',');
        let first = names.next().and_then(symbol);
        let second = names.next().and_then(symbol);
        keys[code] = [first, second.or(first)]
    }
    keys
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for Window {
    fn event(
        w: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        e: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &Q,
    ) {
        use wl_keyboard::Event::*;
        match e {
            Keymap { fd, size, .. } if size < 4_194_304 => {
                let mut data = vec![0; size as usize];
                if File::from(fd).read_exact_at(&mut data, 0).is_ok() {
                    if let Ok(text) = std::str::from_utf8(&data) {
                        w.keys = keymap(text)
                    }
                }
            }
            Modifiers {
                mods_depressed,
                mods_latched,
                ..
            } => w.mods = mods_depressed | mods_latched,
            Key {
                key,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => {
                let c = w
                    .keys
                    .get(key as usize)
                    .and_then(|s| s[(w.mods & 1) as usize]);
                w.app.key(key, c, w.mods & 4 != 0)
            }
            _ => (),
        }
    }
}

fn nonblocking<T>(
    result: std::result::Result<T, WaylandError>,
) -> std::result::Result<Option<T>, WaylandError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn run() -> Result<()> {
    let start = Instant::now();
    let args: Vec<_> = std::env::args().collect();
    let flag = |s: &str| args.iter().any(|v| v == s);
    let opt = |s: &str| {
        args.iter()
            .position(|v| v == s)
            .and_then(|i| args.get(i + 1))
    };
    let bench = flag("--bench");
    let check = flag("--check");
    let preview = opt("--preview");
    let tab = opt("--tab")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0usize)
        .min(2);
    let loader = std::thread::spawn(data::Monitor::new);
    let conn = Connection::connect_to_env()?;
    let mut queue = conn.new_event_queue::<Window>();
    let q = queue.handle();
    conn.display().get_registry(&q, ());
    let font = Type::new();
    let (mut reader, writer) = UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    writer.set_nonblocking(true)?;
    let (tx, rx) = mpsc::channel();
    let m = loader.join().map_err(|_| "Falló el muestreo inicial")?;
    let mut app = App::new(
        m.devices.clone(),
        check || bench || preview.is_some(),
        writer,
        tx,
    );
    if let Some(i) = opt("--device")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|i| *i < app.dev.len())
    {
        app.active = i
    }
    if preview.is_some() {
        if let Some((width, height)) = opt("--size").and_then(|s| s.split_once('x')) {
            app.width = width.parse::<i32>()?.clamp(835, 3840);
            app.height = height.parse::<i32>()?.clamp(602, 2160);
        }
    }
    app.eco = !flag("--full");
    app.page = tab;
    app.edit = flag("--edit");
    let mut monitor = Some(m);
    let mut w = Window {
        app,
        font,
        slots: vec![],
        wm: None,
        surface: None,
        shm: None,
        top: None,
        seat: None,
        pointer: None,
        keyboard: None,
        manager: None,
        shape: None,
        serial: 0,
        last_shape: None,
        last_move: None,
        scale: 1,
        pending: None,
        normal_size: (1200, 900),
        max: false,
        ready: false,
        waiting: false,
        suspended: false,
        mods: 0,
        keys: vec![],
        next: start,
        rendered: 0,
    };
    queue.roundtrip(&mut w)?;
    let surface = w.surface.as_ref().ok_or("Se requiere wl_compositor v4")?;
    if w.shm.is_none() {
        return Err("Falta wl_shm".into());
    }
    let xdg =
        w.wm.as_ref()
            .ok_or("Falta xdg-shell")?
            .get_xdg_surface(surface, &q, ());
    let top = xdg.get_toplevel(&q, ());
    top.set_title("Mission Center Zero".into());
    top.set_app_id("mission-center-zero".into());
    top.set_min_size(835, 602);
    w.top = Some(top);
    surface.commit();
    let mut step = 0;
    let mut deadline = start + Duration::from_millis(if check { 750 } else { 2200 });
    let mut frames = 0;
    let mut finishing = false;
    while !w.app.quit {
        queue.dispatch_pending(&mut w)?;
        if w.app.quit {
            break;
        }
        let mut buf = [0u8; 64];
        while let Ok(n) = reader.read(&mut buf) {
            if n < 64 {
                break;
            }
        }
        while let Ok(msg) = rx.try_recv() {
            w.app.update(msg)
        }
        if (check || preview.is_some()) && start.elapsed() > Duration::from_secs(15) {
            return Err("Tiempo agotado al validar la ventana".into());
        }
        let mut snap = None;
        if Instant::now() >= deadline {
            if check {
                match step {
                    0 => {
                        w.app.act(Action::Pause, false);
                        assert!(w.app.paused);
                        for i in 0..w.app.dev.len() {
                            w.app.act(Action::Device(i), false)
                        }
                        w.app.act(Action::Tab(1), false);
                        assert!(!w.app.paused);
                    }
                    1 | 2 => {
                        if w.app.models[step - 1].raw.is_empty() {
                            deadline = Instant::now() + Duration::from_millis(150);
                            continue;
                        }
                        println!(
                            "Pestaña {step} · {} filas",
                            w.app.models[step - 1].raw.len()
                        );
                        if step == 1 {
                            let icons: std::collections::HashSet<_> = w.app.models[0]
                                .raw
                                .iter()
                                .filter(|r| !r.icon.is_empty() && r.icon != "mission-center-zero")
                                .map(|r| (&r.icon, r.bitmap.is_some()))
                                .collect();
                            println!(
                                "Iconos externos · {} de {}",
                                icons.iter().filter(|(_, ok)| *ok).count(),
                                icons.len()
                            );
                        }
                        w.app.key(33, None, true);
                        for ch in "system".chars() {
                            w.app.key(31, Some(ch), false)
                        }
                        assert_eq!(w.app.models[step - 1].query, "system");
                        w.app.key(1, None, false);
                        w.app.act(Action::Tab((step + 1) % 3), false)
                    }
                    _ => {
                        assert!(frames >= 4);
                        println!("OK · {} dispositivos · {} cuadros", w.app.dev.len(), frames);
                        break;
                    }
                }
                step += 1;
                deadline = Instant::now() + Duration::from_millis(800)
            } else if let Some(p) = preview {
                w.app.dirty();
                snap = Some(p.as_str())
            }
        }
        let rendered = !finishing && w.render(&q, snap)?;
        // Even without a frame, configure acknowledgements and pongs need flushing.
        let blocked = nonblocking(conn.flush())?.is_none();
        if rendered {
            frames += 1;
            if let Some(m) = monitor.take() {
                if bench || check {
                    println!(
                        "Primer cuadro {:.2} ms · {} muestras CPU",
                        start.elapsed().as_secs_f64() * 1000.,
                        w.app.dev[0].lines[0].len()
                    )
                }
                if !bench {
                    w.app.start(m);
                }
            }
            finishing = bench || snap.is_some();
        }
        if finishing && !blocked {
            break;
        }
        let Some(guard) = conn.prepare_read() else {
            continue;
        };
        let mut until = None;
        if !finishing && w.can_draw() && w.app.animating() {
            until = Some(w.next)
        }
        if !finishing && (check || preview.is_some()) {
            until = Some(until.map_or(deadline, |v| v.min(deadline)))
        }
        let ms = until
            .map(|t| t.saturating_duration_since(Instant::now()).as_secs_f64() * 1000.)
            .map(|v| v.ceil() as i32)
            .unwrap_or(-1);
        let mut fds =
            [guard.connection_fd().as_raw_fd(), reader.as_raw_fd()].map(|fd| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
        // Request writability only when the outgoing queue actually stalled.
        // Otherwise poll would wake immediately even on a paused window.
        if blocked {
            fds[0].events |= libc::POLLOUT;
        }
        // SAFETY: both descriptors stay live for the entire poll.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, ms) };
        if n < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e.into());
        }
        let events = fds[0].revents;
        if events & libc::POLLNVAL != 0 {
            return Err(io::Error::from_raw_os_error(libc::EBADF).into());
        }
        let closed = events & (libc::POLLHUP | libc::POLLERR) != 0;
        if events & libc::POLLIN != 0 || closed {
            // A partial message or an isolated wl_display.delete_id can wake
            // poll without leaving a dispatchable event. Wait again in that case.
            if nonblocking(guard.read())?.is_none() && closed {
                return Err(io::Error::from(io::ErrorKind::BrokenPipe).into());
            }
        }
    }
    Ok(())
}

#[test]
fn keys_from_compositor() {
    let keys = keymap(
        "<AC10> = 47;\n<AD01> = 24;\nkey <AC10> { [ ntilde, Ntilde ] };\nkey <AD01> { [ q, Q ] };",
    );
    assert_eq!(keys[39], [Some('ñ'), Some('Ñ')]);
    assert_eq!(keys[16], [Some('q'), Some('Q')]);
}

#[test]
fn numeric_keysyms() {
    let keys=keymap("<AE01> = 10;\n<AC01> = 38;\nkey <AE01> { [ 0x31, 0x21 ] };\nkey <AC01> { symbols[Group1] = [ 0x61, 0x41 ] };");
    assert_eq!(keys[2], [Some('1'), Some('!')]);
    assert_eq!(keys[30], [Some('a'), Some('A')]);
    assert_eq!(symbol("0xf1"), Some('ñ'));
    assert_eq!(symbol("0x10020ac"), Some('€'));
    assert_eq!(symbol("0xff0d"), None);
}
