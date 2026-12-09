//! Kitty control of an owned window or the exact single-pane local Omarchy terminal.
//! No configuration changes, no arbitrary sockets, and restore the original zoom on exit.
use crate::{geom::View, platform};
use std::{
    env, fs,
    io::{Read, Write},
    os::unix::{
        fs::{FileTypeExt, MetadataExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn private_runtime() -> Option<PathBuf> {
    let path = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
    let meta = fs::symlink_metadata(&path).ok()?;
    (path.is_absolute()
        && meta.is_dir()
        && !meta.file_type().is_symlink()
        && meta.uid() == platform::uid()
        && meta.mode() & 0o077 == 0)
        .then_some(path)
}

fn socket_path(runtime: &Path, pid: u32) -> PathBuf {
    runtime.join(format!("eye-kitty-{pid}.sock"))
}

pub fn configure_launch(kitty: &mut Command) {
    // Ensure the app doesn't inherit control of a parent Kitty.
    kitty
        .env_remove("EYE_KITTY_OWNER")
        .env_remove("EYE_KITTY_SOCKET");
    let Some(dir) = private_runtime() else {
        return;
    };
    let pid = std::process::id();
    let path = socket_path(&dir, pid);
    // AF_UNIX pathname length is limited; never replace an existing socket.
    if path.as_os_str().as_encoded_bytes().len() >= 104 || fs::symlink_metadata(&path).is_ok() {
        return;
    }
    let address = format!("unix:{}", path.display());
    kitty.args([
        "-o",
        "allow_remote_control=socket-only",
        "--listen-on",
        &address,
    ]);
    kitty
        .env("EYE_KITTY_OWNER", pid.to_string())
        .env("EYE_KITTY_SOCKET", &address);
}

pub struct Control {
    path: PathBuf,
    pid: u32,
    id: u32,
    external: bool,
    restore_font: Option<f32>,
}
impl Control {
    pub fn discover() -> Option<Self> {
        let pid: u32 = env::var("EYE_KITTY_OWNER").ok()?.parse().ok()?;
        if pid == 0 || env::var("KITTY_PID").ok()?.parse::<u32>().ok()? != pid {
            return None;
        }
        let path = socket_path(&private_runtime()?, pid);
        let address = format!("unix:{}", path.display());
        if env::var("KITTY_LISTEN_ON").ok()? != address
            || env::var("EYE_KITTY_SOCKET").ok()? != address
        {
            return None;
        }
        let id = env::var("KITTY_WINDOW_ID").ok()?.parse().ok()?;
        if id == 0 {
            return None;
        }
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.file_type().is_socket() || meta.uid() != platform::uid() {
            return None;
        }
        Some(Self {
            path,
            pid,
            id,
            external: false,
            restore_font: None,
        })
    }
    pub fn discover_existing() -> Option<Self> {
        // Only a directly attached, foreground local Kitty, not tmux/SSH/inherited TTYs.
        if env::var("TERM").ok()?.as_str() != "xterm-kitty"
            || ["TMUX", "STY", "SSH_CONNECTION", "SSH_TTY"]
                .iter()
                .any(|k| env::var_os(k).is_some())
            || unsafe { libc::tcgetpgrp(libc::STDIN_FILENO) != libc::getpgrp() }
        {
            return None;
        }
        let pid = env::var("KITTY_PID").ok()?.parse::<u32>().ok()?;
        let id = env::var("KITTY_WINDOW_ID").ok()?.parse::<u32>().ok()?;
        if id == 0 || pid == 0 {
            return None;
        }
        // Omarchy already creates this socket for local operations. Reuse only that exact private path.
        let path = private_runtime()?.join(format!("omarchy-kitty-{pid}"));
        if env::var("KITTY_LISTEN_ON").ok()? != format!("unix:{}", path.display()) {
            return None;
        }
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.file_type().is_socket() || meta.uid() != platform::uid() {
            return None;
        }
        Some(Self {
            path,
            pid,
            id,
            external: true,
            restore_font: None,
        })
    }
    pub fn is_owned(&self) -> bool {
        !self.external
    }
    fn ancestor_of_self(pid: u32) -> bool {
        let mut current = std::process::id();
        for _ in 0..64 {
            if current == pid {
                return true;
            }
            if current < 2 {
                break;
            }
            let Some(parent) = fs::read_to_string(format!("/proc/{current}/stat"))
                .ok()
                .and_then(|v| {
                    v.rsplit_once(')')
                        .and_then(|(_, r)| r.split_whitespace().nth(1)?.parse::<u32>().ok())
                })
            else {
                break;
            };
            if parent == current {
                break;
            }
            current = parent;
        }
        false
    }
    fn ensure_single_window(&self) -> Result<(), String> {
        let result = self.request("ls", serde_json::json!({"all_env_vars":false}), 1024 * 1024)?;
        let data = result["data"]
            .as_str()
            .ok_or("Kitty did not return window tree")?;
        let tree: serde_json::Value = serde_json::from_str(data).map_err(|e| e.to_string())?;
        for os_window in tree.as_array().ok_or("invalid Kitty window tree")? {
            let tabs = os_window["tabs"].as_array().ok_or("invalid Kitty tabs")?;
            let windows: Vec<_> = tabs
                .iter()
                .filter_map(|tab| tab["windows"].as_array())
                .flatten()
                .collect();
            if let Some(window) = windows
                .iter()
                .find(|w| w["id"].as_u64() == Some(u64::from(self.id)))
            {
                if windows.len() != 1 {
                    return Err("Kitty OS window has shared tabs/panes".into());
                }
                let pid = window["pid"]
                    .as_u64()
                    .and_then(|p| u32::try_from(p).ok())
                    .ok_or("invalid Kitty child PID")?;
                return if Self::ancestor_of_self(pid) {
                    Ok(())
                } else {
                    Err("not the current Kitty terminal".into())
                };
            }
        }
        Err("current Kitty window not found".into())
    }
    pub fn begin(&mut self, terminal: &mut platform::Terminal, points: f32) -> Result<(), String> {
        if !self.external {
            return Ok(());
        }
        self.ensure_single_window()?;
        let original = terminal
            .kitty_font_size()
            .ok_or("cannot read actual font size")?;
        self.restore_font = Some(original);
        if (original - points).abs() >= 0.001 {
            self.resize(points)?;
        }
        Ok(())
    }
    pub fn restore(&self) {
        if let Some(points) = self.restore_font {
            let _ = self.apply(points);
        }
    }
    fn apply(&self, points: f32) -> Result<(), String> {
        if !points.is_finite() || !(4.0..=1024.0).contains(&points) {
            return Err("invalid font".into());
        }
        self.request(
            "action",
            serde_json::json!({
                "action":format!("change_font_size current {points}"),
                "match_window":format!("id:{}",self.id),"self":false
            }),
            8192,
        )?;
        Ok(())
    }
    fn request(
        &self,
        cmd: &str,
        payload: serde_json::Value,
        max_reply: usize,
    ) -> Result<serde_json::Value, String> {
        use std::os::fd::AsRawFd;
        let mut stream = UnixStream::connect(&self.path).map_err(|e| e.to_string())?;
        // Check the socket peer is the exact local Kitty, not an inherited or replaced one.
        let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let rc = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast(),
                &mut len,
            )
        };
        if rc != 0 || cred.uid != platform::uid() || cred.pid as u32 != self.pid {
            return Err("unverified Kitty socket".into());
        }
        let timeout = Some(Duration::from_millis(420));
        stream
            .set_read_timeout(timeout)
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(timeout)
            .map_err(|e| e.to_string())?;
        let json =
            serde_json::json!({"cmd":cmd,"version":[0,26,0],"no_response":false,"payload":payload});
        let command = format!("\x1bP@kitty-cmd{json}\x1b\\");
        stream
            .write_all(command.as_bytes())
            .map_err(|e| e.to_string())?;
        let mut reply = Vec::with_capacity(256);
        let mut buf = [0u8; 512];
        let deadline = Instant::now() + Duration::from_millis(420);
        loop {
            let n = match stream.read(&mut buf) {
                Ok(n) => n,
                Err(e)
                    if e.kind() == std::io::ErrorKind::Interrupted && Instant::now() < deadline =>
                {
                    continue;
                }
                Err(e) => return Err(e.to_string()),
            };
            if n == 0 {
                break;
            }
            reply.extend_from_slice(&buf[..n]);
            if reply.ends_with(b"\x1b\\") {
                break;
            }
            if reply.len() > max_reply || Instant::now() >= deadline {
                return Err("Kitty response timeout".into());
            }
        }
        let body = reply
            .strip_prefix(b"\x1bP@kitty-cmd")
            .and_then(|b| b.strip_suffix(b"\x1b\\"))
            .ok_or("invalid Kitty response")?;
        let answer: serde_json::Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
        if answer["ok"].as_bool() == Some(true) {
            Ok(answer)
        } else {
            Err(answer["error"]
                .as_str()
                .unwrap_or("Kitty rejected font change")
                .into())
        }
    }

    /// Uses the acknowledged remote action then waits for the PTY's actual dimensions,
    /// not a guessed grid. Equal metrics may result from integer pixel rounding.
    pub fn resize(&self, points: f32) -> Result<(View, bool), String> {
        if self.external {
            self.ensure_single_window()?;
        }
        let old = platform::terminal_size();
        self.apply(points)?;
        let deadline = Instant::now() + Duration::from_millis(480);
        loop {
            let observed = platform::terminal_size();
            if observed != old {
                return Ok((observed, true));
            }
            if Instant::now() >= deadline || platform::stopping() {
                return Ok((observed, false));
            }
            thread::sleep(Duration::from_millis(12));
        }
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        self.restore();
    }
}
