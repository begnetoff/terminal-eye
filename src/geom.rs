use std::ops::{Add, AddAssign, Mul, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}
impl Point {
    pub const ZERO: Self = Self::new(0., 0.);
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
    pub fn mix(self, b: Self, t: f32) -> Self {
        self + (b - self) * t
    }
    pub fn rotate(self, sin: f32, cos: f32) -> Self {
        Self::new(self.x * cos - self.y * sin, self.x * sin + self.y * cos)
    }
}
impl Add for Point {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self::new(self.x + b.x, self.y + b.y)
    }
}
impl AddAssign for Point {
    fn add_assign(&mut self, b: Self) {
        *self = *self + b;
    }
}
impl Sub for Point {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        Self::new(self.x - b.x, self.y - b.y)
    }
}
impl Mul<f32> for Point {
    type Output = Self;
    fn mul(self, b: f32) -> Self {
        Self::new(self.x * b, self.y * b)
    }
}

pub const MAX_COLS: usize = 768;
pub const MAX_ROWS: usize = 384;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub cols: usize,
    pub rows: usize,
    // Physical character width divided by its height.
    pub aspect: f32,
    pub usable: bool,
}
impl View {
    pub fn new(cols: usize, rows: usize, px: usize, py: usize) -> Self {
        let aspect = if px > 0 && py > 0 && cols > 0 && rows > 0 {
            ((px as f32 / cols as f32) / (py as f32 / rows as f32)).clamp(0.32, 0.82)
        } else {
            0.49
        };
        Self {
            cols: cols.clamp(1, MAX_COLS),
            rows: rows.clamp(1, MAX_ROWS),
            aspect,
            usable: cols >= 24 && rows >= 9,
        }
    }
    pub fn center(self) -> Point {
        Point::new((self.cols - 1) as f32 * 0.5, (self.rows - 1) as f32 * 0.49)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}
impl Rect {
    pub fn around(p: Point, x: f32, y: f32, v: View) -> Self {
        Self {
            x0: ((p.x - x).floor() as usize).min(v.cols),
            y0: ((p.y - y).floor() as usize).min(v.rows),
            x1: ((p.x + x + 1.).ceil() as usize).min(v.cols),
            y1: ((p.y + y + 1.).ceil() as usize).min(v.rows),
        }
    }
    pub fn width(self) -> usize {
        self.x1.saturating_sub(self.x0)
    }
    pub fn len(self) -> usize {
        self.width() * self.y1.saturating_sub(self.y0)
    }
    pub fn intersection(self, b: Self) -> Self {
        Self {
            x0: self.x0.max(b.x0),
            y0: self.y0.max(b.y0),
            x1: self.x1.min(b.x1),
            y1: self.y1.min(b.y1),
        }
    }
    pub fn union(self, b: Self) -> Self {
        Self {
            x0: self.x0.min(b.x0),
            y0: self.y0.min(b.y0),
            x1: self.x1.max(b.x1),
            y1: self.y1.max(b.y1),
        }
    }
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
pub fn bell(x: f32) -> f32 {
    if x.abs() < 3.8 { (-x * x).exp() } else { 0. }
}

pub fn hash(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}
pub fn grain(seed: u64, x: usize, y: usize) -> f32 {
    let key = seed ^ (x as u64).wrapping_mul(0xd6e8_feb8_6659_fd93) ^ (y as u64).rotate_left(32);
    (hash(key) >> 40) as f32 / 16_777_216.0
}

pub fn field(seed: u64, x: f32, y: f32) -> f32 {
    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    let tx = x - xi as f32;
    let ty = y - yi as f32;
    let tx = tx * tx * (3. - 2. * tx);
    let ty = ty * ty * (3. - 2. * ty);
    let n = |dx: i32, dy: i32| grain(seed, (xi + dx) as usize, (yi + dy) as usize);
    mix(mix(n(0, 0), n(1, 0), tx), mix(n(0, 1), n(1, 1), tx), ty)
}

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        hash(self.0)
    }
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / 16_777_216.0
    }
    pub fn between(&mut self, a: f32, b: f32) -> f32 {
        mix(a, b, self.unit())
    }
    pub fn index(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub fn chance(&mut self, p: f32) -> bool {
        self.unit() < p
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_view() {
        let view = View::new(65535, 65535, 0, 0);
        assert_eq!((view.cols, view.rows), (MAX_COLS, MAX_ROWS));
        assert!(!View::new(0, 1, 0, 0).usable);
        assert_eq!(Rect::around(Point::new(-12., -20.), 2., 3., view).len(), 0);
    }
    #[test]
    fn seeded_noise() {
        assert_eq!(Rng(42).next(), Rng(42).next());
        assert_ne!(grain(5, 17, 8), grain(5, 18, 8));
    }
}
