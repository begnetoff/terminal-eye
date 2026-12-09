use crate::{
    config::{Archetype, Art, Palette, Profile},
    geom::{Point, Rect, Rng, View, bell, field, hash, mix, smooth},
    microdot,
    render::{Cell, Renderer, Rgb, density, stroke},
};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pupil {
    Round,
    Slit,
    Bar,
    Organic,
    Lobed,
    Fork,
    Many,
    Ragged,
    Flood,
    Pin,
}

impl Pupil {
    pub fn generate(rng: &mut Rng, horror: f32, kind: Archetype) -> Self {
        if kind == Archetype::Broken {
            return [Self::Fork, Self::Many, Self::Lobed][rng.index(3)];
        }
        if kind == Archetype::Parasite && rng.chance(0.52) {
            return [Self::Organic, Self::Ragged, Self::Slit][rng.index(3)];
        }
        let chance = rng.unit();
        if chance < 0.69 - horror * 0.08 {
            return Self::Round;
        }
        if chance < 0.79 {
            return Self::Slit;
        }
        if chance < 0.90 {
            return Self::Bar;
        }
        [
            Self::Organic,
            Self::Lobed,
            Self::Fork,
            Self::Many,
            Self::Ragged,
            Self::Flood,
            Self::Pin,
        ][rng.index(7)]
    }
    fn distance(self, p: Point, r: f32, a: f32, open: f32, phase: f32) -> f32 {
        match self {
            Self::Round => r,
            Self::Slit => {
                let width = mix(0.49, 0.23, smooth(0., open, p.y.abs()));
                Point::new(p.x / width, p.y * 0.86).length()
            }
            Self::Bar => {
                let x = p.x / 1.20;
                let y = p.y / 0.42;
                (x.powi(4) + y.powi(4)).sqrt().sqrt()
            }
            Self::Organic => {
                r / (1. + 0.14 * (a * 3. - phase).sin() + 0.09 * (a * 2. + phase).cos())
            }
            Self::Lobed => r / (0.79 + 0.24 * (a * 3. + phase).cos()),
            Self::Ragged => {
                r / (1. + 0.076 * (a * 11. + phase).sin() + 0.055 * (a * 19. - phase).sin())
            }
            Self::Fork => {
                let first = (p - Point::new(-0.28, 0.11 * phase.sin())).length() * 1.48;
                let second = (p - Point::new(0.29, -0.12 * (phase * 1.43).cos())).length() * 1.68;
                first.min(second)
            }
            Self::Many => {
                let spots = [
                    Point::new(0.03 + 0.06 * phase.sin(), -0.29),
                    Point::new(-0.34, 0.20 + 0.07 * (phase * 1.73).sin()),
                    Point::new(0.35, 0.18 - 0.08 * (phase * 0.83).cos()),
                ];
                spots
                    .iter()
                    .map(|pupil| (p - *pupil).length() * 2.05)
                    .fold(10., f32::min)
            }
            Self::Flood => r * 0.72,
            Self::Pin => r * 2.86,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub gaze: Point,
    pub pupil: f32,
    pub upper: f32,
    pub lower: f32,
    pub formation: f32,
    pub opacity: f32,
    pub strain: f32,
    pub death: f32,
    pub fracture: f32,
    pub ghost: f32,
    pub drift: f32,
    pub membrane: f32,
    pub internal: f32,
    pub depth: f32,
    pub reflection: f32,
    pub age: f32,
}
impl Default for Pose {
    fn default() -> Self {
        Self {
            gaze: Point::ZERO,
            pupil: 0.63,
            upper: 0.,
            lower: 0.,
            formation: 1.,
            opacity: 1.,
            strain: 0.,
            death: 0.,
            fracture: 0.,
            ghost: 0.,
            drift: 0.,
            membrane: 0.,
            internal: 0.,
            depth: 0.,
            reflection: 0.,
            age: 0.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BodyKey {
    upper: u8,
    lower: u8,
    formation: u8,
    opacity: u8,
    strain: i8,
    death: u8,
    membrane: u8,
    age: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PoseKey {
    body: BodyKey,
    x: i16,
    y: i16,
    pupil: u8,
    fracture: u8,
    ghost: u8,
    drift: u8,
    internal: u8,
    depth: u8,
    reflection: u8,
}
impl PoseKey {
    fn new(p: Pose, lod: u8, animated_iris: bool) -> Self {
        let cap = if lod >= 3 {
            68.
        } else if lod >= 2 {
            56.
        } else {
            36.
        };
        let sub = if lod >= 4 {
            200.
        } else if lod >= 2 {
            150.
        } else {
            99.
        };
        let step = |v: f32, stages: f32| (v.clamp(0., 1.) * stages).round() as u8;
        Self {
            body: BodyKey {
                upper: step(p.upper, cap),
                lower: step(p.lower, cap),
                formation: step(p.formation, 17.),
                opacity: step(p.opacity, 26.),
                strain: (p.strain.clamp(-1., 1.) * 9.).round() as i8,
                death: step(p.death, 13.),
                membrane: step(p.membrane, 36.),
                age: step(p.age, 24.),
            },
            x: (p.gaze.x * sub).round() as i16,
            y: (p.gaze.y * sub).round() as i16,
            pupil: step(p.pupil, 88.),
            fracture: step(p.fracture, 19.),
            ghost: step(p.ghost, 16.),
            drift: if animated_iris
                || p.fracture > 0.
                || p.ghost > 0.
                || p.internal > 0.12
                || p.membrane > 0.
            {
                (p.drift.rem_euclid(TAU) * 9.).round() as u8
            } else {
                0
            },
            internal: step(p.internal, 24.),
            depth: step(p.depth, 20.),
            reflection: step(p.reflection, 42.),
        }
    }
    fn decode(self, lod: u8) -> Pose {
        let cap = if lod >= 3 {
            68.
        } else if lod >= 2 {
            56.
        } else {
            36.
        };
        let sub = if lod >= 4 {
            200.
        } else if lod >= 2 {
            150.
        } else {
            99.
        };
        Pose {
            gaze: Point::new(f32::from(self.x) / sub, f32::from(self.y) / sub),
            pupil: f32::from(self.pupil) / 88.,
            upper: f32::from(self.body.upper) / cap,
            lower: f32::from(self.body.lower) / cap,
            formation: f32::from(self.body.formation) / 17.,
            opacity: f32::from(self.body.opacity) / 26.,
            strain: f32::from(self.body.strain) / 9.,
            death: f32::from(self.body.death) / 13.,
            fracture: f32::from(self.fracture) / 19.,
            ghost: f32::from(self.ghost) / 16.,
            drift: f32::from(self.drift) / 9.,
            membrane: f32::from(self.body.membrane) / 36.,
            age: f32::from(self.body.age) / 24.,
            internal: f32::from(self.internal) / 24.,
            depth: f32::from(self.depth) / 20.,
            reflection: f32::from(self.reflection) / 42.,
        }
    }
}

#[derive(Clone, Copy)]
struct Shape {
    top: f32,
    bottom: f32,
    phase: f32,
    skin: f32,
    iris: f32,
    crooked: f32,
    depth: f32,
    sin: f32,
    cos: f32,
    mirror: f32,
    murk: f32,
    pupil: Pupil,
}
impl Shape {
    fn get(seed: u64, kind: Archetype, art: &Art) -> Self {
        let mut rng = Rng(seed ^ 0xed0d_5e45);
        let main = kind == Archetype::Observer;
        let broken = matches!(kind, Archetype::Broken | Archetype::Hybrid);
        let angle = if main {
            -0.019
        } else {
            rng.between(-0.26, 0.26) * (1. + 0.45 * f32::from(broken))
        };
        let (sin, cos) = angle.sin_cos();
        let pupil = if main {
            Pupil::Round
        } else {
            Pupil::generate(&mut rng, art.horror, kind)
        };
        Self {
            top: if main {
                if art.profile == Profile::Abomination {
                    0.448
                } else {
                    0.433
                }
            } else {
                rng.between(0.326, 0.505)
            },
            bottom: if main {
                if art.profile == Profile::Abomination {
                    0.35
                } else {
                    0.313
                }
            } else {
                rng.between(0.235, 0.363)
            },
            phase: rng.between(0., TAU),
            skin: rng.between(0.85, 1.13),
            iris: if main {
                0.361
            } else {
                rng.between(0.386, 0.449)
            },
            crooked: (if main {
                if art.profile == Profile::Abomination {
                    0.047
                } else {
                    0.014
                }
            } else {
                0.034 + 0.076 * f32::from(broken)
            }) * art.horror,
            depth: if main { 0.94 } else { rng.between(0.64, 1.21) },
            sin,
            cos,
            mirror: if main || rng.chance(0.5) { 1. } else { -1. },
            murk: match kind {
                Archetype::Blind => 0.83,
                Archetype::Dead => 0.69,
                _ => rng.between(0.015, 0.18),
            },
            pupil,
        }
    }
    fn local(self, physical: Point) -> Point {
        let p = physical.rotate(-self.sin, self.cos);
        Point::new(self.mirror * p.x, p.y)
    }
    fn screen(self, local: Point) -> Point {
        Point::new(self.mirror * local.x, local.y).rotate(self.sin, self.cos)
    }
}

#[derive(Clone, Copy)]
struct Vessel {
    from: Point,
    to: Point,
    width: f32,
    strength: f32,
}
impl Vessel {
    fn signal(self, p: Point) -> f32 {
        let lo = Point::new(self.from.x.min(self.to.x), self.from.y.min(self.to.y));
        let hi = Point::new(self.from.x.max(self.to.x), self.from.y.max(self.to.y));
        let limit = self.width * 2.7;
        if p.x < lo.x - limit || p.x > hi.x + limit || p.y < lo.y - limit || p.y > hi.y + limit {
            return 0.;
        }
        let d = self.to - self.from;
        let v = p - self.from;
        let t = ((v.x * d.x + v.y * d.y) / (d.x * d.x + d.y * d.y).max(0.000_01)).clamp(0., 1.);
        let distance = v - d * t;
        (1. - distance.length() / limit).max(0.).powi(2) * self.strength
    }
}
fn branch(out: &mut Vec<Vessel>, a: Point, direction: Point, width: f32, depth: u8, rng: &mut Rng) {
    let middle = a + direction * 0.52 + Point::new(0., rng.between(-0.026, 0.026));
    let b = a + direction;
    out.push(Vessel {
        from: a,
        to: middle,
        width,
        strength: (0.48 + 17. * width).min(0.91),
    });
    out.push(Vessel {
        from: middle,
        to: b,
        width: width * 0.79,
        strength: (0.38 + 18. * width).min(0.83),
    });
    if depth > 0 {
        let spin = if rng.chance(0.5) { 0.68 } else { -0.68 };
        let a_dir = direction.rotate(spin, 0.73) * rng.between(0.31, 0.55);
        let b_dir = direction.rotate(-spin * 0.52, 0.91) * rng.between(0.29, 0.58);
        let a_seed = rng.next();
        let b_seed = rng.next();
        branch(
            out,
            middle,
            a_dir,
            width * 0.59,
            depth - 1,
            &mut Rng(a_seed),
        );
        branch(out, b, b_dir, width * 0.69, depth - 1, &mut Rng(b_seed));
    }
}
fn vascular(seed: u64, lod: u8, amplitude: f32) -> Vec<Vessel> {
    let mut vessels = Vec::with_capacity(144);
    for (side, hand) in [-1., 1.].into_iter().enumerate() {
        for i in 0..if lod >= 3 {
            5
        } else if lod > 1 {
            4
        } else {
            2
        } {
            let mut rng = Rng(hash(seed ^ 0x65c6_7c42 ^ ((side * 17 + i) as u64)));
            let y = rng.between(-0.26, 0.29);
            let length = rng.between(0.20, 0.40);
            branch(
                &mut vessels,
                Point::new(hand * rng.between(0.82, 0.98), y),
                Point::new(-hand * length, rng.between(-0.12, 0.12)),
                rng.between(0.011, 0.022) * amplitude,
                if i == 0 { lod.min(4) } else { lod.min(3) },
                &mut rng,
            );
        }
    }
    vessels
}

struct IrisMap {
    data: Vec<u16>,
    angular: usize,
    rings: usize,
    dark: Rgb,
    light: Rgb,
    accent: Rgb,
}
impl IrisMap {
    fn new(seed: u64, lod: u8, palette: Palette, kind: Archetype, profile: Profile) -> Self {
        let width = [80, 120, 192, 320, 512][usize::from(lod)];
        let rings = [24, 42, 68, 112, 160][usize::from(lod)];
        let mut rng = Rng(seed);
        let phase = rng.between(0., TAU);
        let tone = if palette != Palette::Natural {
            palette
        } else if profile == Profile::Abyss {
            Palette::Teal
        } else if kind == Archetype::Observer {
            match profile {
                Profile::Organism => Palette::Teal,
                Profile::Lurker | Profile::Minimal | Profile::Abomination => Palette::Ash,
                _ => Palette::Amber,
            }
        } else {
            [
                Palette::Amber,
                Palette::Amber,
                Palette::Teal,
                Palette::Ash,
                Palette::Violet,
            ][rng.index(5)]
        };
        let (dark, light, accent) = match tone {
            Palette::Amber | Palette::Natural => (
                Rgb(39., 27., 19.),
                Rgb(161., 122., 73.),
                Rgb(205., 182., 123.),
            ),
            Palette::Ash => (
                Rgb(32., 38., 37.),
                Rgb(147., 158., 135.),
                Rgb(222., 207., 163.),
            ),
            Palette::Teal => (
                Rgb(25., 43., 38.),
                Rgb(100., 139., 112.),
                Rgb(167., 174., 128.),
            ),
            Palette::Violet => (
                Rgb(43., 29., 37.),
                Rgb(130., 110., 112.),
                Rgb(184., 157., 141.),
            ),
        };
        let mut data = Vec::with_capacity(width * rings);
        for row in 0..rings {
            let r = row as f32 / (rings - 1) as f32;
            for col in 0..width {
                let a = col as f32 / width as f32 * TAU;
                let fibre = (field(seed, a.cos() * 39., a.sin() * 39.) - 0.5) * 0.32;
                let warp = a + 0.034 * (r * 7. + a * 6. + phase).sin() + 0.015 * (a * 17.).cos();
                let mut chord = 0.48
                    + 0.18 * (warp * 47. + 5. * r + phase).sin()
                    + 0.13 * (warp * 81. - 8.4 * r).sin()
                    + 0.16 * (warp * 29. + 4.2 * (r * 8.3 + phase).sin()).sin()
                    + fibre * (0.41 + 0.49 * r);
                // Octaves are added, never regenerated; new resolution reveals the same iris.
                if lod >= 2 {
                    chord += 0.11 * (warp * 103. - 13. * r + phase).sin()
                        + 0.08 * (warp * 67. + 0.9 * (r * 39. + phase).sin()).sin();
                }
                if lod >= 3 {
                    chord += 0.09 * (warp * 173. + r * 23.).sin()
                        + 0.055 * (warp * 211. - 19. * r).sin();
                }
                if lod >= 4 {
                    chord += 0.065 * (warp * 269. + r * 41. + phase).sin()
                        - 0.043 * (warp * 89. + r * 61.).sin().powi(12);
                }
                let rings = 0.49 * bell((r - 0.76 - 0.04 * (a * 7. + phase).cos()) / 0.135)
                    + 0.29 * bell((r - 0.52 - 0.076 * (a * 4.).sin()) / 0.075);
                let grooves = 0.25 * (a * 10. + r * 37.).sin().powi(8)
                    + 0.17 * (a * 37. + r * 49.).sin().powi(8);
                let fleck = if field(
                    seed ^ 391,
                    a.cos() * (11. + r * 68.),
                    a.sin() * (11. + r * 68.),
                ) > 0.90
                {
                    0.15
                } else {
                    0.
                };
                let thickness = (chord + 0.23 * rings - grooves + fleck).clamp(0., 1.);
                let rim = (rings * (0.45 + 0.64 * chord) - grooves * 0.34).clamp(0., 1.);
                data.push(((thickness * 255.) as u16) | (((rim * 255.) as u16) << 8));
            }
        }
        Self {
            data,
            angular: width,
            rings,
            dark,
            light,
            accent,
        }
    }
    fn sample(&self, angle: f32, radius: f32) -> (f32, f32) {
        let x = (angle / TAU).rem_euclid(1.) * self.angular as f32;
        let y = radius.clamp(0., 1.) * (self.rings - 1) as f32;
        let xa = x.floor() as usize % self.angular;
        let xb = (xa + 1) % self.angular;
        let ya = y.floor() as usize;
        let yb = (ya + 1).min(self.rings - 1);
        let decode = |at: usize| {
            let val = self.data[at];
            ((val & 255) as f32 / 255., (val >> 8) as f32 / 255.)
        };
        let a = decode(ya * self.angular + xa);
        let b = decode(ya * self.angular + xb);
        let c = decode(yb * self.angular + xa);
        let d = decode(yb * self.angular + xb);
        (
            mix(
                mix(a.0, b.0, x.fract()),
                mix(c.0, d.0, x.fract()),
                y.fract(),
            ),
            mix(
                mix(a.1, b.1, x.fract()),
                mix(c.1, d.1, x.fract()),
                y.fract(),
            ),
        )
    }
}

#[derive(Clone, Copy, Default)]
struct Sample {
    p: Point,
    top: f32,
    bottom: f32,
    seam: f32,
    arch: f32,
    light: f32,
    vein: f32,
    fibre: f32,
    grain: f32,
    lash: f32,
}
struct Style {
    lod: u8,
    colors: u32,
    ascii: bool,
    contrast: f32,
    anatomy: f32,
    hide: f32,
    tint: Rgb,
    profile: Profile,
    microdot: bool,
}

pub struct Anatomy {
    pub rect: Rect,
    pub center: Point,
    pub radius: f32,
    view: View,
    shape: Shape,
    style: Style,
    map: IrisMap,
    samples: Vec<Sample>,
    static_open: Vec<Cell>,
    dot_veins: Vec<u64>,
    pub cells: Vec<Cell>,
    last: Option<PoseKey>,
}

impl Anatomy {
    pub fn new(
        center: Point,
        radius: f32,
        view: View,
        seed: u64,
        kind: Archetype,
        art: &Art,
    ) -> Self {
        Self::with_shape(
            center,
            radius,
            view,
            seed,
            kind,
            art,
            Shape::get(seed, kind, art),
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub fn relayout(
        &self,
        center: Point,
        radius: f32,
        view: View,
        seed: u64,
        kind: Archetype,
        art: &Art,
        keep_shape: bool,
    ) -> Self {
        let shape = if keep_shape {
            self.shape
        } else {
            Shape::get(seed, kind, art)
        };
        Self::with_shape(center, radius, view, seed, kind, art, shape)
    }
    #[allow(clippy::too_many_arguments)]
    fn with_shape(
        center: Point,
        radius: f32,
        view: View,
        seed: u64,
        kind: Archetype,
        art: &Art,
        shape: Shape,
    ) -> Self {
        let requested = (i16::from(art.detail.level())
            + if art.anatomy < 0.75 {
                -1
            } else if art.anatomy >= 1.35 {
                1
            } else {
                0
            })
        .clamp(0, 4) as u8;
        let ld_limit = if art.profile == Profile::Minimal {
            1
        } else {
            4
        };
        let lod = requested.min(ld_limit).min(if radius < 11. {
            0
        } else if radius < 19. {
            1
        } else if radius < 31. {
            2
        } else {
            4
        });
        let colors = [12, 8, 6, 5, 4][usize::from(lod)];
        let style = Style {
            lod,
            colors,
            ascii: art.ascii,
            contrast: art.contrast,
            anatomy: art.anatomy,
            hide: match kind {
                Archetype::Hidden => 0.54,
                Archetype::FalseEye => 0.84,
                _ => 1.,
            } * match art.profile {
                Profile::Abyss => 0.77,
                Profile::Lurker => 0.73,
                Profile::Nightmare => 1.12,
                Profile::Organism => 1.08,
                Profile::Abomination => 1.14,
                _ => 1.,
            },
            tint: match seed % 4 {
                0 => Rgb(224., 215., 183.),
                1 => Rgb(229., 208., 183.),
                2 => Rgb(209., 224., 195.),
                _ => Rgb(230., 226., 207.),
            },
            profile: art.profile,
            microdot: art.microdot(),
        };
        let rect = Rect::around(
            center,
            radius * 1.28,
            radius * view.aspect * (0.89 + shape.sin.abs()),
            view,
        );
        let map = IrisMap::new(seed, lod, art.palette, kind, art.profile);
        let mut a = Self {
            rect,
            center,
            radius,
            view,
            shape,
            style,
            map,
            samples: vec![Sample::default(); rect.len()],
            static_open: vec![Cell::EMPTY; rect.len()],
            dot_veins: if art.microdot()
                && (kind == Archetype::Observer || (radius >= 22. && art.detail.level() >= 3))
            {
                vec![0; rect.len()]
            } else {
                Vec::new()
            },
            cells: vec![Cell::EMPTY; rect.len()],
            last: None,
        };
        a.build(seed);
        a
    }

    fn build(&mut self, seed: u64) {
        let vessels = vascular(seed, self.style.lod, self.style.anatomy);
        let eye = self.shape;
        let mut rng = Rng(seed ^ 0x4f81_a9b7);
        let count = 38;
        let lashes: Vec<Point> = (0..count)
            .map(|i| {
                Point::new(
                    -0.90 + (i as f32 / (count - 1) as f32) * 1.8 + rng.between(-0.015, 0.015),
                    rng.between(0.046, 0.159),
                )
            })
            .collect();
        let pose = Pose::default();
        let view = self.view;
        let stride = self.rect.width();
        for y in self.rect.y0..self.rect.y1 {
            for x in self.rect.x0..self.rect.x1 {
                let index = (y - self.rect.y0) * stride + x - self.rect.x0;
                let local = eye.local(Point::new(
                    (x as f32 - self.center.x) / self.radius,
                    (y as f32 - self.center.y) / (self.radius * view.aspect),
                ));
                if local.x.abs() >= 1.18 || local.y.abs() >= 0.89 {
                    continue;
                }
                let arch = (1. - (local.x * 0.988).powi(2)).max(0.).powf(0.72);
                let axis = -0.052 * local.x
                    + 0.019 * (local.x * 6.4 + eye.phase).sin()
                    + eye.crooked * (local.x * 11. - eye.phase).sin() * arch;
                let asym = 1. + 0.10 * local.x + eye.crooked * (local.x * 12.).sin();
                let top = axis - arch * eye.top * asym;
                let bottom = axis
                    + arch * eye.bottom * (1. - 0.18 * local.x)
                    + eye.crooked * (local.x * 6.2 + eye.phase).cos() * arch * 0.7;
                let z = (1. - (local.x * 0.86).powi(2) - (local.y * 1.48).powi(2))
                    .max(0.)
                    .sqrt();
                let light = (0.78 * z - 0.37 * local.x * eye.mirror - 0.52 * local.y).clamp(0., 1.);
                let vein = vessels.iter().map(|v| v.signal(local)).sum::<f32>().min(1.);
                let grain = field(seed, local.x * 41., local.y * 41.) - 0.5;
                let grain =
                    grain + 0.4 * (field(seed ^ 0x77, local.x * 113., local.y * 113.) - 0.5);
                let fibre = Self::fibre(local, self.style.lod);
                let mut lash = 0.;
                let eyebrow = top - local.y;
                if eyebrow > 0.012 && eyebrow < 0.153 {
                    for root in &lashes {
                        let t = eyebrow / root.y;
                        if t > 1. {
                            continue;
                        }
                        let line = root.x + root.x * 0.071 * t * t;
                        lash = f32::max(
                            lash,
                            bell((local.x - line) / (0.007 + 0.21 / self.radius)) * (1. - 0.54 * t),
                        );
                    }
                }
                let spot = Sample {
                    p: local,
                    top,
                    bottom,
                    seam: axis + arch * (0.146 + 0.025 * (local.x * 5.).sin()),
                    arch,
                    light,
                    vein,
                    fibre,
                    grain,
                    lash,
                };
                self.samples[index] = spot;
                if self.style.microdot && self.dot_veins.is_empty() {
                    self.static_open[index] = microdot::distant(x, y, self.body(spot, pose));
                } else if self.style.microdot {
                    let mut dots = [Cell::EMPTY; 8];
                    let mut packed_veins = 0u64;
                    for (i, dot) in dots.iter_mut().enumerate() {
                        let mut probe = self.subsample(spot, i, 0.);
                        if !self.dot_veins.is_empty() {
                            probe.vein = vessels
                                .iter()
                                .map(|v| v.signal(probe.p))
                                .sum::<f32>()
                                .min(1.);
                            packed_veins |= ((probe.vein * 255.).round() as u64) << (i * 8);
                        } else {
                            probe.vein = spot.vein;
                        }
                        *dot = self.body(probe, pose);
                    }
                    if !self.dot_veins.is_empty() {
                        self.dot_veins[index] = packed_veins;
                    }
                    self.static_open[index] = microdot::pack(x, y, dots);
                } else {
                    self.static_open[index] = self.body(spot, pose);
                }
            }
        }
    }

    fn fibre(p: Point, lod: u8) -> f32 {
        let mut f = (31. * p.x + 22. * p.y + 4. * (p.x * 7. - p.y * 12.).sin()).sin();
        if lod >= 2 {
            f += 0.27 * (p.x * 73. - p.y * 47. + 3. * (p.y * 17.).sin()).sin();
        }
        if lod >= 3 {
            f += 0.16 * (p.x * 141. + p.y * 101. + 2. * (p.x * 13.).sin()).sin();
        }
        f
    }
    fn subsample(&self, mut s: Sample, i: usize, vein: f32) -> Sample {
        let (dx, dy) = microdot::offset(i);
        s.p += self.shape.local(Point::new(
            dx / self.radius,
            dy / (self.radius * self.view.aspect),
        ));
        let p = s.p;
        let eye = self.shape;
        if p.x.abs() >= 1.18 || p.y.abs() >= 0.89 {
            return Sample::default();
        }
        let arch = (1. - (p.x * 0.988).powi(2)).max(0.).powf(0.72);
        let axis = -0.052 * p.x
            + 0.019 * (p.x * 6.4 + eye.phase).sin()
            + eye.crooked * (p.x * 11. - eye.phase).sin() * arch;
        let asym = 1. + 0.10 * p.x + eye.crooked * (p.x * 12.).sin();
        s.top = axis - arch * eye.top * asym;
        s.bottom = axis
            + arch * eye.bottom * (1. - 0.18 * p.x)
            + eye.crooked * (p.x * 6.2 + eye.phase).cos() * arch * 0.7;
        s.seam = axis + arch * (0.146 + 0.025 * (p.x * 5.).sin());
        s.arch = arch;
        let z = (1. - (p.x * 0.86).powi(2) - (p.y * 1.48).powi(2))
            .max(0.)
            .sqrt();
        s.light = (0.78 * z - 0.37 * p.x * eye.mirror - 0.52 * p.y).clamp(0., 1.);
        s.fibre = Self::fibre(p, self.style.lod);
        s.grain += 0.19 * (p.x * 211. + p.y * 173. + eye.phase).sin();
        s.vein = vein;
        s
    }

    fn fast_subsample(&self, s: Sample, neighbor: Sample, i: usize, vein: f32) -> Sample {
        let (dx, dy) = microdot::offset(i);
        let mut q = s;
        q.p += self.shape.local(Point::new(
            dx / self.radius,
            dy / (self.radius * self.view.aspect),
        ));
        // Interpolate the cached static geometry. This is linear over a quarter cell;
        // exact subcell samples (including veins) are calculated once at construction.
        let t = dx.abs();
        if neighbor.arch > 0. {
            q.top = mix(s.top, neighbor.top, t);
            q.bottom = mix(s.bottom, neighbor.bottom, t);
            q.seam = mix(s.seam, neighbor.seam, t);
            q.arch = mix(s.arch, neighbor.arch, t);
            q.light = mix(s.light, neighbor.light, t);
            q.fibre = mix(s.fibre, neighbor.fibre, t);
        }
        q.vein = vein;
        q
    }

    pub fn gaze_from(&self, point: Point) -> Point {
        let p = self.shape.local(Point::new(
            (point.x - self.center.x) / self.radius,
            (point.y - self.center.y) / (self.radius * self.view.aspect),
        ));
        Point::new(
            0.43 * (p.x * 1.54).tanh(),
            0.209 * (p.y * 1.86).tanh() - 0.018,
        )
    }
    pub fn iris_center(&self, p: Point) -> Point {
        let local = self.shape.screen(p);
        self.center
            + Point::new(
                local.x * self.radius,
                local.y * self.radius * self.view.aspect,
            )
    }

    fn lids(&self, s: Sample, p: Pose) -> (f32, f32) {
        let mut top = mix(s.top, s.seam, p.upper);
        let mut bottom = mix(s.bottom, s.seam, p.lower);
        if p.strain != 0. {
            let pull = p.strain * s.arch;
            top -= pull * bell((s.p.x - 0.39) / 0.45) * 0.062;
            bottom += pull * bell((s.p.x + 0.30) / 0.54) * 0.037;
        }
        (s.p.y - top, bottom - s.p.y)
    }

    fn body(&self, s: Sample, p: Pose) -> Cell {
        if s.arch <= 0. && (s.p.x == 0. || s.p.x.abs() >= 1.18) {
            return Cell::EMPTY;
        }
        let (dt, db) = self.lids(s, p);
        let depth = dt.min(db);
        let lod = self.style.lod;
        let quant = self.style.colors;
        let contour = (0.29 / (self.radius * self.view.aspect)).min(0.11);
        let sclera = depth > contour && p.formation >= 0.72;
        let brightness = p.opacity * self.style.hide * (0.74 + 0.26 * self.style.contrast);
        if brightness <= 0.025 {
            return Cell::EMPTY;
        }
        if sclera {
            let occlusion = (0.19 + 0.81 * smooth(-0.006, 0.159 * self.shape.depth, dt))
                * (0.58 + 0.42 * smooth(0., 0.10, db));
            let edge = smooth(0.43, 1., s.p.x.abs());
            let tear = (1. - smooth(-0.99, -0.76, s.p.x)) * (1. - (s.p.y * 3.2).abs()).max(0.);
            let damp = bell((db - 0.022) / (0.021 + contour * 0.38)) * (0.21 + 0.76 * s.light);
            let tissue_motion = if p.internal > 0.12 {
                bell((s.p.x - 0.35 * p.drift.sin()) / 0.22)
                    * bell((s.p.y + 0.11 * p.drift.cos()) / 0.06)
                    * p.internal
                    * 0.23
            } else {
                0.
            };
            let fibrous = if lod >= 3 {
                0.035 * (s.p.x * 143. + s.p.y * 87. + 4. * (s.p.x * 13.).sin()).sin()
            } else {
                0.
            };
            let marrow = 0.119 * s.fibre + 0.17 * s.grain + fibrous - tissue_motion - 0.09 * p.age;
            let light = ((0.20 + 0.97 * s.light + marrow * self.style.anatomy) * occlusion
                - 0.21 * edge
                - 0.51 * s.vein
                + 0.18 * damp)
                .clamp(0.06, 1.);
            let murk = (self.shape.murk + p.death * 0.68).min(0.94);
            let blood = Rgb(108., 48., 43.);
            let mut tone = Rgb(19., 19., 21.)
                .blend(self.style.tint, light)
                .blend(
                    blood,
                    (s.vein * 0.79 + tear * 0.38 + p.age * 0.08).min(0.78) * (1. - 0.59 * murk),
                )
                .blend(Rgb(142., 152., 145.), murk * 0.37)
                .blend(Rgb(240., 235., 206.), damp * 0.34);
            if p.membrane > 0.02 {
                let diagonal = s.p.x * 0.57 + s.p.y - mix(-0.38, 0.22, p.membrane);
                let veil = p.membrane * (1. - smooth(0.018, 0.14, diagonal.abs()));
                let rim = bell(diagonal / 0.025) * p.membrane;
                tone = tone
                    .blend(Rgb(126., 96., 87.), veil * 0.68)
                    .blend(Rgb(188., 160., 133.), rim * 0.53);
            }
            let density_value =
                0.16 + 0.70 * light + 0.075 * s.grain + 0.038 * s.fibre + 0.15 * damp;
            let glyph = if self.style.microdot {
                '·'
            } else if damp > 0.76 && s.grain > -0.12 {
                '='
            } else if s.vein > 0.43 && lod >= 1 {
                stroke(1., 0.64 * s.fibre, self.style.ascii)
            } else {
                density(density_value, 1)
            };
            return Cell::new(glyph, tone.scale(brightness), quant);
        }

        let upper = dt < db;
        let distance = -depth;
        let socket = bell((s.p.x.abs() - 0.71) * 1.08) * bell((s.p.y + 0.038) / 0.56);
        let fold_width = (0.044 + contour * 0.30) * self.shape.skin;
        let ridge = (if upper { 0.095 } else { 0.057 }) * s.arch
            + 0.012 * s.fibre
            + p.upper * s.arch * if upper { 0.074 } else { 0.040 };
        let edge = bell(distance / (0.018 + contour * 1.03));
        let crease = bell((distance - ridge) / fold_width);
        let second = bell((distance - ridge * 1.65 - 0.066 * s.arch) / (fold_width * 0.64));
        let fissure = bell((distance - ridge - 0.031) / (0.024 + contour * 0.19));
        let fine = if lod >= 2 {
            bell((distance - ridge * 2.2 - 0.08 * s.arch) / (fold_width * 0.42)) * 0.095
                + (0.5 + 0.5 * (s.p.x * 117. + distance * 43.).sin()) * crease * 0.068
        } else {
            0.
        };
        let folds =
            (0.66 * edge + 0.29 * crease + 0.15 * second + fine - 0.19 * fissure).max(0.) * s.arch;
        let birth = smooth(0.16, 0.76, p.formation);
        let tether = smooth(0.48, 0.87, s.p.x.abs())
            * bell((distance - 0.146) / 0.077)
            * s.fibre.max(0.).powi(3)
            * (0.12 + p.strain.abs() * 0.12);
        let outer = if self.style.profile == Profile::Abomination {
            let ridge = 0.23 + 0.054 * (s.p.x * 13. + self.shape.phase).sin();
            bell((distance - ridge) / 0.087) * s.arch * (0.025 + 0.11 * s.fibre.max(0.))
                + bell((distance - ridge - 0.103) / 0.062)
                    * s.arch
                    * (0.03 + 0.082 * s.grain.max(0.))
        } else {
            0.
        };
        let lid_value = ((folds + outer) * birth
            + socket * (1. - birth) * (0.22 + 0.087 * s.fibre)
            + tether * self.style.anatomy * birth
            + s.grain * 0.074)
            .max(0.);
        if lid_value < 0.081 && s.lash * birth < 0.50 {
            return Cell::EMPTY;
        }
        let rim = edge * s.arch * birth;
        let shade = (18. + 159. * lid_value + 29. * rim) * (0.63 + 0.37 * s.light);
        let graphite = if self.style.profile == Profile::Abyss {
            Rgb(0.76, 0.94, 1.)
        } else {
            Rgb(1., 0.89, 0.83)
        };
        let slope = if upper { 0.94 * s.p.x } else { -0.84 * s.p.x };
        let d = self.shape.screen(Point::new(1., slope));
        let glyph = if self.style.microdot {
            '·'
        } else if s.lash * birth > 0.52 && distance > 0.021 && upper && lid_value < 0.3 {
            stroke(s.p.x * 0.46 + 0.16, -1., self.style.ascii)
        } else if rim > 0.52 && lid_value > 0.27 {
            stroke(d.x, d.y, self.style.ascii)
        } else {
            density(lid_value * 0.91 + 0.053 * s.fibre, 0)
        };
        Cell::new(glyph, graphite.scale(shade * brightness), quant)
    }

    fn lens(
        &self,
        s: Sample,
        p: Pose,
        projection: Point,
        radius: f32,
        ghost: bool,
    ) -> Option<Cell> {
        if p.formation < 0.74 || p.opacity < 0.025 {
            return None;
        }
        let z = s.p - projection;
        let local = Point::new(
            z.x / (radius * (1. - projection.x.abs() * 0.31)),
            z.y / radius,
        );
        let r2 = local.x * local.x + local.y * local.y;
        if r2 > 1.095 {
            return None;
        }
        let (dt, db) = self.lids(s, p);
        if dt.min(db) <= 0.014 {
            return None;
        }
        let r = r2.sqrt();
        let a = local.y.atan2(local.x);
        let irregularity = 0.014 * (a * 11. + self.shape.phase).sin() + 0.011 * (a * 29.).sin();
        if r > 1. + irregularity {
            return None;
        }
        let lid_shadow = 0.29 + 0.71 * smooth(0.002, 0.153, dt);
        let edge = smooth(0.80, 1.025, r);
        let open = p.pupil.clamp(0.37, 0.83);
        let flow = if r > open {
            ((r - open) / (1. - open)) * 0.45 + 0.55
        } else {
            r
        };
        let (fiber, rings) = self.map.sample(a + 0.014 * p.pupil * (a * 4.).sin(), flow);
        let profile = if ghost {
            Pupil::Organic
        } else {
            self.shape.pupil
        };
        let pupil_d = profile.distance(local, r, a, open, p.drift)
            * (1.
                + if self.style.profile == Profile::Abomination {
                    0.045 * (a * 3. + self.shape.phase).sin()
                        + 0.023 * (a * 11. - self.shape.phase).cos()
                } else {
                    0.
                });
        let split = if p.fracture > 0. {
            mix(
                pupil_d,
                Pupil::Many.distance(local, r, a, open, p.drift),
                p.fracture,
            )
        } else {
            pupil_d
        };
        let soft = (0.042 + 0.24 / (self.radius * self.view.aspect)).min(0.13);
        let dark = 1. - smooth(open - soft, open + soft, split);
        let cusp = bell((split - open - 0.113) / 0.128) * (1. - edge * 0.63);
        let furrow = (0.88 * smooth(0.18, 0.80, fiber) + 0.29 * rings).clamp(0., 1.);
        let pigment = if ghost {
            Rgb(96., 132., 133.)
        } else {
            self.map.light
        };
        let lit = self
            .map
            .dark
            .blend(pigment, furrow)
            .blend(self.map.accent, (0.29 * cusp + 0.23 * rings) * lid_shadow);
        let v = (0.48 + 0.71 * s.light) * lid_shadow * (1. - 0.62 * edge);
        let milk = (self.shape.murk + p.death * 0.71).min(0.97);
        let mut body = Rgb::gray(10.)
            .blend(lit, v)
            .blend(Rgb(7., 7., 9.), dark * (0.98 - 0.78 * milk))
            .blend(Rgb(162., 177., 163.), milk * (0.20 + 0.43 * s.light));
        // Nested, nonconcentric internal tissue: an independently fixed parasite under the iris.
        let nesting = p
            .internal
            .max(if self.style.profile == Profile::Abomination {
                0.05
            } else {
                0.
            });
        if nesting > 0.025 && dark > 0.2 {
            let origin = Point::new(-0.12 + 0.11 * p.drift.sin(), 0.05 - 0.10 * projection.y);
            let q = Point::new((local.x - origin.x) / 0.24, (local.y - origin.y) / 0.135);
            let er = q.length();
            let iris = bell((er - 0.53) / 0.22)
                * (0.48 + 0.52 * (q.y.atan2(q.x) * 15. + p.drift).sin().abs());
            let rim = bell((er - 0.94) / 0.14);
            let pupil = 1. - smooth(0.24, 0.37, er);
            body = body
                .blend(
                    Rgb(127., 121., 93.),
                    nesting * (iris * 0.64 + rim * 0.63).min(1.) * dark,
                )
                .blend(Rgb(8., 8., 10.), nesting * pupil)
                .blend(
                    Rgb(174., 177., 159.),
                    nesting * bell((q.x + 0.19) / 0.14) * bell((q.y + 0.22) / 0.18) * 0.51,
                );
        }
        if p.depth > 0.025 && dark > 0.1 {
            let tunnels = (1. - smooth(0.1, 0.8, r))
                * (0.5 + 0.5 * (r * 78. - a * 2. + p.drift * 0.7).sin()).powi(4);
            body = body.blend(Rgb(104., 94., 77.), p.depth * tunnels * dark * 0.52);
        }
        let membrane = p.membrane
            * (1.
                - smooth(
                    0.,
                    0.15,
                    (s.p.x * 0.57 + s.p.y - mix(-0.38, 0.22, p.membrane)).abs(),
                ));
        if membrane > 0.01 {
            body = body.blend(Rgb(146., 120., 107.), membrane * 0.76);
        }
        let shift = Point::new(
            0.35 * projection.x + self.shape.sin * 0.11,
            0.48 * projection.y + p.reflection * 0.22,
        );
        let q = local + shift;
        let glare_width = 0.048 + self.radius.recip() * 1.35;
        let cat = if profile == Pupil::Bar { 0.46 } else { 0.327 };
        let light_a = bell((q.x + 0.30) / (glare_width * (1. - projection.x.abs() * 0.61)))
            * bell((q.y + cat + 0.11 * q.x) / (glare_width * 1.40));
        let light_b =
            bell((q.x - 0.23) / (glare_width * 0.66)) * bell((q.y + cat - 0.053) / glare_width);
        let tear_arc = bell((Point::new(q.x * 0.92, q.y).length() - 0.79) / 0.067)
            * smooth(0.22, 0.70, q.y)
            * smooth(0.008, 0.076, db);
        let reflect =
            ((1.48 * light_a + 0.86 * light_b + 0.34 * tear_arc) * lid_shadow * (1. - milk * 0.36))
                .clamp(0., 1.);
        let br = p.opacity
            * self.style.hide
            * self.style.contrast
            * if ghost { p.ghost * 0.71 } else { 1. };
        let hue = body.blend(Rgb(252., 246., 229.), reflect).scale(br);
        let glyph = if self.style.microdot {
            '·'
        } else if reflect > 0.60 {
            '@'
        } else if reflect > 0.30 {
            '*'
        } else if dark > 0.86 && milk < 0.5 {
            if s.grain > 0.04 { '%' } else { '@' }
        } else if r < 0.94 && dark < 0.32 && fiber > 0.66 && self.style.lod > 0 {
            let t = self.shape.screen(local);
            stroke(t.x, t.y, self.style.ascii)
        } else {
            density(
                0.27 + 0.59 * furrow + 0.12 * cusp - 0.19 * dark - 0.16 * edge + 0.22 * milk,
                2,
            )
        };
        Some(Cell::new(glyph, hue, self.style.colors))
    }

    fn iris_rect(&self, p: Pose) -> Rect {
        let at = self.iris_center(p.gaze);
        let radius = self.shape.iris * self.radius * 1.14;
        let current = Rect::around(at, radius, radius * self.view.aspect, self.view);
        if p.ghost <= 0. {
            current
        } else {
            current.union(Rect::around(
                self.iris_center(Self::ghost_at(p)),
                radius,
                radius * self.view.aspect,
                self.view,
            ))
        }
    }
    fn internal_rect(&self, p: Pose) -> Option<Rect> {
        (p.internal > 0.12).then(|| {
            Rect::around(
                self.iris_center(Point::new(0.35 * p.drift.sin(), -0.11 * p.drift.cos())),
                self.radius * 0.85,
                self.radius * self.view.aspect * 0.24,
                self.view,
            )
        })
    }
    fn ghost_at(p: Pose) -> Point {
        Point::new(
            -0.21 - p.gaze.x * 0.50,
            -p.gaze.y * 0.49 + 0.068 * p.drift.cos(),
        )
    }

    pub fn shade(&mut self, pose: Pose, renderer: &mut Renderer) {
        let lod = self.style.lod;
        let dynamic = matches!(self.shape.pupil, Pupil::Fork | Pupil::Many);
        let next = PoseKey::new(pose, lod, dynamic);
        if self.last == Some(next) {
            return;
        }
        let pose = next.decode(lod);
        let dirty = match self.last {
            Some(old) if old.body == next.body => {
                let old_pose = old.decode(lod);
                let mut rect = self.iris_rect(old_pose).union(self.iris_rect(pose));
                if let Some(r) = self.internal_rect(old_pose) {
                    rect = rect.union(r);
                }
                if let Some(r) = self.internal_rect(pose) {
                    rect = rect.union(r);
                }
                rect.intersection(self.rect)
            }
            _ => self.rect,
        };
        self.last = Some(next);
        if dirty.len() == 0 {
            return;
        }
        let stride = self.rect.width();
        let radius = self.shape.iris;
        let static_body =
            next.body == PoseKey::new(Pose::default(), lod, false).body && next.internal < 3;
        let iris_bounds = self.iris_rect(pose).intersection(self.rect);
        for y in dirty.y0..dirty.y1 {
            for x in dirty.x0..dirty.x1 {
                let i = (y - self.rect.y0) * stride + x - self.rect.x0;
                let s = self.samples[i];
                if s.p == Point::ZERO && s.arch == 0. {
                    self.cells[i] = Cell::EMPTY;
                    continue;
                }
                let inside_iris = x >= iris_bounds.x0
                    && x < iris_bounds.x1
                    && y >= iris_bounds.y0
                    && y < iris_bounds.y1;
                if self.style.microdot {
                    if static_body && !inside_iris {
                        self.cells[i] = self.static_open[i];
                        continue;
                    }
                    // Tiny, distant eyes don't need eight expensive optical evaluations.
                    if self.dot_veins.is_empty() {
                        let color = if inside_iris {
                            self.lens(s, pose, pose.gaze, radius, false)
                                .unwrap_or_else(|| self.body(s, pose))
                        } else {
                            self.body(s, pose)
                        };
                        self.cells[i] = microdot::distant(x, y, color);
                        continue;
                    }
                    let mut dots = [Cell::EMPTY; 8];
                    let packed = self.dot_veins.get(i).copied().unwrap_or_default();
                    let (dt, db) = self.lids(s, pose);
                    let clear_interior = dt.min(db) > 0.14 && !inside_iris && next.internal < 3;
                    if clear_interior && packed == 0 {
                        self.cells[i] = microdot::pack(x, y, [self.body(s, pose); 8]);
                        continue;
                    }
                    if !inside_iris && dt.min(db) < -0.30 && s.lash < 0.4 && s.arch > 0. {
                        self.cells[i] = Cell::EMPTY;
                        continue;
                    }
                    let left = if x > self.rect.x0 {
                        self.samples[i - 1]
                    } else {
                        s
                    };
                    let right = if x + 1 < self.rect.x1 {
                        self.samples[i + 1]
                    } else {
                        s
                    };
                    for (j, dot) in dots.iter_mut().enumerate() {
                        let probe = self.fast_subsample(
                            s,
                            if j % 2 == 0 { left } else { right },
                            j,
                            ((packed >> (j * 8)) & 255) as f32 / 255.,
                        );
                        if inside_iris {
                            if let Some(front) = self.lens(probe, pose, pose.gaze, radius, false) {
                                *dot = front;
                                continue;
                            }
                            if pose.ghost > 0.12
                                && let Some(layer) = self.lens(
                                    probe,
                                    pose,
                                    Self::ghost_at(pose),
                                    radius * 0.92,
                                    true,
                                )
                                && layer != Cell::EMPTY
                            {
                                *dot = layer;
                                continue;
                            }
                        }
                        *dot = self.body(probe, pose);
                    }
                    self.cells[i] = microdot::pack(x, y, dots);
                } else {
                    let mut color = if static_body {
                        self.static_open[i]
                    } else {
                        self.body(s, pose)
                    };
                    if pose.ghost > 0.12
                        && let Some(layer) =
                            self.lens(s, pose, Self::ghost_at(pose), radius * 0.92, true)
                        && layer != Cell::EMPTY
                    {
                        color = layer;
                    }
                    if let Some(front) = self.lens(s, pose, pose.gaze, radius, false) {
                        color = front;
                    }
                    self.cells[i] = color;
                }
            }
        }
        renderer.invalidate(dirty);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slit_axes_and_compound_pupils_differ() {
        let x = Point::new(0.6, 0.);
        let y = Point::new(0., 0.6);
        let value = |kind: Pupil, p: Point| kind.distance(p, p.length(), 0., 0.68, 0.);
        assert!(value(Pupil::Slit, x) > 1.);
        assert!(value(Pupil::Slit, y) < 0.68);
        assert!(value(Pupil::Bar, x) < 0.68);
        assert!(value(Pupil::Bar, y) > 1.);
        assert!(value(Pupil::Many, Point::new(0.35, 0.10)) < value(Pupil::Many, Point::ZERO));
    }
    #[test]
    fn veins_are_stable_and_branched() {
        let a = vascular(42, 2, 1.);
        let b = vascular(42, 2, 1.);
        assert!(a.len() > 40);
        assert_eq!(a[7].to, b[7].to);
        assert!(a.iter().any(|v| v.from == a[1].to));
    }
}
