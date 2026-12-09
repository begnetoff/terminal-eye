//! True Unicode braille: 2×4 positions, one ANSI foreground per cell.
//! Stable, screen-anchored ordered dithering; all eight probes are ephemeral.
use crate::render::{Cell, Rgb};

const BIT: [u8; 8] = [1, 8, 2, 16, 4, 32, 64, 128];
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

pub fn offset(i: usize) -> (f32, f32) {
    ((i % 2) as f32 * 0.50 - 0.25, (i / 2) as f32 * 0.25 - 0.375)
}
pub fn glyph(mask: u8) -> char {
    char::from_u32(0x2800 + u32::from(mask)).unwrap()
}
fn rgb(c: Cell) -> Rgb {
    let v = c.color();
    Rgb((v >> 16) as f32, ((v >> 8) & 255) as f32, (v & 255) as f32)
}
pub fn pack(x: usize, y: usize, samples: [Cell; 8]) -> Cell {
    pack_inner(x, y, samples, 1.64)
}
fn pack_inner(x: usize, y: usize, samples: [Cell; 8], strength: f32) -> Cell {
    let mut mask = 0;
    let mut red = 0.;
    let mut green = 0.;
    let mut blue = 0.;
    let mut sum = 0.;
    let mut peak: f32 = 0.;
    let tile =
        crate::geom::hash(((x / 2) as u64).wrapping_mul(0x9e3779b9) ^ (y as u64).rotate_left(21));
    for (i, s) in samples.into_iter().enumerate() {
        if s == Cell::EMPTY {
            continue;
        }
        let c = rgb(s);
        let luminance = (c.0 * 0.24 + c.1 * 0.63 + c.2 * 0.13) / 255.;
        // Presence and luminance both matter. Sparse, near-black tissues remain empty.
        let ink = (luminance * 1.03 + luminance.sqrt() * 0.40 - 0.085).clamp(0., 0.99);
        // Each 4x4 ordered pattern is oriented differently by a stable tile hash.
        // It avoids a regular diagonal hatch while remaining frame-invariant.
        let a = (x * 2 + i % 2) % 4;
        let b = (y * 4 + i / 2) % 4;

        let (a, b) = if tile & 1 == 0 { (a, b) } else { (b, a) };
        let a = if tile & 2 == 0 { a } else { 3 - a };
        let b = if tile & 4 == 0 { b } else { 3 - b };
        let threshold = (f32::from(BAYER[b][a]) + 0.5) / 16.;
        if ink <= threshold {
            continue;
        }
        mask |= BIT[i];
        // Brighter samples (not just the mean) preserve corneal reflections and thin rims.
        let weight = 0.1 + luminance * luminance * 2.7;
        red += c.0 * weight;
        green += c.1 * weight;
        blue += c.2 * weight;
        sum += weight;
        peak = peak.max(c.peak());
    }
    if mask == 0 {
        return Cell::EMPTY;
    }
    let c = Rgb(red / sum, green / sum, blue / sum);
    let gain = (strength + (1. - peak / 255.) * 0.29).min(255. / c.peak().max(1.));
    Cell::new(glyph(mask), c.scale(gain), 5)
}

/// Background and very distant structures can share one probe: it still packs into
/// the same stable 2×4 pattern, never writing decorative ASCII.
pub fn distant(x: usize, y: usize, sample: Cell) -> Cell {
    pack_inner(x, y, [sample; 8], 1.18)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_positions_and_empty() {
        for i in 0..8 {
            let mut samples = [Cell::EMPTY; 8];
            samples[i] = Cell::new('@', Rgb(255., 255., 255.), 1);
            assert_eq!(pack(0, 0, samples).glyph(), glyph(BIT[i]));
        }
        assert_eq!(pack(1, 4, [Cell::EMPTY; 8]), Cell::EMPTY);
        let white = Cell::new('@', Rgb(255., 255., 255.), 1);
        assert_eq!(pack(0, 0, [white; 8]).glyph(), '⣿');
    }
}
