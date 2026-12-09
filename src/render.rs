use crate::geom::{Rect, View, mix};

#[derive(Clone, Copy, Debug)]
pub struct Rgb(pub f32, pub f32, pub f32);
impl Rgb {
    pub const fn gray(v: f32) -> Self {
        Self(v, v, v)
    }
    pub fn blend(self, b: Self, t: f32) -> Self {
        Self(
            mix(self.0, b.0, t),
            mix(self.1, b.1, t),
            mix(self.2, b.2, t),
        )
    }
    pub fn scale(self, factor: f32) -> Self {
        Self(self.0 * factor, self.1 * factor, self.2 * factor)
    }
    pub fn peak(self) -> f32 {
        self.0.max(self.1).max(self.2)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell(u64);
impl Cell {
    pub const EMPTY: Self = Self(0);
    pub fn new(glyph: char, rgb: Rgb, step: u32) -> Self {
        if glyph == ' ' || rgb.peak() < 6. {
            return Self::EMPTY;
        }
        let q = |n: f32| ((n.clamp(0., 255.) as u32 + step / 2) / step * step).min(255);
        let color = q(rgb.0) << 16 | q(rgb.1) << 8 | q(rgb.2);
        Self(u64::from(color) << 24 | glyph as u64)
    }
    pub fn glyph(self) -> char {
        if self == Self::EMPTY {
            ' '
        } else {
            char::from_u32((self.0 & 0xff_ffff) as u32).unwrap_or(' ')
        }
    }
    pub fn color(self) -> u32 {
        (self.0 >> 24) as u32
    }
    pub fn tint(self, light: f32, step: u32) -> Self {
        if self == Self::EMPTY {
            return self;
        }
        let color = self.color();
        Self::new(
            self.glyph(),
            Rgb(
                (color >> 16) as f32,
                ((color >> 8) & 255) as f32,
                (color & 255) as f32,
            )
            .scale(light),
            step,
        )
    }
}

pub fn density(value: f32, material: usize) -> char {
    const RAMPS: [&[u8]; 3] = [b" .':;-~=+ivxX#%@", b" .,:;~+=rxoO0#%@", b" .,:;+=-/xXW#%@"];
    let ramp = RAMPS[material];
    ramp[(value.clamp(0., 1.) * (ramp.len() - 1) as f32).round() as usize] as char
}
pub fn stroke(dx: f32, dy: f32, ascii: bool) -> char {
    if dy.abs() < dx.abs() * 0.29 {
        '-'
    } else if dx.abs() < dy.abs() * 0.29 {
        '|'
    } else {
        match (dx * dy > 0., ascii) {
            (true, true) => '\\',
            (false, true) => '/',
            (true, false) => '╲',
            (false, false) => '╱',
        }
    }
}

pub fn cursor(out: &mut Vec<u8>, x: usize, y: usize) {
    out.extend_from_slice(b"\x1b[");
    decimal(out, y as u32 + 1);
    out.push(b';');
    decimal(out, x as u32 + 1);
    out.push(b'H');
}
fn decimal(out: &mut Vec<u8>, mut value: u32) {
    let mut digits = [0u8; 10];
    let mut i = digits.len();
    loop {
        i -= 1;
        digits[i] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    out.extend_from_slice(&digits[i..]);
}
fn foreground(out: &mut Vec<u8>, color: u32) {
    out.extend_from_slice(b"\x1b[38;2;");
    decimal(out, color >> 16);
    out.push(b';');
    decimal(out, color >> 8 & 255);
    out.push(b';');
    decimal(out, color & 255);
    out.push(b'm');
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    pub prepared: usize,
    pub changed: usize,
    pub bytes: usize,
}

pub struct Renderer {
    view: View,
    frame: Vec<Cell>,
    previous: Vec<Cell>,
    owner: Vec<u16>,
    spans: Vec<(usize, usize)>,
    out: Vec<u8>,
    clear: bool,
    synced: bool,
}
impl Renderer {
    pub fn new(view: View, synced: bool) -> Self {
        let len = view.rows * view.cols;
        Self {
            view,
            frame: vec![Cell::EMPTY; len],
            previous: vec![Cell::EMPTY; len],
            owner: vec![0; len],
            spans: vec![(0, view.cols); view.rows],
            out: Vec::with_capacity(len * 4),
            clear: true,
            synced,
        }
    }
    pub fn resize(&mut self, view: View) {
        self.view = view;
        let len = view.rows * view.cols;
        self.frame.resize(len, Cell::EMPTY);
        self.previous.resize(len, Cell::EMPTY);
        self.previous.fill(Cell::EMPTY);
        self.owner.resize(len, 0);
        self.spans.resize(view.rows, (0, view.cols));
        self.spans.fill((0, view.cols));
        self.clear = true;
    }
    pub fn invalidate(&mut self, rect: Rect) {
        if rect.x0 >= rect.x1 {
            return;
        }
        for (lo, hi) in &mut self.spans[rect.y0..rect.y1] {
            *lo = (*lo).min(rect.x0);
            *hi = (*hi).max(rect.x1);
        }
    }
    pub fn fill(&mut self, background: &[Cell]) {
        let cols = self.view.cols;
        for (y, &(lo, hi)) in self.spans.iter().enumerate() {
            if lo >= hi {
                continue;
            }
            let range = y * cols + lo..y * cols + hi;
            self.frame[range.clone()].copy_from_slice(&background[range.clone()]);
            self.owner[range].fill(0);
        }
    }
    pub fn layer(&mut self, rect: Rect, pixels: &[Cell], owner: u16) {
        if rect.len() == 0 {
            return;
        }
        let cols = self.view.cols;
        let width = rect.width();
        for y in rect.y0..rect.y1 {
            let (lo, hi) = self.spans[y];
            let (lo, hi) = (lo.max(rect.x0), hi.min(rect.x1));
            if lo >= hi {
                continue;
            }
            let start = (y - rect.y0) * width + lo - rect.x0;
            for (x, &pixel) in (lo..hi).zip(&pixels[start..start + hi - lo]) {
                if pixel != Cell::EMPTY {
                    self.frame[y * cols + x] = pixel;
                    self.owner[y * cols + x] = owner;
                }
            }
        }
    }
    pub fn overlay(&mut self, x0: usize, y: usize, text: &str) {
        let Some(&(lo, hi)) = self.spans.get(y) else {
            return;
        };
        for (x, ch) in (x0..hi).zip(text.chars()) {
            if x >= lo {
                self.frame[y * self.view.cols + x] = Cell::new(ch, Rgb(143., 151., 141.), 8);
                self.owner[y * self.view.cols + x] = 0;
            }
        }
    }
    pub fn hit(&self, x: usize, y: usize) -> u16 {
        if x >= self.view.cols || y >= self.view.rows {
            return 0;
        }
        self.owner[y * self.view.cols + x]
    }
    pub fn owned(&self, id: u16) -> (usize, usize) {
        let mut cells = 0;
        let mut dots = 0;
        for (&owner, &cell) in self.owner.iter().zip(&self.frame) {
            if owner != id || cell == Cell::EMPTY {
                continue;
            }
            cells += 1;
            let n = cell.glyph() as u32;
            if (0x2800..0x2900).contains(&n) {
                dots += (n - 0x2800).count_ones() as usize;
            }
        }
        (cells, dots)
    }
    pub fn capture(&self) -> Vec<u8> {
        let mut out = b"\x1b[0m\x1b[2J\x1b[H".to_vec();
        for (y, row) in self.frame.chunks(self.view.cols).enumerate() {
            if let Some(last) = row.iter().rposition(|p| *p != Cell::EMPTY) {
                cursor(&mut out, 0, y);
                let mut color = u32::MAX;
                let mut utf8 = [0u8; 4];
                for cell in &row[..=last] {
                    if *cell != Cell::EMPTY && cell.color() != color {
                        color = cell.color();
                        foreground(&mut out, color);
                    }
                    out.extend_from_slice(cell.glyph().encode_utf8(&mut utf8).as_bytes());
                }
            }
        }
        out.extend_from_slice(b"\x1b[0m");
        out
    }
    pub fn diff(&mut self) -> (&[u8], FrameStats) {
        self.out.clear();
        let mut stats = FrameStats::default();
        if self.synced {
            self.out.extend_from_slice(b"\x1b[?2026h");
        }
        let header = self.out.len();
        if self.clear {
            self.out.extend_from_slice(b"\x1b[0m\x1b[2J\x1b[H");
            self.clear = false;
        }
        let mut color = u32::MAX;
        let mut utf8 = [0u8; 4];
        let cols = self.view.cols;
        for (y, span) in self.spans.iter_mut().enumerate() {
            let (lo, hi) = *span;
            *span = (cols, 0);
            stats.prepared += hi.saturating_sub(lo);
            let mut next_x = usize::MAX;
            for x in lo..hi {
                let index = y * cols + x;
                let current = self.frame[index];
                if self.previous[index] == current {
                    continue;
                }
                self.previous[index] = current;
                stats.changed += 1;
                if next_x != x {
                    // Copy a very short run if it avoids another cursor instruction.
                    if next_x < x && x - next_x <= 2 {
                        for skipped in &self.frame[y * cols + next_x..index] {
                            if *skipped != Cell::EMPTY && skipped.color() != color {
                                color = skipped.color();
                                foreground(&mut self.out, color);
                            }
                            self.out.extend_from_slice(
                                skipped.glyph().encode_utf8(&mut utf8).as_bytes(),
                            );
                        }
                    } else {
                        cursor(&mut self.out, x, y);
                    }
                }
                if current != Cell::EMPTY && current.color() != color {
                    color = current.color();
                    foreground(&mut self.out, color);
                }
                self.out
                    .extend_from_slice(current.glyph().encode_utf8(&mut utf8).as_bytes());
                next_x = x + 1;
            }
        }
        if self.out.len() == header {
            self.out.clear();
        } else if self.synced {
            self.out.extend_from_slice(b"\x1b[?2026l");
        }
        stats.bytes = self.out.len();
        (&self.out, stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn removing_an_eye_only_erases_its_cells() {
        let v = View::new(60, 15, 0, 0);
        let mut r = Renderer::new(v, true);
        let bg = vec![Cell::EMPTY; v.cols * v.rows];
        let rect = Rect {
            x0: 10,
            y0: 3,
            x1: 12,
            y1: 4,
        };
        r.fill(&bg);
        r.layer(rect, &[Cell::new('@', Rgb::gray(240.), 4); 2], 17);
        assert_eq!(r.hit(11, 3), 17);
        assert_eq!(r.diff().1.changed, 2);
        assert!(r.diff().0.is_empty());
        r.invalidate(rect);
        r.fill(&bg);
        let (bytes, meta) = r.diff();
        assert_eq!(meta.changed, 2);
        assert!(bytes.windows(2).any(|b| b == b"  "));
        assert!(!bytes.windows(4).any(|b| b == b"[2J "));
        assert_eq!(r.hit(11, 3), 0);
    }
}
