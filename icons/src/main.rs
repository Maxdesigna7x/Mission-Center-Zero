//! One-shot, offline decoder. Keeps the PNG and SVG parsers out of the monitor.
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};
fn svg(bytes: &[u8], side: u32) -> Option<Pixmap> {
    let mut opt = usvg::Options::default();
    opt.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let tree = usvg::Tree::from_data(bytes, &opt).ok()?;
    let size = tree.size();
    let scale = side as f32 / size.width().max(size.height());
    let tr = Transform::from_row(
        scale,
        0.,
        0.,
        scale,
        (side as f32 - size.width() * scale) * 0.5,
        (side as f32 - size.height() * scale) * 0.5,
    );
    let mut output = Pixmap::new(side, side)?;
    resvg::render(&tree, tr, &mut output.as_mut());
    Some(output)
}
fn png(bytes: &[u8], side: u32) -> Option<Pixmap> {
    let dimension = |i| u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap());
    if bytes.len() < 24 || dimension(16) > 4096 || dimension(20) > 4096 {
        return None;
    }
    let src = Pixmap::decode_png(bytes).ok()?;
    let mut dst = Pixmap::new(side, side)?;
    let (w, h) = (src.width(), src.height());
    let size = w.max(h);
    // Area average premultiplied pixels so tiny details and transparent edges survive.
    let (tw, th) = ((w * side / size).max(1), (h * side / size).max(1));
    for y in 0..th {
        for x in 0..tw {
            let mut sum = [0u32; 4];
            let x0 = x * w / tw;
            let x1 = ((x + 1) * w / tw).max(x0 + 1);
            let y0 = y * h / th;
            let y1 = ((y + 1) * h / th).max(y0 + 1);
            let n = (y1 - y0) * (x1 - x0);
            for j in y0..y1 {
                for pixel in src.data()[((j * w + x0) * 4) as usize..((j * w + x1) * 4) as usize]
                    .as_chunks::<4>()
                    .0
                {
                    for (s, v) in sum.iter_mut().zip(pixel) {
                        *s += u32::from(*v)
                    }
                }
            }
            let i = (((y + (side - th) / 2) * side + x + (side - tw) / 2) * 4) as usize;
            dst.data_mut()[i..i + 4].copy_from_slice(&sum.map(|v| ((v + n / 2) / n) as u8));
        }
    }
    Some(dst)
}
fn read(path: &Path, side: u32) -> Option<Pixmap> {
    let m = path.metadata().ok()?;
    if !m.is_file() || m.len() > 8 * 1024 * 1024 {
        return None;
    }
    let data = fs::read(path).ok()?;
    if data.starts_with(b"\x89PNG") {
        png(&data, side)
    } else {
        svg(&data, side)
    }
}
fn safe(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains('/') && name.len() < 256
}
struct Theme {
    dirs: Vec<PathBuf>,
}
impl Theme {
    fn new() -> Self {
        let home = PathBuf::from(env::var_os("HOME").unwrap_or_default());
        let mut data = vec![env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"))];
        data.extend(env::split_paths(
            &env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into()),
        ));
        let mut roots = vec![home.join(".icons")];
        roots.extend(data.iter().map(|p| p.join("icons")));
        let theme = env::var("ZERO_ICON_THEME")
            .ok()
            .or_else(|| {
                let cmd = Command::new("/usr/bin/gsettings")
                    .args(["get", "org.gnome.desktop.interface", "icon-theme"])
                    .output()
                    .ok()?;
                Some(
                    String::from_utf8(cmd.stdout)
                        .ok()?
                        .trim()
                        .trim_matches('\'')
                        .into(),
                )
            })
            .filter(|t| safe(t))
            .unwrap_or("Adwaita".into());
        let mut themes = vec![theme];
        let mut dirs = Vec::new();
        let mut i = 0;
        while i < themes.len() && i < 16 {
            let name = themes[i].clone();
            i += 1;
            for root in &roots {
                if let Ok(s) = fs::read_to_string(root.join(&name).join("index.theme")) {
                    if let Some(list) = s.lines().find_map(|l| l.strip_prefix("Inherits=")) {
                        for parent in list.split(',').map(str::trim).filter(|n| safe(n)) {
                            if !themes.iter().any(|s| s == parent) && themes.len() < 16 {
                                themes.push(parent.into())
                            }
                        }
                    }
                    break;
                }
            }
        }
        if !themes.iter().any(|s| s == "hicolor") {
            themes.push("hicolor".into())
        }
        for name in themes {
            for size in [
                "20x20",
                "scalable",
                "22x22",
                "24x24",
                "32x32",
                "16x16",
                "48x48",
                "64x64",
                "96x96",
                "128x128",
                "256x256",
                "512x512",
                "1024x1024",
            ] {
                for root in &roots {
                    let dir = root.join(&name).join(size).join("apps");
                    if dir.is_dir() {
                        dirs.push(dir)
                    }
                }
            }
        }
        dirs.extend(roots);
        dirs.extend(data.iter().map(|p| p.join("pixmaps")));
        Self { dirs }
    }
    fn get(&self, name: &str, side: u32) -> Option<Pixmap> {
        if Path::new(name).is_absolute() {
            return read(Path::new(name), side);
        }
        if !safe(name) {
            return None;
        }
        let name = name
            .strip_suffix(".svg")
            .or_else(|| name.strip_suffix(".png"))
            .unwrap_or(name);
        for dir in &self.dirs {
            for ext in ["svg", "png"] {
                if let Some(icon) = read(&dir.join(format!("{name}.{ext}")), side) {
                    return Some(icon);
                }
            }
        }
        None
    }
}
fn main() -> io::Result<()> {
    let mut args = env::args().skip(1);
    let mut out = io::stdout().lock();
    let side = args
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|s| (16..=104).contains(s))
        .unwrap_or(20);
    let theme = Theme::new();
    let empty = vec![0; (4 * side * side) as usize];
    for name in args.take(256) {
        let pix = if name == "mission-center-zero" {
            svg(include_bytes!("../../mission-center-zero.svg"), side)
        } else {
            theme.get(&name, side)
        };
        out.write_all(pix.as_ref().map_or(&empty[..], |p| p.data()))?;
    }
    Ok(())
}

#[test]
fn embedded_logo_matches_the_original_svg() {
    for (size, reference) in [
        (40, &include_bytes!("../../assets/logo40.rgba")[..]),
        (52, &include_bytes!("../../assets/logo52.rgba")[..]),
    ] {
        let pix = svg(include_bytes!("../../mission-center-zero.svg"), size).unwrap();
        assert!(pix.data() == reference);
        assert!(pix.data().iter().any(|p| *p != 0));
    }
}
#[test]
fn png_reduces_transparent_edges_without_dark_halos() {
    let mut pix = Pixmap::new(4, 4).unwrap();
    pix.data_mut()[..4].copy_from_slice(&[255, 0, 0, 255]);
    let small = png(&pix.encode_png().unwrap(), 2).unwrap();
    assert_eq!(&small.data()[..4], &[64, 0, 0, 64]);
    assert!(png(&[0; 8], 2).is_none());
}
