type CgroupCache = std::collections::HashMap<(u32, u64), Option<(String, u32, bool)>>;
use std::collections::HashSet;
use std::{collections::HashMap, time::Instant};
#[derive(Clone, Default)]
pub struct Row {
    pub name: String,
    pub cols: [String; 7],
    pub nums: [f64; 7],
    pub group: String,
    pub app_id: String,
    pub icon: String,
    pub bitmap: Option<crate::icons::Image>,
    pub key: String,
    pub start: u64,
    pub depth: usize,
    pub header: bool,
    pub open: bool,
    pub threads: u64,
}
#[derive(Default)]
// Cache keyed by PID and start time to survive PID reuse.
pub struct Tracker {
    old: HashMap<(u32, u64), (u64, Option<u64>)>,
    icons: crate::icons::Cache,
    apps: HashMap<String, Option<(String, String)>>,
    at: Option<Instant>,
    tcp: crate::tcp::Tcp,
    pss: HashMap<(u32, u64), (f64, u64)>,
    cgroups: CgroupCache,
    cycle: u32,
}
// Keep RSS from the last rollup so small changes accumulate. Shared pages
// can change PSS even at constant RSS, so also refresh every 64 cycles.
fn reusable_pss(cached: Option<(f64, u64)>, rss: u64, pid: u32, cycle: u32) -> Option<(f64, u64)> {
    cached.filter(|&(_, old)| {
        rss != 0
            && old != 0
            && pid % 64 != cycle % 64
            && (pid % 8 != cycle % 8 || rss.abs_diff(old) < 64)
    })
}

#[test]
fn pss_accumulates_and_expires() {
    let first = Some((1.0, 256));
    let next = reusable_pss(first, 296, 1, 9);
    assert_eq!(next, first);
    assert_eq!(reusable_pss(next, 330, 1, 17), None);
    assert_eq!(reusable_pss(first, 256, 1, 65), None);
    assert_eq!(reusable_pss(first, 0, 1, 2), None);
    assert_eq!(reusable_pss(Some((0., 0)), 10, 1, 2), None);
}

fn sys_constants() -> (f64, f64, f64) {
    static CONSTS: std::sync::OnceLock<(f64, f64, f64)> = std::sync::OnceLock::new();
    *CONSTS.get_or_init(|| {
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64;
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as f64;
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1) as f64;
        (hz, page, cores)
    })
}
fn read_into(p: impl AsRef<std::path::Path>, buf: &mut String) -> bool {
    use std::io::Read;
    buf.clear();
    std::fs::File::open(p)
        .and_then(|mut f| f.read_to_string(buf))
        .is_ok()
}
fn parse(s: &str) -> Option<(String, u64, u64, u64, u64)> {
    let (name, rest) = s.rsplit_once(") ")?;
    let name = name.split_once('(')?.1;
    let parts: Vec<_> = rest.split_whitespace().collect();
    let v = |i: usize| parts.get(i)?.parse::<u64>().ok();
    Some((name.into(), v(11)? + v(12)?, v(19)?, v(21)?, v(17)?))
}
impl Tracker {
    pub fn processes(&mut self, gpu: Option<&crate::gpu::Nvidia>) -> Vec<Row> {
        // The longest selectable interval is five seconds. Allow scheduling
        // jitter without losing all CPU, disk and TCP deltas on each sample.
        if self
            .at
            .is_some_and(|t| t.elapsed().as_millis() > u128::from(crate::app::SPEEDS[4]) * 2)
        {
            self.old.clear();
            self.tcp = Default::default();
            self.pss.clear();
            self.cgroups.clear();
        }
        let vram = gpu.map(|g| g.processes()).unwrap_or_default();
        let mut scopes = HashMap::new();
        let mut launchers = HashMap::new();
        let now = Instant::now();
        let dt = self
            .at
            .map(|t| now.duration_since(t).as_secs_f64())
            .unwrap_or(1.);
        let net = self.tcp.sample(dt);
        let load = gpu.and_then(|g| g.load_by_pid(dt));
        let mut pss = HashMap::with_capacity(self.pss.len());
        let mut cgroups = HashMap::with_capacity(self.cgroups.len());
        self.cycle = self.cycle.wrapping_add(1);
        let (hz, page, cores) = sys_constants();
        let mut new = HashMap::with_capacity(self.old.len());
        let mut rows = Vec::with_capacity(self.old.len().max(128));
        let mut buf = String::with_capacity(1024);
        for f in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Ok(pid) = f.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            let path = f.path();
            if !read_into(path.join("stat"), &mut buf) {
                continue;
            }
            let Some((name, t, start, rss, threads)) = parse(&buf) else {
                continue;
            };
            let cpu = self
                .old
                .get(&(pid, start))
                .map(|last| 100. * t.saturating_sub(last.0) as f64 / (dt.max(0.01) * hz * cores));
            let cached = self.pss.get(&(pid, start)).copied().filter(|_| dt < 3.);
            let sample = if let Some(pair) = reusable_pss(cached, rss, pid, self.cycle) {
                pair
            } else if rss == 0 {
                (0., 0)
            } else {
                let fallback = rss as f64 * page / 1048576.;
                let value = if read_into(path.join("smaps_rollup"), &mut buf) {
                    buf.lines()
                        .find_map(|l| {
                            l.strip_prefix("Pss:")?
                                .split_whitespace()
                                .next()?
                                .parse::<f64>()
                                .ok()
                        })
                        .map(|kb| kb / 1024.)
                        .unwrap_or(fallback)
                } else {
                    fallback
                };
                (value, rss)
            };
            let mem = sample.0;
            pss.insert((pid, start), sample);
            let io = read_into(path.join("io"), &mut buf).then(|| {
                buf.lines()
                    .filter_map(|s| {
                        s.strip_prefix("read_bytes: ")
                            .or_else(|| s.strip_prefix("write_bytes: "))?
                            .parse::<u64>()
                            .ok()
                    })
                    .sum::<u64>()
            });
            let disk = io.and_then(|n| {
                Some(n.saturating_sub(self.old.get(&(pid, start))?.1?) as f64 / dt.max(0.01))
            });
            new.insert((pid, start), (t, io));
            let cg_scope = if let Some(cached_cg) = self
                .cgroups
                .remove(&(pid, start))
                .filter(|_| pid % 32 != self.cycle % 32)
            {
                cached_cg
            } else if read_into(path.join("cgroup"), &mut buf) {
                scope(&buf)
            } else {
                None
            };
            if let Some((ref id, leader, gnome)) = cg_scope {
                // The entire browser may share the scope of its first web app.
                if id == "com.google.Chrome"
                    || (gnome
                        && !launchers
                            .get(&leader)
                            .is_some_and(|v: &String| v == "com.google.Chrome"))
                    || !launchers.contains_key(&leader)
                {
                    launchers.insert(leader, id.clone());
                }
                scopes.insert(pid, leader);
            }
            cgroups.insert((pid, start), cg_scope);
            let mut row = Row {
                name,
                key: format!("pid:{pid}:{start}"),
                start,
                threads,
                nums: [
                    pid as f64,
                    cpu.unwrap_or(-1.),
                    mem,
                    disk.unwrap_or(-1.),
                    net.as_ref()
                        .map(|x| x.get(&pid).copied().unwrap_or(0.))
                        .unwrap_or(-1.),
                    load.as_ref()
                        .and_then(|x| {
                            x.get(&pid)
                                .copied()
                                .or_else(|| vram.contains_key(&pid).then_some(0.))
                        })
                        .unwrap_or(-1.),
                    vram.get(&pid).map(|x| *x as f64 / 1048576.).unwrap_or(-1.),
                ],
                ..Default::default()
            };
            row.format();
            rows.push(row)
        }
        for r in &mut rows {
            if r.nums[0] as u32 == std::process::id() {
                r.app_id = "mission-center-zero".into();
                r.group = "Mission Center Zero".into();
                r.icon = r.app_id.clone();
                continue;
            }
            let Some(leader) = scopes.get(&(r.nums[0] as u32)) else {
                continue;
            };
            let Some(id) = launchers.get(leader) else {
                continue;
            };
            let info = self.apps.entry(id.clone()).or_insert_with(|| desktop(id));
            if let Some((name, icon)) = info {
                r.app_id = id.clone();
                r.group = name.clone();
                r.icon = icon.clone();
            }
        }
        let mut seen = HashSet::new();
        for (&leader, id) in &launchers {
            if id != "com.google.Chrome" && !id.starts_with("chrome-") {
                continue;
            }
            for (id, name, icon) in crate::web_apps::active(leader) {
                if !seen.insert(id.clone()) {
                    continue;
                }
                let mut row = Row {
                    name: name.clone(),
                    group: name,
                    key: format!("web:{id}"),
                    app_id: id,
                    icon,
                    nums: [-1.; 7],
                    ..Default::default()
                };
                row.format();
                row.cols[0] = "Web".into();
                rows.push(row)
            }
        }
        self.icons.assign(&mut rows);
        self.pss = pss;
        self.cgroups = cgroups;
        self.at = Some(now);
        self.old = new;
        rows
    }
}
pub fn services() -> Vec<Row> {
    let mut rows = vec![];
    for user in [false, true] {
        let mut cmd = std::process::Command::new("/usr/bin/timeout");
        cmd.args(["-k", "1", "3", "/usr/bin/systemctl"]);
        if user {
            cmd.arg("--user");
        }
        let Ok(out) = cmd
            .args([
                "list-units",
                "--type=service",
                "--all",
                "--plain",
                "--no-pager",
                "--no-legend",
                "--full",
            ])
            .env("LC_ALL", "C")
            .output()
        else {
            continue;
        };
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let fields: Vec<_> = line.split_whitespace().collect();
            if fields.len() < 4 || !fields[0].ends_with(".service") {
                continue;
            }
            let state = match fields[2] {
                "active" => "Activo",
                "inactive" => "Inactivo",
                "failed" => "Fallido",
                "activating" => "Iniciando",
                s => s,
            };
            let sub = match fields[3] {
                "running" => "En ejecución",
                "exited" => "Finalizado",
                "dead" => "Detenido",
                "failed" => "Error",
                s => s,
            };
            rows.push(Row {
                key: format!("{user}:{}", fields[0]),
                name: fields[0].trim_end_matches(".service").into(),
                cols: [
                    if user { "Usuario" } else { "Sistema" }.into(),
                    state.into(),
                    sub.into(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
                ..Default::default()
            });
        }
    }
    rows
}
fn scope(cg: &str) -> Option<(String, u32, bool)> {
    let name = cg
        .split('/')
        .find_map(|s| s.trim().strip_prefix("app-")?.strip_suffix(".scope"))?;
    let (id, pid) = name.rsplit_once('-')?;
    Some((
        id.trim_start_matches("gnome-").replace("\\x2d", "-"),
        pid.parse().ok()?,
        id.starts_with("gnome-"),
    ))
}

fn desktop(id: &str) -> Option<(String, String)> {
    crate::web_apps::desktop(match id {
        "io.winspace.FileManager1" => "io.winspace.Development",
        "com.google.Chrome" => "google-chrome",
        other => other,
    })
}
impl Row {
    #[cfg(test)]
    pub fn arrow_at(&self, x: f64) -> bool {
        let left = 12. + 18. * self.depth as f64;
        self.nums[0] == 0.
            && (self.header || self.key.starts_with("app:"))
            && (left - 7.0..left + 17.0).contains(&x)
    }

    fn format(&mut self) {
        for (k, &v) in self.nums.iter().enumerate() {
            self.cols[k] = if v < 0. {
                "—".into()
            } else {
                match k {
                    0 if v == 0. => String::new(),
                    0 => format!("{v:.0}"),
                    1 | 5 => format!("{v:.1}%"),
                    3 | 4 => crate::data::rate(v),
                    _ if v >= 1024. => format!("{:.2} GiB", v / 1024.),
                    _ => format!("{v:.1} MiB"),
                }
            };
        }
    }
    pub fn sum(name: String, key: String, rows: &[Row], header: bool, open: bool) -> Self {
        let mut r = Row {
            name,
            key,
            header,
            open,
            depth: usize::from(!header),
            ..Default::default()
        };
        if !header {
            r.app_id = rows[0].app_id.clone();
            r.icon = rows[0].icon.clone();
            r.bitmap = rows[0].bitmap.clone();
            r.group = r.name.clone()
        }
        r.threads = rows.iter().map(|row| row.threads).sum();
        for k in 1..7 {
            let mut values = rows
                .iter()
                .map(|r| r.nums[k])
                .filter(|v| *v >= 0.)
                .peekable();
            r.nums[k] = if values.peek().is_some() {
                values.sum()
            } else {
                -1.
            };
        }
        r.format();
        r
    }
}
#[derive(Default)]
pub struct Model {
    pub raw: Vec<Row>,
    pub shown: Vec<Row>,
    pub query: String,
    pub order: usize,
    pub reverse: bool,
    pub svc: bool,
    pub closed: HashSet<String>,
    pub expanded: HashSet<String>,
    pub heat: bool,
    pub selected: String,
}
impl Model {
    pub fn sort(&mut self) {
        let k = self.order;
        let reverse = self.reverse;
        let svc = self.svc;
        let compare = |a: &Row, b: &Row| {
            let ord = if k == 0 {
                a.name.cmp(&b.name)
            } else if svc {
                a.cols[k - 1].cmp(&b.cols[k - 1])
            } else {
                a.nums[k - 1].total_cmp(&b.nums[k - 1])
            };
            (if reverse { ord.reverse() } else { ord })
                .then(a.name.cmp(&b.name))
                .then(a.key.cmp(&b.key))
        };
        let q = &self.query;
        let mut filtered: Vec<_> = self
            .raw
            .iter()
            .filter(|r| {
                q.is_empty()
                    || r.name.to_lowercase().contains(q)
                    || r.group.to_lowercase().contains(q)
                    || r.cols[..if svc { 3 } else { 1 }]
                        .iter()
                        .any(|s| s.to_lowercase().contains(q))
            })
            .cloned()
            .collect();
        filtered.sort_by(compare);
        if svc {
            self.shown = filtered;

            return;
        }
        let (apps, mut other): (Vec<_>, Vec<_>) =
            filtered.into_iter().partition(|r| !r.group.is_empty());
        self.shown.clear();
        if !apps.is_empty() {
            let open = !self.closed.contains("apps");
            let pid_count = apps.iter().filter(|r| r.nums[0] > 0.).count();
            let mut header = Row::sum(String::new(), "apps".into(), &apps, true, open);
            let mut groups: HashMap<String, Vec<Row>> = HashMap::new();
            for r in apps {
                groups.entry(r.app_id.clone()).or_default().push(r)
            }
            header.name = format!("Aplicaciones ({}) · {} PID", groups.len(), pid_count);
            self.shown.push(header);
            if open {
                let mut parents = vec![];
                for (name, rows) in &groups {
                    if rows[0].nums[0] < 0. {
                        let mut web = rows[0].clone();
                        web.depth = 1;
                        parents.push(web);
                        continue;
                    }
                    let key = format!("app:{name}");
                    let open = self.expanded.contains(&key);
                    parents.push(Row::sum(rows[0].group.clone(), key, rows, false, open))
                }
                parents.sort_by(compare);
                for r in parents {
                    let children = r.open.then(|| groups.remove(&r.app_id).unwrap());
                    self.shown.push(r);
                    if let Some(mut rows) = children {
                        for c in &mut rows {
                            c.depth = 2
                        }
                        self.shown.extend(rows)
                    }
                }
            }
        }
        if !other.is_empty() {
            let open = !self.closed.contains("other");
            self.shown.push(Row::sum(
                format!("Procesos ({})", other.len()),
                "other".into(),
                &other,
                true,
                open,
            ));
            if open {
                for c in &mut other {
                    c.depth = 1
                }
                self.shown.extend(other)
            }
        }
    }
}
pub fn owned(pid: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(format!("/proc/{pid}")).is_ok_and(|s| s.uid() == unsafe { libc::geteuid() })
}
pub fn signal(r: &Row, sig: i32) -> Result<(), String> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let pid = r.nums[0] as u32;
    if pid <= 1 || pid == std::process::id() || !owned(pid) {
        return Err("Proceso protegido o de otro usuario".into());
    }
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let handle = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    if !parse(&stat).is_some_and(|(name, _, start, _, _)| name == r.name && start == r.start) {
        return Err("El proceso ya cambió o terminó".into());
    }
    if unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            handle.as_raw_fd(),
            sig,
            std::ptr::null::<libc::siginfo_t>(),
            0,
        )
    } != 0
    {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}
#[test]
fn scope_and_desktop() {
    assert_eq!(
        scope(r"0::/user.slice/app-gnome-mission\x2dcenter-420.scope"),
        Some(("mission-center".into(), 420, true))
    );
    assert_eq!(scope("0::/system.slice/dbus.service"), None);
}
#[test]
fn groups_and_search() {
    let mut m = Model {
        raw: vec![],
        shown: vec![],
        query: String::new(),
        order: 3,
        reverse: true,
        svc: false,
        closed: HashSet::new(),
        expanded: HashSet::new(),
        heat: true,
        selected: String::new(),
    };
    for i in 1..=3 {
        let mut r = Row {
            app_id: "Browser".into(),
            group: if i < 3 {
                "Browser".into()
            } else {
                String::new()
            },
            nums: [i as f64, 2., 30., -1., -1., -1., -1.],
            ..Default::default()
        };
        r.format();
        m.raw.push(r);
    }
    m.sort();
    assert_eq!(m.shown.len(), 4);
    assert!(m.shown[1].arrow_at(34.));
    assert!(!m.shown[1].arrow_at(57.));
    assert!(!m.shown[1].arrow_at(210.));
    assert!(m.shown[0].arrow_at(15.));
    assert!(!m.shown[0].arrow_at(38.));
    assert_eq!(m.shown[1].nums, [0., 4., 60., -1., -1., -1., -1.]);
    m.expanded.insert("app:Browser".into());
    m.sort();
    assert_eq!(m.shown.len(), 6);
    m.query = "2".into();
    m.sort();
    assert_eq!(m.shown.len(), 3);
    assert_eq!(m.shown[2].cols[0], "2");
}
#[test]
fn total_counts_each_pid_once() {
    let rows = vec![
        Row {
            nums: [2., 10., 5., 400., 30., 2., -1.],
            ..Default::default()
        },
        Row {
            nums: [3., 4., 8., 20., 10., 0., -1.],
            ..Default::default()
        },
        Row {
            nums: [-1.; 7],
            ..Default::default()
        },
    ];
    let total = Row::sum("Total".into(), "total".into(), &rows, true, false);
    assert_eq!(total.nums, [0., 14., 13., 420., 40., 2., -1.]);
    assert_eq!(total.cols[0], "");
    assert_eq!(total.cols[6], "—");
}

#[test]
fn disposable_process_signals() {
    use std::os::unix::process::ExitStatusExt;
    struct Sleeper(std::process::Child);
    impl Drop for Sleeper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    for sig in [libc::SIGTERM, libc::SIGKILL] {
        let mut child = Sleeper(
            std::process::Command::new("/usr/bin/sleep")
                .arg("10")
                .spawn()
                .unwrap(),
        );
        let pid = child.0.id();
        // spawn can return while exec is still replacing the process name.
        // Wait until sleep has actually entered its timed wait.
        let deadline = Instant::now() + std::time::Duration::from_secs(2);
        let stat = loop {
            let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
            if s.contains("(sleep) S ") {
                break s;
            }
            assert!(Instant::now() < deadline, "sleep did not become ready");
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        let (name, _, start, _, _) = parse(&stat).unwrap();
        let mut r = Row {
            name,
            start: start + 1,
            ..Default::default()
        };
        r.nums[0] = pid as f64;
        assert!(signal(&r, 0).is_err());
        r.start = start;
        signal(&r, libc::SIGSTOP).unwrap();
        let mut status = 0;
        assert_eq!(
            unsafe { libc::waitpid(pid as i32, &mut status, libc::WUNTRACED) },
            pid as i32
        );
        assert!(libc::WIFSTOPPED(status));
        signal(&r, libc::SIGCONT).unwrap();
        signal(&r, sig).unwrap();
        assert_eq!(child.0.wait().unwrap().signal(), Some(sig));
    }
}

#[test]
#[ignore = "samples live process counters inside tools/desktop"]
fn live_renderer_slow_interval() {
    let mut t = Tracker::default();
    t.processes(None);
    t.at = Some(Instant::now() - std::time::Duration::from_millis(5100));
    let rows = t.processes(None);
    let this = rows
        .iter()
        .find(|r| r.nums[0] == std::process::id() as f64)
        .unwrap();
    assert!(this.nums[1] >= 0. && this.nums[3] >= 0.);
}

pub fn service_info(r: &Row) -> String {
    let Some((scope, unit)) = r.key.split_once(':') else {
        return "Servicio no válido".into();
    };
    let Some(text)=crate::data::command(&["4","/usr/bin/systemctl",if scope=="true" {"--user"}else{"--system"},"--no-pager","--property=Description,ActiveState,SubState,MainPID,MemoryCurrent,UnitFileState,FragmentPath","show","--",unit]) else {return "No se pudo consultar systemd".into()};
    text.lines()
        .filter_map(|line| {
            let (key, val) = line.split_once('=')?;
            let label = match key {
                "Description" => "Descripción",
                "ActiveState" => "Estado",
                "SubState" => "Detalle",
                "MainPID" => "PID principal",
                "UnitFileState" => "Inicio",
                "FragmentPath" => "Archivo",
                "MemoryCurrent" => {
                    return Some(format!(
                        "Memoria   {:.1} MiB",
                        val.parse::<u64>().ok()? as f64 / 1048576.
                    ))
                }
                _ => return None,
            };
            Some(format!("{label}   {val}"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}
