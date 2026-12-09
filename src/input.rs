use crate::geom::Point;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Quit,
    Blink,
    Click(Point),
    Profile,
    Detail,
    Pause,
    Stats,
    Help,
    Renderer,
    FontUp,
    FontDown,
    HorrorUp,
    HorrorDown,
}

pub struct Input {
    pending: Vec<u8>,
    escape_since: Option<f32>,
    pub point: Option<Point>,
    pub moved: f32,
    pub focused: bool,
    pub commands: Vec<Command>,
}
impl Default for Input {
    fn default() -> Self {
        Self {
            pending: Vec::with_capacity(1200),
            escape_since: None,
            point: None,
            moved: -100.,
            focused: true,
            commands: Vec::with_capacity(8),
        }
    }
}

impl Input {
    pub fn feed(&mut self, data: &[u8], now: f32) {
        self.commands.clear();
        self.pending.extend_from_slice(data);
        let mut i = 0;
        while i < self.pending.len() {
            let c = self.pending[i];
            if c != 27 {
                let key = match c {
                    b'H' => Some(Command::HorrorUp),
                    b'h' => Some(Command::HorrorDown),
                    _ => match c.to_ascii_lowercase() {
                        b'q' | 4 => Some(Command::Quit),
                        b' ' => Some(Command::Blink),
                        b'p' => Some(Command::Profile),
                        b'd' => Some(Command::Detail),
                        b'f' => Some(Command::Pause),
                        b's' => Some(Command::Stats),
                        b'?' => Some(Command::Help),
                        b'r' => Some(Command::Renderer),
                        b'+' | b'=' => Some(Command::FontUp),
                        b'-' => Some(Command::FontDown),
                        _ => None,
                    },
                };
                if let Some(key) = key {
                    self.commands.push(key);
                }
                i += 1;
            } else {
                let sequence = &self.pending[i..];
                if sequence.len() == 1 {
                    break;
                }
                if sequence[1] == b'[' {
                    let Some(j) = sequence[2..].iter().position(|b| (0x40..=0x7e).contains(b))
                    else {
                        if sequence.len() >= 72 {
                            i = self.pending.len();
                        }
                        break;
                    };
                    let end = j + 2;
                    let body = &sequence[2..=end];
                    if body == b"I" {
                        self.focused = true;
                    } else if body == b"O" {
                        self.focused = false;
                        self.point = None;
                    } else if let Some((point, down)) = mouse(body) {
                        if self.point != Some(point) {
                            self.moved = now;
                        }
                        self.point = Some(point);
                        if down {
                            self.commands.push(Command::Click(point));
                        }
                    }
                    i += end + 1;
                } else if sequence[1] == b'O' {
                    if sequence.len() < 3 {
                        break;
                    }
                    i += 3;
                } else {
                    i += 2;
                }
            }
            self.escape_since = None;
        }
        if i != 0 {
            self.pending.drain(..i);
        }
        if self.pending.is_empty() {
            self.escape_since = None;
        } else if now - *self.escape_since.get_or_insert(now) >= 0.078 {
            if self.pending == b"\x1b" {
                self.commands.push(Command::Quit);
            }
            self.pending.clear();
            self.escape_since = None;
        }
    }
    pub fn waiting(&self) -> bool {
        self.escape_since.is_some()
    }
}

fn mouse(bytes: &[u8]) -> Option<(Point, bool)> {
    let (&action, prefix) = bytes.split_last()?;
    if action != b'M' && action != b'm' {
        return None;
    }
    let text = std::str::from_utf8(prefix.strip_prefix(b"<")?).ok()?;
    let mut parts = text.split(';');
    let button: u8 = parts.next()?.parse().ok()?;
    let x: u16 = parts.next()?.parse().ok()?;
    let y: u16 = parts.next()?.parse().ok()?;
    if x == 0 || y == 0 || parts.next().is_some() {
        return None;
    }
    Some((
        Point::new(f32::from(x - 1), f32::from(y - 1)),
        action == b'M' && button == 0,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fragmented_mouse_and_escape() {
        let mut input = Input::default();
        input.feed(b"\x1b[<0;11", 0.0);
        assert!(input.waiting());
        input.feed(b";6M", 0.03);
        assert_eq!(input.commands, [Command::Click(Point::new(10., 5.))]);
        input.feed(b"\x1b[<32;17;19M", 0.04);
        assert!(input.commands.is_empty());
        input.feed(b"\x1b[<0;70001;2M\x1b[O\x1b", 0.1);
        assert!(!input.focused);
        input.feed(b"", 0.2);
        assert_eq!(input.commands, [Command::Quit]);
    }
}
