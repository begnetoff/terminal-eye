//! Small Linux boundary. Only terminal ioctls, poll, file locks and signal flags use libc.
use crate::geom::View;
use std::{
    fs::File,
    io::{self, IsTerminal, Read, Write},
    mem::MaybeUninit,
    os::fd::{AsRawFd, RawFd},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

static STOP: AtomicBool = AtomicBool::new(false);
static RESIZE: AtomicBool = AtomicBool::new(false);
static SUSPEND: AtomicBool = AtomicBool::new(false);

extern "C" fn handle(signal: libc::c_int) {
    match signal {
        libc::SIGWINCH | libc::SIGCONT => RESIZE.store(true, Ordering::Relaxed),
        libc::SIGTSTP => SUSPEND.store(true, Ordering::Relaxed),
        _ => STOP.store(true, Ordering::Relaxed),
    }
}

pub fn install_signals() {
    // sigaction contains OS-managed data; handlers touch only lock-free atomic flags.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handle as *const () as usize;
        libc::sigemptyset(&mut action.sa_mask);
        for sig in [
            libc::SIGINT,
            libc::SIGQUIT,
            libc::SIGTERM,
            libc::SIGHUP,
            libc::SIGWINCH,
            libc::SIGTSTP,
            libc::SIGCONT,
        ] {
            libc::sigaction(sig, &action, std::ptr::null_mut());
        }
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
}
pub fn stopping() -> bool {
    STOP.load(Ordering::Relaxed)
}
pub fn resized() -> bool {
    RESIZE.swap(false, Ordering::Relaxed)
}
pub fn suspend_requested() -> bool {
    SUSPEND.swap(false, Ordering::Relaxed)
}
pub fn suspend_self() {
    // Called only after restoring the terminal.
    unsafe {
        libc::raise(libc::SIGSTOP);
    }
}
pub fn uid() -> u32 {
    // getuid takes no pointers and has no failure mode.
    unsafe { libc::getuid() }
}
pub fn lock(file: &File) -> io::Result<bool> {
    // The borrowed descriptor is open for the entire flock call.
    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result == 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::WouldBlock {
        Ok(false)
    } else {
        Err(error)
    }
}

pub fn terminal_size() -> View {
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    // ioctl writes one winsize on a valid file descriptor.
    if unsafe { libc::ioctl(libc::STDIN_FILENO, libc::TIOCGWINSZ, &mut size) } == 0
        && size.ws_col > 0
        && size.ws_row > 0
    {
        View::new(
            size.ws_col.into(),
            size.ws_row.into(),
            size.ws_xpixel.into(),
            size.ws_ypixel.into(),
        )
    } else {
        View::new(80, 24, 0, 0)
    }
}

pub fn wait_readable(fds: &[RawFd], wait: Duration, ready: &mut Vec<RawFd>) -> io::Result<()> {
    let mut storage = [libc::pollfd {
        fd: -1,
        events: libc::POLLIN,
        revents: 0,
    }; 67];
    let len = fds.len().min(storage.len());
    for (item, fd) in storage[..len].iter_mut().zip(fds) {
        item.fd = *fd;
    }
    let ms = wait.as_millis().min(i32::MAX as u128) as i32
        + i32::from(!wait.is_zero() && wait.as_millis() == 0);
    // The prefix holds initialized pollfd records and lives until poll returns.
    let rc = unsafe { libc::poll(storage.as_mut_ptr(), len as libc::nfds_t, ms) };
    ready.clear();
    if rc < 0 {
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    } else if rc > 0 {
        ready.extend(
            storage[..len]
                .iter()
                .filter(|item| item.revents != 0)
                .map(|item| item.fd),
        );
    }
    Ok(())
}

const ENTER: &[u8] = b"\x1b[?1049h\x1b[?25l\x1b[?1003h\x1b[?1006h\x1b[?1004h";
const LEAVE: &[u8] = b"\x1b[?2026l\x1b[?1004l\x1b[?1006l\x1b[?1003l\x1b[0m\x1b[?25h\x1b[?1049l";

pub struct Terminal {
    stdout: io::Stdout,
    old: libc::termios,
    live: bool,
    tag: bool,
}
impl Terminal {
    pub fn open(tag: bool) -> io::Result<Self> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(io::Error::other(
                "нужен интерактивный терминал либо --window",
            ));
        }
        let mut old = MaybeUninit::<libc::termios>::uninit();
        // Success initializes termios. No uninitialized bytes are read.
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, old.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut terminal = Self {
            stdout: io::stdout(),
            old: unsafe { old.assume_init() },
            live: false,
            tag,
        };
        terminal.enter()?;
        Ok(terminal)
    }
    fn enter(&mut self) -> io::Result<()> {
        let mut mode = self.old;
        mode.c_lflag &= !(libc::ICANON | libc::ECHO | libc::IEXTEN);
        mode.c_iflag &= !libc::IXON;
        mode.c_cc[libc::VMIN] = 1;
        mode.c_cc[libc::VTIME] = 0;
        // The original attributes are retained for Drop and suspension.
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &mode) } != 0 {
            return Err(io::Error::last_os_error());
        }
        self.live = true;
        self.stdout.write_all(ENTER)?;
        if self.tag {
            write!(
                self.stdout,
                "\x1b[22;0t\x1b]2;EYE:{}\x1b\\",
                std::process::id()
            )?;
        }
        self.stdout.flush()
    }
    fn leave(&mut self) {
        if !self.live {
            return;
        }
        if self.tag {
            let _ = self.stdout.write_all(b"\x1b[23;0t");
        }
        let _ = self.stdout.write_all(LEAVE);
        let _ = self.stdout.flush();
        // Restoration is attempted even if the terminal output has failed.
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &self.old);
        }
        self.live = false;
    }
    /// Kitty implements XTGETTCAP for this read-only capability. Query before
    /// consuming local mouse/key input so the exact existing zoom can be restored.
    pub fn kitty_font_size(&mut self) -> Option<f32> {
        const PREFIX: &[u8] = b"\x1bP1+r6b697474792d71756572792d666f6e745f73697a65=";
        self.write(b"\x1bP+q6b697474792d71756572792d666f6e745f73697a65\x1b\\")
            .ok()?;
        let deadline = std::time::Instant::now() + Duration::from_millis(350);
        let mut all = Vec::with_capacity(256);
        let mut ready = Vec::new();
        let mut bytes = [0u8; 512];
        while std::time::Instant::now() < deadline && !stopping() {
            wait_readable(
                &[libc::STDIN_FILENO],
                deadline.saturating_duration_since(std::time::Instant::now()),
                &mut ready,
            )
            .ok()?;
            if !ready.contains(&libc::STDIN_FILENO) {
                continue;
            }
            match Self::read(&mut bytes) {
                Ok(0) => return None,
                Ok(n) => all.extend_from_slice(&bytes[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            }
            if let Some(start) = all.windows(PREFIX.len()).position(|v| v == PREFIX) {
                let payload = &all[start + PREFIX.len()..];
                if let Some(end) = payload.windows(2).position(|v| v == b"\x1b\\") {
                    let raw = &payload[..end];
                    if raw.len() > 32 || !raw.len().is_multiple_of(2) {
                        return None;
                    }
                    let decoded = raw
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|b| u8::from_str_radix(std::str::from_utf8(b).ok()?, 16).ok())
                        .collect::<Option<Vec<_>>>()?;
                    let value = std::str::from_utf8(&decoded).ok()?.parse::<f32>().ok()?;
                    return (value.is_finite() && (4.0..=1024.0).contains(&value)).then_some(value);
                }
            }
            if all.len() > 4096 {
                return None;
            }
        }
        None
    }
    pub fn suspend(&mut self) -> io::Result<()> {
        self.leave();
        suspend_self();
        self.enter()
    }
    pub fn read(bytes: &mut [u8]) -> io::Result<usize> {
        io::stdin().read(bytes)
    }
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        if !bytes.is_empty() {
            self.stdout.write_all(bytes)?;
            self.stdout.flush()?;
        }
        Ok(())
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        self.leave();
    }
}
