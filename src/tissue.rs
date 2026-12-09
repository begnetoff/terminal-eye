use crate::{
    config::{Art, Profile},
    geom::{Point, Rect, Rng, View, field, grain, hash, mix},
    microdot,
    render::{Cell, Renderer, Rgb, stroke},
};

pub struct Tissue {
    pub map: Vec<Cell>,
    pulses: Vec<(usize, Cell, usize)>,
    depths: Vec<(usize, Cell, Cell)>,
    epoch: i32,
    exposure: u8,
}
impl Tissue {
    pub fn new(view: View, seed: u64, art: &Art) -> Self {
        let mut body = Self {
            map: vec![Cell::EMPTY; view.cols * view.rows],
            pulses: Vec::new(),
            depths: Vec::new(),
            epoch: -1,
            exposure: 0,
        };
        if art.tissue < 0.02 || !view.usable {
            return body;
        }
        let w = view.cols as f32;
        let h = view.rows as f32;
        // Anatomical fields use normalized scene coordinates; no redraw-dependent random noise.
        for (y, line) in body.map.chunks_mut(view.cols).enumerate() {
            let v = (y as f32 + 0.5) / h;
            for (x, cell) in line.iter_mut().enumerate() {
                let u = (x as f32 + 0.5) / w;
                let edge = ((u - 0.5).abs() * 1.23 + (v - 0.5).abs()).clamp(0., 1.);
                if edge < 0.31 {
                    continue;
                }
                let band = (29. * u
                    + 11. * v
                    + 2.1 * (v * 9. - u * 3.).sin()
                    + 0.7 * (v * 17. + u * 7.).sin())
                .sin()
                .abs();
                let striation = (u * 31. - v * 23. + (v * 18.).cos()).sin().abs();
                let n = field(seed, u * 173., v * 173.);
                if band < 0.15 && n < 0.34 && striation < 0.51 {
                    let ink = mix(15., 54., art.tissue)
                        * (0.57 + 0.76 * edge)
                        * (1. - 0.48 * art.darkness);
                    let c = Cell::new(
                        if n < 0.10 {
                            ':'
                        } else if art.ascii {
                            '.'
                        } else {
                            '·'
                        },
                        Rgb(ink * 0.91, ink, ink * 0.87),
                        4,
                    );
                    *cell = if art.microdot() {
                        microdot::distant(x, y, c)
                    } else {
                        c
                    };
                }
                // An immense folded membrane, visible only during a deep manifestation.
                let z = (17. * u - 23. * v + 2.7 * (v * 7. + u * 5.).cos()).sin();
                let cross = (u * 11. + v * 6. + 1.3 * (v * 7.).cos()).sin().abs();
                if z.abs() < 0.14 && cross < 0.80 && n < 0.68 {
                    let c = Cell::new(
                        if art.ascii { '.' } else { '·' },
                        Rgb(106., 80., 67.).scale(0.54 + 0.46 * edge),
                        4,
                    );
                    let c = if art.microdot() {
                        microdot::distant(x, y, c)
                    } else {
                        c
                    };
                    if c != Cell::EMPTY {
                        body.depths.push((y * view.cols + x, *cell, c));
                    }
                }
            }
        }
        let roots = if art.profile == Profile::Colony {
            16
        } else if art.profile == Profile::Abomination {
            13
        } else {
            11
        };
        for id in 0..roots {
            let mut rng = Rng(hash(seed ^ 0xb04d_110e ^ id as u64));
            let side = id % 4;
            let along = rng.between(0.025, 0.98);
            let from = match side {
                0 => Point::new(along, 0.006),
                1 => Point::new(0.994, along),
                2 => Point::new(along, 0.994),
                _ => Point::new(0.006, along),
            };
            let mut tangent = (Point::new(0.5, 0.5) - from) * rng.between(0.30, 0.96);
            tangent += Point::new(rng.between(-0.16, 0.16), rng.between(-0.13, 0.13));
            body.fiber(
                view,
                from,
                tangent,
                if art.detail.level() >= 2 { 3 } else { 2 },
                id,
                rng.next(),
                art,
            );
        }
        // The base under the deeper layer must include all foreground roots.
        for (i, original, _) in &mut body.depths {
            *original = body.map[*i];
        }
        body
    }

    #[allow(clippy::too_many_arguments)]
    fn fiber(
        &mut self,
        view: View,
        from: Point,
        tangent: Point,
        depth: u8,
        id: usize,
        seed: u64,
        art: &Art,
    ) {
        let mut rng = Rng(seed);
        let size = Point::new(view.cols as f32, view.rows as f32);
        let bend = Point::new(rng.between(-0.06, 0.06), rng.between(-0.055, 0.055));
        let path = |t: f32| from + tangent * t + bend * (t * (1. - t) * 2.5);
        let steps = (Point::new(tangent.x * size.x, tangent.y * size.y).length()
            * if art.microdot() { 2.2 } else { 1.45 }) as usize
            + 2;
        let mut before = from;
        for i in 0..steps {
            let t = i as f32 / steps as f32;
            let point = path(t);
            let px = point.x * size.x;
            let py = point.y * size.y;
            if !(0. ..size.x).contains(&px) || !(0. ..size.y).contains(&py) {
                continue;
            }
            let x = px as usize;
            let y = py as usize;
            let n = grain(seed, (t * 1200.) as usize, id);
            if n > 0.26 + t * 0.25 {
                let delta = point - before;
                let light = (16. + 41. * art.tissue)
                    * (0.60 + 0.12 * depth as f32)
                    * (0.72 + 0.36 * n)
                    * (1. - 0.45 * art.darkness);
                let c = Cell::new(
                    stroke(delta.x * size.x, delta.y * size.y, art.ascii),
                    Rgb(light * 1.06, light * 0.86, light * 0.79),
                    4,
                );
                let at = y * view.cols + x;
                let shade = if art.microdot() {
                    // Actual subcell coordinates for the narrow connective path.
                    let bit = (py.fract() * 4.) as usize * 2 + (px.fract() * 2.) as usize;
                    let symbol = [1, 8, 2, 16, 4, 32, 64, 128][bit.min(7)];
                    let old = self.map[at].glyph() as u32;
                    let mask = if (0x2800..0x2900).contains(&old) {
                        (old - 0x2800) as u8
                    } else {
                        0
                    };
                    Cell::new(
                        microdot::glyph(mask | symbol),
                        Rgb(light * 1.35, light * 1.03, light * 0.94),
                        4,
                    )
                } else {
                    c
                };
                self.map[at] = shade;
                if depth > 1 && id.is_multiple_of(3) && i.is_multiple_of(6) && t < 0.68 {
                    self.pulses.push((at, shade, id));
                }
            }
            before = point;
        }
        if depth > 1 {
            for (i, t) in [0.33, 0.67].into_iter().enumerate() {
                let hand = if (id + i).is_multiple_of(2) { 1. } else { -1. };
                let turn = tangent.rotate(0.55 * hand, 0.83) * rng.between(0.29, 0.48);
                self.fiber(view, path(t), turn, depth - 1, id, rng.next(), art);
            }
        }
    }
    pub fn update(&mut self, elapsed: f32, view: View, renderer: &mut Renderer, atmosphere: f32) {
        let epoch = (elapsed * 2.0) as i32;
        let exposure = (atmosphere.clamp(0., 1.) * 12.).round() as u8;
        if epoch == self.epoch && exposure == self.exposure {
            return;
        }
        self.epoch = epoch;
        let change = |renderer: &mut Renderer, index: usize| {
            let x = index % view.cols;
            let y = index / view.cols;
            renderer.invalidate(Rect {
                x0: x,
                x1: x + 1,
                y0: y,
                y1: y + 1,
            });
        };
        for &(i, original, id) in &self.pulses {
            let phase = elapsed * 0.71 + id as f32 * 1.7;
            let light = 0.84 + 0.38 * phase.sin().max(0.).powi(6);
            let fresh = original.tint(light, 4);
            if fresh != self.map[i] {
                self.map[i] = fresh;
                change(renderer, i);
            }
        }
        if exposure != self.exposure || exposure > 0 {
            for &(i, base, deep) in &self.depths {
                let fresh = if exposure > 0 && base == Cell::EMPTY {
                    deep.tint(f32::from(exposure) / 12., 4)
                } else {
                    base
                };
                if fresh != self.map[i] {
                    self.map[i] = fresh;
                    change(renderer, i);
                }
            }
        }
        self.exposure = exposure;
    }
}
