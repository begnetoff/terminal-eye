use crate::{
    config::Settings,
    geom::{Point, View, hash},
    platform,
    scene::Pulse,
};
use serde_json::Value;
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const MAX_PEERS: usize = 64;
const HD: Duration = Duration::from_millis(31);

pub fn hypr_path() -> Option<PathBuf> {
    let mut path = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
    let tag = env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    if tag.is_empty()
        || !tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    path.push("hypr");
    path.push(tag);
    path.join(".socket.sock").exists().then_some(path)
}

pub fn can_tag() -> bool {
    env::var_os("TMUX").is_none()
        && env::var_os("STY").is_none()
        && (env::var_os("KITTY_WINDOW_ID").is_some()
            || env::var("TERM").is_ok_and(|v| v == "xterm-kitty"))
}

fn runtime() -> io::Result<PathBuf> {
    let base = env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR отсутствует"))?;
    let signature =
        env::var("HYPRLAND_INSTANCE_SIGNATURE").unwrap_or_else(|_| "terminal".to_owned());
    let session = signature.bytes().fold(0u64, |a, b| hash(a ^ u64::from(b)));
    let root = PathBuf::from(base).join(format!("eye-v1-{session:016x}"));
    match fs::DirBuilder::new().mode(0o700).create(&root) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    let info = fs::symlink_metadata(&root)?;
    if !info.is_dir() || info.uid() != platform::uid() || info.mode() & 0o077 != 0 {
        return Err(io::Error::other("небезопасный каталог IPC"));
    }
    Ok(root)
}

fn lockfile(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Bounds {
    pub origin: Point,
    pub size: Point,
    pub visible: Option<bool>,
}
impl Bounds {
    fn project(self, p: Point, view: View) -> Point {
        Point::new(
            (p.x - self.origin.x) * view.cols as f32 / self.size.x - 0.5,
            (p.y - self.origin.y) * view.rows as f32 / self.size.y - 0.5,
        )
    }
    fn center(self) -> Point {
        self.origin + self.size * 0.5
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Snapshot {
    pub cursor: Option<Point>,
    pub window: Option<Bounds>,
    pub peer: Option<Point>,
    pub count: usize,
    pub cursor_queries: u64,
    pub geometry_queries: u64,
    pub pid: u32,
}
impl Snapshot {
    pub fn position(self, view: View) -> Option<Point> {
        Some(self.window?.project(self.cursor?, view))
    }
    pub fn neighbor(self, view: View) -> Option<Point> {
        Some(self.window?.project(self.peer?, view))
    }
    pub fn visible(self) -> Option<bool> {
        self.window?.visible
    }
    fn wire(self) -> String {
        let p = self.cursor.unwrap_or(Point::new(f32::NAN, f32::NAN));
        let w = self.window.unwrap_or_default();
        let peer = self.peer.unwrap_or(Point::new(f32::NAN, f32::NAN));
        format!(
            "S {} {} {} {} {} {} {} {} {} {} {} {} {}\n",
            p.x,
            p.y,
            w.origin.x,
            w.origin.y,
            w.size.x,
            w.size.y,
            w.visible.map_or(-1, i8::from),
            peer.x,
            peer.y,
            self.count,
            self.cursor_queries,
            self.geometry_queries,
            self.pid
        )
    }
    fn parse(line: &str) -> Option<Self> {
        let mut p = line.split_ascii_whitespace();
        if p.next()? != "S" {
            return None;
        }
        let cursor = pair(&mut p)?;
        let origin = pair(&mut p)?;
        let size = pair(&mut p)?;
        let visible = match p.next()? {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        };
        let peer = pair(&mut p)?;
        Some(Self {
            cursor: finite(cursor),
            window: (finite(origin).is_some()
                && finite(size).is_some()
                && size.x > 0.
                && size.y > 0.)
                .then_some(Bounds {
                    origin,
                    size,
                    visible,
                }),
            peer: finite(peer),
            count: p.next()?.parse().ok()?,
            cursor_queries: p.next()?.parse().ok()?,
            geometry_queries: p.next()?.parse().ok()?,
            pid: p.next()?.parse().ok()?,
        })
    }
}
fn pair<'a>(p: &mut impl Iterator<Item = &'a str>) -> Option<Point> {
    Some(Point::new(p.next()?.parse().ok()?, p.next()?.parse().ok()?))
}
fn finite(p: Point) -> Option<Point> {
    (p.x.is_finite() && p.y.is_finite()).then_some(p)
}
fn pulse(value: &str) -> Option<Pulse> {
    if value == "blink" {
        Some(Pulse::Blink)
    } else if let Some(seed) = value.strip_prefix("migration:") {
        Some(Pulse::Migration(seed.parse().ok()?))
    } else {
        Some(Pulse::Event(value.parse().ok()?))
    }
}
fn wire_pulse(pulse: Pulse) -> String {
    let word = match pulse {
        Pulse::Blink => "blink",
        Pulse::Event(event) => event.name(),
        Pulse::Migration(seed) => return format!("P migration:{seed}\n"),
    };
    format!("P {word}\n")
}
fn read_lines(
    stream: &mut UnixStream,
    pending: &mut Vec<u8>,
    mut receive: impl FnMut(&str),
) -> io::Result<()> {
    let mut scratch = [0u8; 2048];
    for _ in 0..6 {
        match stream.read(&mut scratch) {
            Ok(0) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
            Ok(n) => {
                pending.extend_from_slice(&scratch[..n]);
                if pending.len() > 8192 {
                    return Err(io::Error::other("oversized IPC frame"));
                }
                let mut prefix = 0;
                for (i, &byte) in pending.iter().enumerate() {
                    if byte == b'\n' {
                        if let Ok(line) = std::str::from_utf8(&pending[prefix..i]) {
                            receive(line);
                        }
                        prefix = i + 1;
                    }
                }
                pending.drain(..prefix);
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => (),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub struct Link {
    directory: Option<PathBuf>,
    stream: Option<UnixStream>,
    pending: Vec<u8>,
    pub latest: Snapshot,
    pub incoming: Option<Pulse>,
    updated: Instant,
    retry: Instant,
    activity: Instant,
    focus: Option<bool>,
    global: bool,
    sync: bool,
    sync_events: bool,
}
impl Link {
    pub fn new(settings: &Settings) -> Self {
        let now = Instant::now();
        let global = settings.global && can_tag() && hypr_path().is_some();
        let directory = if global || settings.sync {
            runtime().ok()
        } else {
            None
        };
        Self {
            directory,
            stream: None,
            pending: Vec::with_capacity(1024),
            latest: Snapshot::default(),
            incoming: None,
            updated: now,
            retry: now,
            activity: now,
            focus: None,
            global,
            sync: settings.sync,
            sync_events: settings.sync_events,
        }
    }
    pub fn title(&self) -> bool {
        self.directory.is_some() && can_tag() && hypr_path().is_some()
    }
    pub fn fd(&self) -> Option<i32> {
        self.stream.as_ref().map(AsRawFd::as_raw_fd)
    }
    fn connect(&mut self, now: Instant) {
        let Some(dir) = &self.directory else { return };
        if now < self.retry {
            return;
        }
        let socket = dir.join("socket");
        self.retry = now + Duration::from_millis(350);
        let mut connected = UnixStream::connect(&socket).ok();
        if connected.is_none()
            && let Ok(boot) = lockfile(&dir.join("start.lock"))
            && platform::lock(&boot).unwrap_or(false)
        {
            connected = UnixStream::connect(&socket).ok();
            if connected.is_none() {
                let spawned = env::current_exe().ok().and_then(|exe| {
                    Command::new(exe)
                        .arg("--broker")
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                        .ok()
                });
                if let Some(mut child) = spawned {
                    // The broker is detached from the terminal. Reap it if this client
                    // remains around long enough to see the last client disconnect.
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    for _ in 0..12 {
                        std::thread::sleep(Duration::from_millis(8));
                        connected = UnixStream::connect(&socket).ok();
                        if connected.is_some() {
                            break;
                        }
                    }
                }
            }
        }
        if let Some(mut stream) = connected {
            let _ = stream.set_write_timeout(Some(HD));
            let hello = format!(
                "H {} {} {} {}\n",
                std::process::id(),
                u8::from(self.global),
                u8::from(self.sync),
                u8::from(self.sync_events)
            );
            if stream.write_all(hello.as_bytes()).is_ok() && stream.set_nonblocking(true).is_ok() {
                self.stream = Some(stream);
                self.updated = now;
                self.focus = None;
            }
        }
    }
    fn reset(&mut self) {
        self.stream = None;
        self.pending.clear();
        self.latest = Snapshot::default();
    }
    fn output(&mut self, message: &[u8]) {
        if let Some(stream) = &mut self.stream
            && stream.write_all(message).is_err()
        {
            self.reset();
        }
    }
    pub fn send(&mut self, item: Pulse) {
        if !self.sync || item.is_event() && !self.sync_events {
            return;
        }
        let line = wire_pulse(item);
        self.output(line.as_bytes());
    }
    pub fn update(&mut self, now: Instant, focused: bool, moving: bool) {
        if self.stream.is_none() {
            self.connect(now);
        }
        if let Some(stream) = self.stream.as_mut() {
            let latest = &mut self.latest;
            let updated = &mut self.updated;
            let incoming = &mut self.incoming;
            let result = read_lines(stream, &mut self.pending, |line| {
                if let Some(value) = Snapshot::parse(line) {
                    *latest = value;
                    *updated = now;
                } else if let Some(value) = line.strip_prefix("P ").and_then(pulse) {
                    *incoming = Some(value);
                }
            });
            if result.is_err() || now.duration_since(self.updated) > Duration::from_secs(5) {
                self.reset();
            }
        }
        if self.focus != Some(focused) {
            self.focus = Some(focused);
            self.output(if focused { b"F 1\n" } else { b"F 0\n" });
        }
        if moving && now.duration_since(self.activity) > Duration::from_millis(275) {
            self.activity = now;
            self.output(b"A\n");
        }
    }
}

struct Peer {
    socket: UnixStream,
    buffer: Vec<u8>,
    pid: u32,
    global: bool,
    sync: bool,
    events: bool,
    focused: bool,
    since: Instant,
    live: bool,
}
impl Peer {
    fn new(socket: UnixStream, now: Instant) -> Self {
        Self {
            socket,
            buffer: Vec::new(),
            pid: 0,
            global: false,
            sync: false,
            events: false,
            focused: true,
            since: now,
            live: true,
        }
    }
}

fn hypr_request(path: &Path, command: &[u8]) -> Option<Value> {
    let mut stream = UnixStream::connect(path).ok()?;
    stream.set_read_timeout(Some(HD)).ok()?;
    stream.set_write_timeout(Some(HD)).ok()?;
    stream.write_all(command).ok()?;
    let mut out = Vec::with_capacity(8192);
    stream.take(3_000_000).read_to_end(&mut out).ok()?;
    serde_json::from_slice(&out).ok()
}
fn json_point(value: &Value) -> Option<Point> {
    finite(Point::new(
        value.get(0)?.as_f64()? as f32,
        value.get(1)?.as_f64()? as f32,
    ))
}
struct Output {
    id: i64,
    active: i64,
    special: i64,
    on: bool,
}
fn active_outputs(value: &Value) -> Vec<Output> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|record| {
            Some(Output {
                id: record.get("id")?.as_i64()?,
                active: record.get("activeWorkspace")?.get("id")?.as_i64()?,
                special: record
                    .pointer("/specialWorkspace/id")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
                on: record.get("dpmsStatus").and_then(Value::as_bool) != Some(false)
                    && record.get("disabled").and_then(Value::as_bool) != Some(true),
            })
        })
        .collect()
}

fn workspace_visible(record: &Value, outputs: &[Output]) -> Option<bool> {
    let workspace = record.pointer("/workspace/id")?.as_i64()?;
    let monitor = record.get("monitor")?.as_i64()?;
    let output = outputs.iter().find(|out| out.id == monitor)?;
    let pinned = record.get("pinned").and_then(Value::as_bool) == Some(true);
    Some(
        output.on
            && (pinned
                || outputs.iter().any(|o| {
                    o.on && (workspace == o.active || (o.special != 0 && workspace == o.special))
                })),
    )
}

fn window_ids(doc: &Value, outputs: &[Output]) -> Vec<(u32, Bounds)> {
    let Some(windows) = doc.as_array() else {
        return vec![];
    };
    windows
        .iter()
        .filter_map(|record| {
            let pid = record
                .get("title")?
                .as_str()?
                .strip_prefix("EYE:")?
                .parse()
                .ok()?;
            let origin = json_point(record.get("at")?)?;
            let size = json_point(record.get("size")?)?;
            if size.x <= 0. || size.y <= 0. {
                return None;
            }
            let visible = if record.get("mapped").and_then(Value::as_bool) == Some(false)
                || record.get("hidden").and_then(Value::as_bool) == Some(true)
                || record.get("visible").and_then(Value::as_bool) == Some(false)
            {
                Some(false)
            } else {
                workspace_visible(record, outputs)
                    .or_else(|| record.get("visible").and_then(Value::as_bool))
            };
            Some((
                pid,
                Bounds {
                    origin,
                    size,
                    visible,
                },
            ))
        })
        .collect()
}

struct DesktopState {
    path: Option<PathBuf>,
    events: Option<UnixStream>,
    windows: Vec<(u32, Bounds)>,
    outputs: Vec<Output>,
    cursor: Option<Point>,
    last_move: Instant,
    query_cursor: Instant,
    query_windows: Instant,
    query_outputs: Instant,
    cursor_queries: u64,
    geometry_queries: u64,
}
impl DesktopState {
    fn new(now: Instant) -> Self {
        let path = hypr_path();
        let events = path
            .as_ref()
            .and_then(|p| UnixStream::connect(p.join(".socket2.sock")).ok())
            .and_then(|s| s.set_nonblocking(true).ok().map(|()| s));
        Self {
            path,
            events,
            windows: vec![],
            outputs: vec![],
            cursor: None,
            last_move: now,
            query_cursor: now,
            query_windows: now,
            query_outputs: now,
            cursor_queries: 0,
            geometry_queries: 0,
        }
    }
    fn event(&mut self, now: Instant) {
        let Some(socket) = &mut self.events else {
            return;
        };
        let mut bytes = [0u8; 2048];
        match socket.read(&mut bytes) {
            Ok(0) => self.events = None,
            Ok(len) => {
                if bytes[..len].split(|ch| *ch == b'\n').any(|item| {
                    [
                        b"workspace".as_slice(),
                        b"movewindow",
                        b"openwindow",
                        b"closewindow",
                        b"activewindow",
                        b"focusedmon",
                        b"monitor",
                        b"changefloatingmode",
                        b"windowtitle",
                        b"activespecial",
                    ]
                    .iter()
                    .any(|prefix| item.starts_with(prefix))
                }) {
                    self.query_windows = self.query_windows.min(now + Duration::from_millis(105));
                    if bytes[..len].split(|ch| *ch == b'\n').any(|item| {
                        [
                            b"workspace".as_slice(),
                            b"activespecial",
                            b"monitor",
                            b"focusedmon",
                        ]
                        .iter()
                        .any(|prefix| item.starts_with(prefix))
                    }) {
                        self.query_outputs =
                            self.query_outputs.min(now + Duration::from_millis(105));
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
            Err(_) => self.events = None,
        }
    }
    fn update(&mut self, peers: &[Peer], now: Instant, activity: Instant) -> bool {
        let Some(path) = &self.path else { return false };
        let mut changed = false;
        if now >= self.query_windows && peers.iter().any(|p| p.pid > 0) {
            if now >= self.query_outputs {
                self.geometry_queries += 1;
                if let Some(outputs) = hypr_request(&path.join(".socket.sock"), b"j/monitors") {
                    self.outputs = active_outputs(&outputs);
                } else {
                    self.outputs.clear();
                }
                self.query_outputs = now + Duration::from_millis(3800);
            }
            self.geometry_queries += 1;
            if let Some(records) = hypr_request(&path.join(".socket.sock"), b"j/clients") {
                self.windows = window_ids(&records, &self.outputs);
            } else {
                self.windows.clear();
            }
            self.query_windows =
                now + Duration::from_millis(if self.windows.is_empty() { 430 } else { 1600 });
            changed = true;
        }
        let want = peers.iter().any(|p| {
            p.global
                && self
                    .windows
                    .iter()
                    .any(|(id, box_)| *id == p.pid && box_.visible != Some(false))
        });
        if want && now >= self.query_cursor {
            self.cursor_queries += 1;
            let cursor =
                hypr_request(&path.join(".socket.sock"), b"j/cursorpos").and_then(|value| {
                    finite(Point::new(
                        value.get("x")?.as_f64()? as f32,
                        value.get("y")?.as_f64()? as f32,
                    ))
                });
            if let (Some(old), Some(new)) = (self.cursor, cursor)
                && (new - old).length() > 0.24
            {
                self.last_move = now;
            }
            changed |= self.cursor != cursor;
            self.cursor = cursor;
            let recent = now
                .duration_since(self.last_move.max(activity))
                .as_secs_f32();
            self.query_cursor = now
                + Duration::from_millis(if recent < 0.78 {
                    65
                } else if recent < 10. {
                    149
                } else {
                    330
                });
        } else if !want {
            self.cursor = None;
            if now >= self.query_cursor {
                self.query_cursor = now + Duration::from_millis(200);
            }
        }
        changed
    }
    fn window(&self, pid: u32) -> Option<Bounds> {
        self.windows
            .iter()
            .find(|(id, _)| *id == pid)
            .map(|(_, bounds)| *bounds)
    }
    fn snapshot(&self, peer: &Peer, all: &[Peer]) -> Snapshot {
        let window = self.window(peer.pid);
        let others = all
            .iter()
            .filter(|p| p.pid > 0 && p.pid != peer.pid && peer.sync && p.sync);
        let count = others.clone().count();
        let neighbor = window.and_then(|own| {
            others
                .filter_map(|p| self.window(p.pid))
                .min_by(|a, b| {
                    let distance = |x: Bounds| {
                        (x.center() - own.center()).length()
                            + if x.visible == Some(false) {
                                20_000.
                            } else {
                                0.
                            }
                    };
                    distance(*a).total_cmp(&distance(*b))
                })
                .map(Bounds::center)
        });
        Snapshot {
            cursor: if peer.global { self.cursor } else { None },
            window,
            peer: neighbor,
            count,
            cursor_queries: self.cursor_queries,
            geometry_queries: self.geometry_queries,
            pid: std::process::id(),
        }
    }
}

struct SocketGuard(PathBuf);
impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn broker() -> io::Result<()> {
    platform::install_signals();
    let root = runtime()?;
    let lock = lockfile(&root.join("broker.lock"))?;
    if !platform::lock(&lock)? {
        return Ok(());
    }
    let socket = root.join("socket");
    let _ = fs::remove_file(&socket);
    let listen = UnixListener::bind(&socket)?;
    let _cleanup = SocketGuard(socket);
    listen.set_nonblocking(true)?;

    let now = Instant::now();
    let mut desktop = DesktopState::new(now);
    let mut peers = Vec::with_capacity(16);
    let mut activity = now;
    let mut lonely = now;
    let mut broadcast = now;
    let mut last_event: Option<Instant> = None;
    let mut last_blink: Option<Instant> = None;
    let mut fds = Vec::with_capacity(MAX_PEERS + 2);
    let mut ready = Vec::with_capacity(MAX_PEERS + 2);
    let mut messages = Vec::with_capacity(8);
    while !platform::stopping() {
        let now = Instant::now();
        if peers.is_empty() && now.duration_since(lonely).as_secs_f32() > 2.2 {
            break;
        }
        fds.clear();
        fds.push(listen.as_raw_fd());
        if let Some(events) = &desktop.events {
            fds.push(events.as_raw_fd());
        }
        fds.extend(peers.iter().map(|p: &Peer| p.socket.as_raw_fd()));
        let timeout = if peers.is_empty() {
            Duration::from_millis(160)
        } else {
            desktop
                .query_cursor
                .saturating_duration_since(now)
                .clamp(Duration::from_millis(12), Duration::from_millis(175))
        };
        platform::wait_readable(&fds, timeout, &mut ready)?;
        let now = Instant::now();
        let mut changed = false;
        if ready.contains(&listen.as_raw_fd()) {
            while let Ok((stream, _)) = listen.accept() {
                if peers.len() >= MAX_PEERS {
                    continue;
                }
                stream.set_nonblocking(true)?;
                peers.push(Peer::new(stream, now));
                desktop.query_windows = now;
                changed = true;
            }
        }
        if let Some(events) = &desktop.events
            && ready.contains(&events.as_raw_fd())
        {
            desktop.event(now);
        }
        messages.clear();
        for peer in &mut peers {
            if !ready.contains(&peer.socket.as_raw_fd()) {
                continue;
            }
            let pid = &mut peer.pid;
            let global = &mut peer.global;
            let sync = &mut peer.sync;
            let events = &mut peer.events;
            let focused = &mut peer.focused;
            let result = read_lines(&mut peer.socket, &mut peer.buffer, |line| {
                let mut fields = line.split_ascii_whitespace();
                match fields.next() {
                    Some("H") if *pid == 0 => {
                        *pid = fields.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                        *global = fields.next() == Some("1");
                        *sync = fields.next() == Some("1");
                        *events = fields.next() == Some("1");
                        changed = true;
                    }
                    Some("A") if *pid != 0 => activity = now,
                    Some("F") if *pid != 0 => {
                        *focused = fields.next() == Some("1");
                        changed = true;
                    }
                    Some("P") if *pid != 0 && *sync => {
                        if let Some(item) = fields.next().and_then(pulse) {
                            match item {
                                Pulse::Blink
                                    if last_blink.is_none_or(|t| {
                                        now.duration_since(t).as_secs_f32() > 0.48
                                    }) =>
                                {
                                    last_blink = Some(now);
                                    messages.push((*pid, item));
                                }
                                Pulse::Event(_) | Pulse::Migration(_)
                                    if *events
                                        && last_event.is_none_or(|t| {
                                            now.duration_since(t).as_secs_f32() > 17.
                                        }) =>
                                {
                                    last_event = Some(now);
                                    messages.push((*pid, item));
                                }
                                _ => (),
                            }
                        }
                    }
                    _ => (),
                }
            });
            if result.is_err() {
                peer.live = false;
            }
        }
        let before = peers.len();
        peers.retain(|p| p.live && (p.pid != 0 || now.duration_since(p.since).as_secs_f32() < 2.));
        changed |= before != peers.len();
        if !peers.is_empty() || before > 0 {
            lonely = now;
        }
        changed |= desktop.update(&peers, now, activity);
        if (changed && now >= broadcast) || now.duration_since(broadcast).as_secs_f32() >= 0.68 {
            for index in 0..peers.len() {
                if peers[index].pid == 0 {
                    continue;
                }
                let snapshot = desktop.snapshot(&peers[index], &peers).wire();
                let peer = &mut peers[index];
                if peer.socket.write_all(snapshot.as_bytes()).is_err() {
                    peer.live = false;
                }
            }
            broadcast = now + Duration::from_millis(18);
        }
        for (sender, item) in &messages {
            let data = wire_pulse(*item);
            let migrate = item.migrates();
            for peer in peers.iter_mut().filter(|p| p.pid != *sender && p.sync) {
                if item.is_event() && !peer.events {
                    continue;
                }
                if peer.socket.write_all(data.as_bytes()).is_err() {
                    peer.live = false;
                } else if migrate {
                    break;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tagged_bounds_and_scaled_projection() {
        let doc = serde_json::json!([
            {"title":"unrelated","at":[0,0],"size":[5,5]},
            {"title":"EYE:8","at":[-950,25],"size":[650,720],"mapped":true,"visible":true},
            {"title":"EYE:9","at":[7,4],"size":[20,18],"hidden":true},
        ]);
        let bounds = window_ids(&doc, &[]);
        assert_eq!(bounds.len(), 2);
        assert_eq!(bounds[1].1.visible, Some(false));
        let snapshot = Snapshot {
            window: Some(bounds[0].1),
            cursor: Some(Point::new(-625., 385.)),
            ..Snapshot::default()
        };
        let arrived = Snapshot::parse(&snapshot.wire()).unwrap();
        assert_eq!(
            arrived.position(View::new(160, 62, 0, 0)),
            Some(Point::new(79.5, 30.5))
        );
        assert!(Snapshot::parse("S 12 invalid").is_none());
        assert!(
            Snapshot::parse(&Snapshot::default().wire())
                .unwrap()
                .position(View::new(80, 24, 0, 0))
                .is_none()
        );
    }
    #[test]
    fn a_mapped_workspace_can_still_be_offscreen() {
        let displays = active_outputs(&serde_json::json!([
            {"id":0,"activeWorkspace":{"id":1},"specialWorkspace":{"id":0},"dpmsStatus":true},
            {"id":1,"activeWorkspace":{"id":2},"specialWorkspace":{"id":-97},"dpmsStatus":true},
        ]));
        let doc = serde_json::json!([
            {"title":"EYE:8","at":[-950,25],"size":[650,720],"monitor":0,"workspace":{"id":-98},"visible":true},
            {"title":"EYE:9","at":[950,25],"size":[650,720],"monitor":1,"workspace":{"id":-97},"visible":true},
            {"title":"EYE:10","at":[-350,25],"size":[650,720],"monitor":0,"workspace":{"id":3},"pinned":true},
        ]);
        let found = window_ids(&doc, &displays);
        assert_eq!(found[0].1.visible, Some(false));
        assert_eq!(found[1].1.visible, Some(true));
        assert_eq!(found[2].1.visible, Some(true));
    }
    #[test]
    fn fragmented_input_and_disconnect() {
        let (mut a, mut b) = UnixStream::pair().unwrap();
        b.set_nonblocking(true).unwrap();
        let mut buffer = Vec::new();
        let mut seen = Vec::new();
        a.write_all(b"P stare\nP ").unwrap();
        read_lines(&mut b, &mut buffer, |s| seen.push(s.to_owned())).unwrap();
        assert_eq!(seen, ["P stare"]);
        drop(a);
        assert_eq!(
            read_lines(&mut b, &mut buffer, |_| ()).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
}
