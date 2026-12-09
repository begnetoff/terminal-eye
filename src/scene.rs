use crate::{
    anatomy::{Anatomy, Pose},
    behavior::{Brain, Life, Mood, Mouse, Target},
    config::{Archetype, Art, EventKind, Profile},
    director::{Director, Phase},
    events::{Active, Events},
    geom::{Point, Rect, Rng, View, bell, mix, smooth},
    render::{FrameStats, Renderer},
    tissue::Tissue,
};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Resident,
    Behind,
    Infection,
    Wrong,
    Awake,
    Witness,
    Nest,
    Arrival,
    Departure,
    Far,
    FarResident,
}
impl Role {
    fn front(self) -> bool {
        matches!(self, Self::Infection | Self::Wrong)
    }
}
struct Eye {
    id: u16,
    seed: u64,
    relative: Point,
    scale: f32,
    anatomy: Anatomy,
    brain: Brain,
    life: Life,
    role: Role,
    order: usize,
    mutation: f32,
    render_due: f32,
    logic_due: f32,
    logic_at: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pulse {
    Blink,
    Event(EventKind),
    Migration(u64),
}
impl Pulse {
    pub fn is_event(self) -> bool {
        !matches!(self, Self::Blink)
    }
    pub fn migrates(self) -> bool {
        matches!(self, Self::Migration(_) | Self::Event(EventKind::Migration))
    }
}

pub struct Scene {
    pub view: View,
    pub art: Art,
    pub mouse: Mouse,
    renderer: Renderer,
    tissue: Tissue,
    eyes: Vec<Eye>,
    centers: Vec<(u16, Point)>,
    pub events: Events,
    director: Director,
    seed: u64,
    rng: Rng,
    next_id: u16,
    spawn_at: f32,
    pub outgoing: Option<Pulse>,
    pub remote: Option<Point>,
    pub peers: usize,
    overlay_active: bool,
    pub timings: Option<[f64; 4]>,
}

impl Scene {
    pub fn new(
        view: View,
        art: Art,
        seed: u64,
        synced: bool,
        archetype: Option<Archetype>,
    ) -> Self {
        let mut rng = Rng(seed);
        let events = Events::new(0., art.events, &mut rng);
        let director = Director::new(&mut rng);
        let tissue = Tissue::new(view, seed, &art);
        let mut scene = Self {
            view,
            art,
            mouse: Mouse::default(),
            renderer: Renderer::new(view, synced),
            tissue,
            eyes: Vec::with_capacity(36),
            centers: Vec::with_capacity(36),
            events,
            director,
            seed,
            rng,
            next_id: 1,
            spawn_at: 7.8,
            outgoing: None,
            remote: None,
            peers: 0,
            overlay_active: false,
            timings: None,
        };
        let radius = Self::main_size(view, &scene.art);
        scene.add(
            Archetype::Observer,
            view.center(),
            radius,
            0.,
            true,
            Role::Resident,
            0,
        );
        if scene.art.profile == Profile::Abomination {
            scene.spawn_at = 20f32.min(1. + scene.art.spawn * 0.8);
            scene.add(
                Archetype::Hidden,
                Point::new(view.cols as f32 * 0.15, view.rows as f32 * 0.19),
                radius * 0.22,
                0.,
                true,
                Role::FarResident,
                0,
            );
        }
        if let Some(kind) = archetype.filter(|k| *k != Archetype::Observer) {
            let v = scene.view;
            let center = Point::new(v.cols as f32 * 0.77, v.rows as f32 * 0.22);
            scene.add(kind, center, radius * 0.58, 0., true, Role::Resident, 0);
            scene.spawn_at = 30.;
        }
        scene
    }
    fn main_size(view: View, art: &Art) -> f32 {
        // A fraction of the physical content rectangle, independent of LOD/cell size.
        let scale = 0.343;
        let composition = match art.profile {
            Profile::Abyss => 1.19,
            Profile::Colony => 0.85,
            Profile::Lurker => 1.08,
            Profile::Abomination => 1.10,
            _ => 1.,
        };
        let radius =
            (view.cols as f32 * scale * composition).min(view.rows as f32 * 0.37 / view.aspect);
        radius.max(3.)
    }
    fn relative(view: View, at: Point) -> Point {
        Point::new(at.x / view.cols as f32, at.y / view.rows as f32)
    }
    fn layer_art(art: &Art, role: Role) -> Art {
        let mut layer = art.clone();
        // A gigantic but dim peripheral socket is not a second full-resolution observer.
        // Preserve the silhouette, glyph family and color; reduce costly invisible octaves.
        if role == Role::Behind && art.microdot() && art.detail.level() > 2 {
            layer.detail = crate::config::Detail::High;
        }
        layer
    }
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        kind: Archetype,
        at: Point,
        radius: f32,
        time: f32,
        mature: bool,
        role: Role,
        order: usize,
    ) {
        if self.eyes.len() >= 35 {
            return;
        }
        let seed = self.rng.next();
        self.add_seeded(kind, at, radius, time, mature, role, order, seed);
    }
    #[allow(clippy::too_many_arguments)]
    fn add_seeded(
        &mut self,
        kind: Archetype,
        at: Point,
        radius: f32,
        time: f32,
        mature: bool,
        role: Role,
        order: usize,
        seed: u64,
    ) {
        if self.eyes.len() >= 35 {
            return;
        }

        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(2);
        let brain = Brain::new(kind, seed, time, self.art.horror);
        let relative = Self::relative(self.view, at);
        let scale = radius / Self::main_size(self.view, &self.art);
        let anatomy = Anatomy::new(
            at,
            radius,
            self.view,
            seed,
            kind,
            &Self::layer_art(&self.art, role),
        );
        let mut life = Life::new(kind, time, &mut self.rng, mature);
        if role == Role::FarResident {
            life.lifetime = 420.;
        }
        self.renderer.invalidate(anatomy.rect);
        self.eyes.push(Eye {
            id,
            seed,
            relative,
            scale,
            anatomy,
            brain,
            life,
            role,
            order,
            mutation: 0.,
            render_due: 0.,
            logic_due: time,
            logic_at: time,
        });
    }

    pub fn update_layout(&mut self, view: View, art: Art) {
        let old = self.view;
        let keep_shape = self.art.profile == art.profile;
        let rescale = |p: Point| {
            Point::new(
                p.x * view.cols as f32 / old.cols as f32,
                p.y * view.rows as f32 / old.rows as f32,
            )
        };
        self.mouse.position = self.mouse.position.map(rescale);
        self.mouse.velocity = rescale(self.mouse.velocity);
        self.remote = self.remote.map(rescale);
        self.view = view;
        self.art = art;
        self.renderer.resize(view);
        self.tissue = Tissue::new(view, self.seed, &self.art);
        let radius = Self::main_size(view, &self.art);
        let art = &self.art;
        for eye in &mut self.eyes {
            eye.brain.target = match eye.brain.target {
                Target::Point(p) => Target::Point(rescale(p)),
                Target::Outward(p) => Target::Outward(rescale(p)),
                other => other,
            };
            eye.render_due = 0.;
            let p = if eye.id == 1 {
                view.center()
            } else {
                Point::new(
                    eye.relative.x * view.cols as f32,
                    eye.relative.y * view.rows as f32,
                )
            };
            eye.anatomy = eye.anatomy.relayout(
                p,
                (radius * eye.scale).max(3.),
                view,
                eye.seed,
                eye.brain.kind,
                &Self::layer_art(art, eye.role),
                keep_shape,
            );
        }
    }
    pub fn set_horror(&mut self, horror: f32) {
        self.art.horror = horror;
        for e in &mut self.eyes {
            e.brain.temper.anomalous = (0.61 + 0.39 * (e.seed % 97) as f32 / 96.) * horror;
        }
    }
    pub fn click(&mut self, point: Point, now: f32) {
        let id = self
            .renderer
            .hit(point.x.max(0.) as usize, point.y.max(0.) as usize);
        if let Some(eye) = self.eyes.iter_mut().find(|e| e.id == id) {
            if id == 1 {
                eye.brain.blink(now, 1.);
            } else {
                eye.life.dismiss(now);
                self.spawn_at = self.spawn_at.max(now + self.art.spawn * 0.54);
            }
        }
    }
    pub fn blink(&mut self, now: f32, external: bool) {
        let phase = if external {
            (self.seed % 7) as f32 * 0.038
        } else {
            0.
        };
        for (index, eye) in self.eyes.iter_mut().enumerate() {
            if index == 0 || (external && eye.brain.temper.sync > 0.42) {
                eye.brain.blink(now + phase + index as f32 * 0.058, 1.);
            }
        }
        if !external {
            self.outgoing = Some(Pulse::Blink);
        }
    }

    fn open_space(&mut self, min: f32, max: f32, avoid: f32) -> Option<(Point, f32)> {
        let view = self.view;
        let row_wall = view.rows as f32 - 1.;
        let col_wall = view.cols as f32 - 1.;
        let pick = self.rng.between(min, max);
        for n in 0..58 {
            let r = mix(pick, min, smooth(8., 54., n as f32));
            let rx = r * 1.06;
            let ry = r * view.aspect * 0.70;
            if col_wall < 2. * rx + 2. || row_wall < 2. * ry + 1. {
                return None;
            }
            let p = Point::new(
                self.rng.between(rx + 0.4, col_wall - rx),
                self.rng.between(ry + 0.3, row_wall - ry),
            );
            if self.eyes.iter().filter(|eye| !eye.role.front()).all(|eye| {
                let d = p - eye.anatomy.center;
                let distance = (d.x / (eye.anatomy.radius * avoid + rx + 2.2)).powi(2)
                    + (d.y / ((eye.anatomy.radius * avoid * 0.67 + r * 0.68) * view.aspect + 0.55))
                        .powi(2);
                distance > 1.
            }) {
                return Some((p, r));
            }
        }
        None
    }

    fn resident(&mut self, now: f32) -> bool {
        let view = self.view;
        if !view.usable {
            return false;
        }
        let target = match self.art.profile {
            Profile::Lurker => [
                Archetype::Hidden,
                Archetype::Hidden,
                Archetype::FalseEye,
                Archetype::Blind,
            ][self.rng.index(4)],
            Profile::Abyss => [
                Archetype::Hidden,
                Archetype::Dead,
                Archetype::Blind,
                Archetype::FalseEye,
            ][self.rng.index(4)],
            Profile::Colony => {
                if self.rng.chance(0.69) {
                    Archetype::Colony
                } else {
                    Archetype::Parasite
                }
            }
            _ => [
                Archetype::Parasite,
                Archetype::Blind,
                Archetype::Hidden,
                Archetype::Dead,
                Archetype::Colony,
                Archetype::FalseEye,
                Archetype::Parasite,
                Archetype::FalseEye,
                if self.rng.chance(self.art.horror * 0.63) {
                    Archetype::Broken
                } else {
                    Archetype::Blind
                },
                if self.rng.chance(self.art.horror * 0.36) {
                    Archetype::Hybrid
                } else {
                    Archetype::Colony
                },
            ][self.rng.index(10)],
        };
        let min =
            (mix(2.9, 6.3, smooth(24., 54., view.rows as f32)) / (0.75 * view.aspect)).max(7.0);
        let max = (view.cols as f32
            * if self.art.profile == Profile::Abyss {
                0.31
            } else {
                0.19
            })
        .min(view.rows as f32 * 0.24 / view.aspect)
        .max(min);
        let (point, r) =
            if target == Archetype::Colony && self.eyes.len() > 1 && self.rng.chance(0.57) {
                let host = &self.eyes[self.rng.index(self.eyes.len() - 1) + 1];
                let center = host.anatomy.center;
                let host_radius = host.anatomy.radius;
                let hand = if center.x < view.center().x { -1. } else { 1. };
                let p = center
                    + Point::new(
                        hand * (host_radius + min * 0.48),
                        (min * view.aspect) * 0.93,
                    );
                if p.x > min
                    && p.x < view.cols as f32 - min
                    && p.y > min * view.aspect
                    && p.y < view.rows as f32 - min * view.aspect
                    && self.eyes.iter().filter(|e| e.id != host.id).all(|eye| {
                        let d = p - eye.anatomy.center;
                        (d.x / (min + eye.anatomy.radius)).powi(2)
                            + (d.y / ((min + eye.anatomy.radius) * view.aspect * 0.74)).powi(2)
                            > 1.
                    })
                {
                    (p, min * 0.83)
                } else if let Some(space) = self.open_space(min, max, 1.02) {
                    space
                } else {
                    return false;
                }
            } else if let Some(space) = self.open_space(min, max, 1.02) {
                space
            } else {
                return false;
            };
        self.add(target, point, r, now, false, Role::Resident, 0);
        true
    }

    fn event_peer(&self) -> u16 {
        self.eyes
            .iter()
            .skip(1)
            .filter(|e| e.role == Role::Resident && e.life.dismissed.is_none())
            .max_by(|a, b| a.anatomy.radius.total_cmp(&b.anatomy.radius))
            .map_or(0, |e| e.id)
    }

    pub fn start_event(&mut self, kind: EventKind, now: f32, forced: bool, remote: bool) {
        self.start_event_inner(kind, now, forced, remote, None)
    }
    pub fn receive_migration(&mut self, entity: u64, now: f32) {
        self.start_event_inner(EventKind::Migration, now, false, true, Some(entity))
    }
    fn start_event_inner(
        &mut self,
        kind: EventKind,
        now: f32,
        forced: bool,
        remote: bool,
        migration_seed: Option<u64>,
    ) {
        if self.events.active.is_some() && !forced {
            return;
        }
        let view = self.view;
        let center = view.center();
        let radius = self.eyes[0].anatomy.radius;
        if matches!(kind, EventKind::Impostor | EventKind::Imitation) && self.event_peer() == 0 {
            let point = Point::new(view.cols as f32 * 0.75, view.rows as f32 * 0.18);
            self.add(
                Archetype::Hybrid,
                point,
                radius * 0.73,
                now,
                true,
                Role::Awake,
                0,
            );
        }
        let peer = if matches!(kind, EventKind::Impostor | EventKind::Imitation)
            && self.event_peer() == 0
        {
            self.eyes.last().map_or(0, |eye| eye.id)
        } else {
            self.event_peer()
        };
        self.events
            .start(kind, now, peer, remote, forced, &mut self.rng);
        self.director
            .begin_event(now, self.events.active.unwrap().duration);
        match kind {
            EventKind::Intruder | EventKind::Horizon | EventKind::PeripheralEntity => {
                // Most of the enormous socket remains outside the glass.
                let p = if kind == EventKind::PeripheralEntity {
                    Point::new(-(view.cols as f32) * 0.15, view.rows as f32 * 0.46)
                } else if kind == EventKind::Horizon {
                    Point::new(view.cols as f32 * 0.78, -(view.rows as f32) * 0.12)
                } else {
                    Point::new(view.cols as f32 * 0.73, -(view.rows as f32) * 0.07)
                };
                self.add(
                    Archetype::Hidden,
                    p,
                    radius
                        * if kind == EventKind::Horizon {
                            3.3
                        } else {
                            1.86
                        },
                    now,
                    true,
                    Role::Behind,
                    0,
                );
            }
            EventKind::Awakening
            | EventKind::Nest
            | EventKind::Nesting
            | EventKind::FalseDarkness => {
                let nest = matches!(kind, EventKind::Nest | EventKind::Nesting);
                let n = if kind == EventKind::FalseDarkness {
                    18
                } else if nest {
                    4
                } else {
                    7
                };
                let nest_origin = if kind == EventKind::Nesting {
                    center + Point::new(radius * 0.44, radius * view.aspect * 0.45)
                } else {
                    Point::new(view.cols as f32 * 0.80, view.rows as f32 * 0.74)
                };
                for order in 0..n {
                    let growth = now + order as f32 * if nest { 1.30 } else { 0.91 };
                    let r = (radius
                        * if kind == EventKind::FalseDarkness {
                            0.12
                        } else if nest {
                            0.18
                        } else {
                            0.29
                        })
                    .max(3.0);
                    let location = if nest {
                        let offset = Point::new(
                            (order % 2) as f32 * r * 1.12 - r * 0.7,
                            (order / 2) as f32 * r * view.aspect * 1.14 - 0.6 * r * view.aspect,
                        );
                        Some((nest_origin + offset, r))
                    } else {
                        if kind == EventKind::FalseDarkness {
                            let a = order as f32 * 2.39996;
                            let p = Point::new(
                                view.cols as f32 * (0.5 + 0.43 * a.cos()),
                                view.rows as f32 * (0.5 + 0.40 * a.sin()),
                            );
                            Some((p, r))
                        } else {
                            self.open_space(r * 0.78, r * 1.46, 0.80)
                        }
                    };
                    if let Some((p, r)) = location {
                        self.add(
                            if kind == EventKind::FalseDarkness {
                                Archetype::Hidden
                            } else {
                                Archetype::Colony
                            },
                            p,
                            r,
                            growth,
                            false,
                            if kind == EventKind::FalseDarkness {
                                Role::Far
                            } else if nest {
                                Role::Nest
                            } else {
                                Role::Awake
                            },
                            order,
                        );
                    }
                }
            }
            EventKind::Infection => {
                let main = &self.eyes[0];
                let origin = main.anatomy.iris_center(main.brain.pose.gaze * 0.50);
                let p = origin + Point::new(radius * 0.142, radius * view.aspect * 0.062);
                self.add(
                    Archetype::Parasite,
                    p,
                    (radius * 0.16).max(5.8),
                    now + 0.70,
                    false,
                    Role::Infection,
                    0,
                );
            }
            EventKind::WrongBlink | EventKind::ImpossibleBlink | EventKind::AnatomicalParadox => {
                self.eyes[0].brain.blink(now + 0.52, 1.);
                self.add(
                    Archetype::Broken,
                    center + Point::new(radius * 0.017, radius * view.aspect * 0.09),
                    radius
                        * if kind == EventKind::AnatomicalParadox {
                            0.36
                        } else {
                            0.73
                        },
                    now,
                    true,
                    Role::Wrong,
                    0,
                );
            }
            EventKind::Witness => {
                self.add(
                    Archetype::Hidden,
                    Point::new(view.cols as f32 * 0.15, view.rows as f32 * 0.14),
                    (radius * 0.33).max(6.1),
                    now,
                    true,
                    Role::Witness,
                    0,
                );
            }
            EventKind::Migration => {
                let identity = migration_seed.unwrap_or_else(|| self.rng.next());
                let at = Point::new(
                    view.cols as f32 * if remote { 0.70 } else { 0.26 },
                    view.rows as f32 * 0.20,
                );
                self.add_seeded(
                    Archetype::Hidden,
                    at,
                    radius * 0.57,
                    if remote { now + 2.1 } else { now },
                    !remote,
                    if remote {
                        Role::Arrival
                    } else {
                        Role::Departure
                    },
                    0,
                    identity,
                );
                if !remote {
                    self.outgoing = Some(Pulse::Migration(identity));
                }
            }
            _ => {}
        }
        if !remote && kind != EventKind::Migration {
            self.outgoing = Some(Pulse::Event(kind));
        }
    }

    fn choose_target(
        eye: &mut Eye,
        centers: &[(u16, Point)],
        mouse: &Mouse,
        remote: bool,
        view: View,
        now: f32,
    ) {
        let brain = &mut eye.brain;
        if now < brain.attention_until {
            return;
        }
        let roll = brain.rng.unit();
        let main = eye.id == 1;
        let near = mouse
            .position
            .is_some_and(|p| (p - eye.anatomy.center).length() < eye.anatomy.radius * 1.32);
        let observed = ((centers.len() > 1) && brain.rng.chance(brain.temper.peer_bias))
            || brain.kind == Archetype::Parasite;
        brain.target = if brain.kind == Archetype::Dead && now > brain.revived_until {
            Target::Direct
        } else if brain.kind == Archetype::Blind && brain.rng.chance(brain.temper.anomalous * 0.13)
        {
            brain.mood = Mood::Alert;
            brain.attention_until = now + 0.83;
            Target::Cursor
        } else if brain.kind == Archetype::Hidden && near {
            Target::Outward((eye.anatomy.center - view.center()) * 3.)
        } else if mouse.position.is_some()
            && (roll < brain.temper.follow * (1. - 0.46 * mouse.repeated)
                || (main && mouse.speed > 26.))
            && !matches!(brain.mood, Mood::Asleep | Mood::Stupor)
        {
            Target::Cursor
        } else if remote && roll > 0.88 {
            Target::Remote
        } else if observed && !main {
            Target::Observer
        } else if centers.len() > 1 && roll > 0.57 {
            let index = 1 + brain.rng.index(centers.len() - 1);
            if centers[index].0 == eye.id {
                Target::Direct
            } else {
                Target::Other(centers[index].0)
            }
        } else if roll < 0.2 || brain.mood == Mood::Stupor {
            Target::Direct
        } else if roll > 0.85 {
            Target::Outward(Point::new(
                brain.rng.between(-2., 2.) * view.cols as f32,
                brain.rng.between(-2., 2.) * view.rows as f32,
            ))
        } else {
            Target::Point(Point::new(
                brain.rng.between(0.14, 0.86) * view.cols as f32,
                brain.rng.between(0.17, 0.86) * view.rows as f32,
            ))
        };
        if brain.attention_until <= now {
            brain.attention_until = now
                + brain.temper.attention
                    * brain.rng.between(0.46, 1.20)
                    * if brain.mood == Mood::Irritated {
                        0.70
                    } else {
                        1.
                    };
        }
    }

    fn base_target(
        eye: &Eye,
        centers: &[(u16, Point)],
        mouse: &Mouse,
        remote: Option<Point>,
    ) -> Point {
        let choice = match eye.brain.target {
            Target::Cursor => mouse.position.map(|p| {
                p + mouse.velocity
                    * if eye.brain.mood == Mood::Alert {
                        0.052
                    } else {
                        0.017
                    }
            }),
            Target::Observer => centers.first().map(|(_, p)| *p),
            Target::Other(id) => centers.iter().find(|(key, _)| *key == id).map(|(_, p)| *p),
            Target::Point(p) => Some(p),
            Target::Outward(dir) => Some(eye.anatomy.center + dir),
            Target::Direct => None,
            Target::Remote => remote,
        };
        choice.map_or(Point::new(0., -0.018), |p| eye.anatomy.gaze_from(p))
    }

    fn during(
        eye: &Eye,
        event: Active,
        now: f32,
        wanted: Point,
        mouse: &Mouse,
    ) -> (Point, bool, f32) {
        let t = event.age(now);
        let fraction = event.progress(now);
        let prime = eye.id == 1;
        let to_mouse = mouse
            .position
            .map_or(Point::ZERO, |p| eye.anatomy.gaze_from(p));
        let center = Point::new(0., -0.016);
        match event.kind {
            EventKind::Stare => {
                let start = 0.75 + (eye.seed % 8) as f32 * 0.027;
                (
                    wanted.mix(
                        center,
                        smooth(start, start + 0.68, t) * (1. - smooth(0.75, 1., fraction)),
                    ),
                    t < start || (t > start + 1.03 && fraction < 0.76),
                    0.36,
                )
            }
            EventKind::Silence => (center, t > 1.22 && fraction < 0.82, 0.22),
            EventKind::Refusal => {
                if prime {
                    (center, t > 1.0 && fraction < 0.79, 0.17)
                } else {
                    (to_mouse, false, 0.28)
                }
            }
            EventKind::Witness if eye.role == Role::Witness => {
                let jump = 0.68 + (eye.seed % 15) as f32 * 0.008;
                (
                    if fraction < jump { center } else { to_mouse },
                    fraction < jump || fraction > jump + 0.075,
                    0.13,
                )
            }
            EventKind::Infection if prime => (wanted * 0.43, false, 0.40),
            EventKind::WrongBlink if eye.role == Role::Wrong => (to_mouse * -0.56, false, 0.21),
            EventKind::Awakening | EventKind::Nest
                if matches!(eye.role, Role::Awake | Role::Nest) =>
            {
                (
                    wanted.mix(
                        to_mouse,
                        smooth(5.8, 7.3, t - eye.order as f32 * 0.71) * 0.81,
                    ),
                    false,
                    0.32,
                )
            }
            EventKind::Migration if eye.role == Role::Arrival => (to_mouse, false, 0.31),
            EventKind::WrongDirection => {
                let p = Point::new(-0.39, -0.18);
                (
                    wanted.mix(
                        p,
                        smooth(0., 0.32, fraction) * (1. - smooth(0.77, 1., fraction)),
                    ),
                    false,
                    0.2,
                )
            }
            EventKind::InwardGaze => (
                wanted.mix(
                    Point::new(0.34, -0.16),
                    smooth(0., 0.44, fraction) * (1. - smooth(0.8, 1., fraction)),
                ),
                false,
                0.32,
            ),
            EventKind::DeadReflection | EventKind::Unblinking if prime => {
                (center, fraction > 0.12 && fraction < 0.87, 0.11)
            }
            EventKind::SlowTurn if prime => (
                Point::new(-0.39, 0.14).mix(center, smooth(0., 0.84, fraction)),
                false,
                0.1,
            ),
            EventKind::Retreat | EventKind::Absence => {
                (center, fraction > 0.2 && fraction < 0.78, 0.1)
            }
            EventKind::TheOrganism => (
                wanted.mix(to_mouse, smooth(0.1, 0.45, fraction)),
                fraction > 0.57 && fraction < 0.78,
                0.24,
            ),
            EventKind::DeepPupil if prime => {
                let amount = smooth(0., 0.35, fraction) * (1. - smooth(0.76, 1., fraction));
                (
                    wanted.mix(center, amount * 0.8),
                    fraction > 0.24 && fraction < 0.78,
                    0.12,
                )
            }
            EventKind::PeripheralEntity if eye.role != Role::Behind => (
                wanted.mix(
                    Point::new(-0.42, 0.),
                    smooth(0.05, 0.4, fraction) * (1. - smooth(0.75, 1., fraction)),
                ),
                false,
                0.18,
            ),
            _ => (wanted, false, 0.),
        }
    }

    fn deformation(eye: &Eye, pose: &mut Pose, event: Active, now: f32, observer: Pose) {
        let t = event.age(now);
        let f = event.progress(now);
        let prime = eye.id == 1;
        let arc = smooth(0., 0.24, f) * (1. - smooth(0.72, 1., f));
        match event.kind {
            EventKind::Intruder if eye.role == Role::Behind => {
                pose.opacity = arc * 0.84;
                pose.upper = (0.51 - arc * 0.21).max(pose.upper);
                pose.lower = 0.15;
                pose.gaze.x = -observer.gaze.x * 0.38;
            }
            EventKind::Infection if eye.role == Role::Infection => {
                pose.opacity *= arc;
                pose.strain += arc * 0.69;
            }
            EventKind::Infection if prime => {
                pose.strain += 0.39 * bell((t - 3.7) / 1.46);
            }
            EventKind::Fracture if prime => {
                pose.fracture = arc;
                pose.strain += arc * 0.37;
                pose.pupil = mix(pose.pupil, 0.59, arc);
                pose.drift = t * 1.0;
            }
            EventKind::Silence => {
                let p = smooth(
                    0.,
                    3.,
                    t - if prime { 0.85 } else { eye.order as f32 * 0.14 },
                );
                pose.upper = pose.upper.max(arc * p * if prime { 0.94 } else { 1.0 });
                pose.lower = pose.lower.max(arc * p * 0.93);
                pose.opacity *= 1. - arc * p * if prime { 0.59 } else { 0.79 };
            }
            EventKind::WrongBlink if eye.role == Role::Wrong => {
                pose.opacity = smooth(0.63, 0.69, t) * (1. - smooth(0.86, 1.17, t));
                pose.upper = 0.69 - 0.39 * pose.opacity;
                pose.lower = 0.18;
                pose.fracture = 0.65;
            }
            EventKind::Impostor if eye.id == event.peer => {
                pose.gaze = pose.gaze.mix(observer.gaze, arc);
                pose.pupil = mix(pose.pupil, observer.pupil, arc);
                pose.upper = mix(pose.upper, observer.upper, arc);
                pose.lower = mix(pose.lower, observer.lower, arc);
                pose.strain = mix(pose.strain, observer.strain, arc);
            }
            EventKind::Witness if eye.role == Role::Witness => {
                pose.opacity = 0.43 * smooth(0., 0.19, f) * (1. - smooth(0.91, 1., f));
                pose.upper = pose.upper.min(0.27);
            }
            EventKind::Nest | EventKind::Awakening
                if matches!(eye.role, Role::Nest | Role::Awake) =>
            {
                let close = smooth(0.70, 0.96, f + eye.order as f32 * 0.015);
                pose.upper = pose.upper.max(close);
                pose.opacity *= 1. - close * 0.87;
            }
            EventKind::WatcherBehind if prime => {
                pose.ghost = arc;
                pose.strain += 0.19 * arc;
                pose.drift = t * 0.48;
            }
            EventKind::Pulse => {
                let shift = if prime {
                    0.0
                } else {
                    (eye.id % 13) as f32 * 0.17 + 0.33
                };
                let wave = bell((t - 1.15 - shift) / 0.31) + 0.67 * bell((t - 3.8 - shift) / 0.40);
                pose.upper = pose.upper.max(wave * 0.68);
                pose.lower = pose.lower.max(wave * 0.45);
                pose.strain += 0.46 * wave;
            }
            EventKind::Hollow => {
                pose.death = pose.death.max(arc * if prime { 0.86 } else { 0.63 });
                pose.pupil = mix(pose.pupil, 0.82, arc);
            }
            EventKind::Migration if eye.role == Role::Departure => {
                pose.opacity *= 1. - smooth(0.22, 0.86, f);
                pose.upper = pose.upper.max(smooth(0.3, 0.9, f));
            }
            EventKind::Migration if !event.received && prime => {
                pose.upper = pose.upper.max(arc);
                pose.opacity *= 1. - arc * 0.96;
            }
            EventKind::ImpossibleBlink if eye.role == Role::Wrong => {
                pose.opacity = bell((t - 0.83) / 0.16) * 0.81;
                pose.membrane = pose.opacity * 0.61;
                pose.upper = 0.21;
                pose.fracture = 0.8;
            }
            EventKind::AnatomicalParadox => {
                if prime {
                    pose.upper = pose.upper.max(arc);
                    pose.lower = pose.lower.max(arc * 0.95);
                }
                if eye.role == Role::Wrong {
                    pose.opacity = arc * 0.84;
                    pose.upper = 0.17;
                    pose.internal = 0.78;
                }
            }
            EventKind::InternalObserver if prime => {
                pose.internal = arc * 0.95;
                pose.depth = arc * 0.38;
            }
            EventKind::Horizon | EventKind::PeripheralEntity if eye.role == Role::Behind => {
                pose.opacity = arc
                    * if event.kind == EventKind::Horizon {
                        0.75
                    } else {
                        0.64
                    };
                pose.upper = 0.18;
                pose.lower = 0.08;
                pose.gaze = Point::new(0.31 - 0.51 * f, 0.12);
                pose.membrane = arc * 0.31;
            }
            EventKind::Retreat => {
                pose.opacity *= 1. - arc * 0.92;
                pose.upper = pose.upper.max(arc * 0.64);
                pose.depth = arc * 0.7;
            }
            EventKind::WrongDirection if !prime => {
                pose.upper = pose.upper.max(smooth(0.45, 0.69, f) * arc * 0.76);
            }
            EventKind::SecondLayer => {
                pose.opacity *= 1. - arc * 0.23;
                pose.strain += arc * 0.19;
            }
            EventKind::Replacement if prime => {
                let close = bell((f - 0.43) / 0.12);
                pose.upper = pose.upper.max(close);
                pose.lower = pose.lower.max(close * 0.96);
                pose.membrane = smooth(0.47, 0.7, f) * 0.56;
                pose.internal = smooth(0.47, 0.65, f) * 0.3;
                pose.depth = smooth(0.54, 0.76, f) * 0.39;
            }
            EventKind::InwardGaze => {
                pose.strain += arc * 0.48;
                pose.ghost = arc * 0.59;
                pose.membrane = arc * 0.87;
            }
            EventKind::Nesting if prime => {
                pose.strain += arc * 0.64;
                pose.internal = arc * 0.41;
                pose.membrane = arc * 0.53;
            }
            EventKind::Nesting if eye.role == Role::Nest => {
                pose.opacity *= arc;
                pose.internal = arc * 0.28;
            }
            EventKind::DeadReflection if prime => {
                pose.reflection = (0.5 + 0.5 * (t * 0.19).sin()) * arc;
                pose.depth = arc * 0.25;
            }
            EventKind::Unblinking if prime => {
                pose.age = pose.age.max(arc * 0.63);
                pose.strain += arc * 0.29;
                pose.upper = pose.upper.max(bell((f - 0.91) / 0.065) * 0.94);
                pose.membrane = bell((f - 0.88) / 0.1) * 0.86;
            }
            EventKind::PupilFracture if prime => {
                pose.fracture = arc;
                pose.depth = arc * 0.74;
                pose.internal = arc * 0.48;
            }
            EventKind::FalseDarkness => {
                if matches!(eye.role, Role::Far | Role::FarResident) {
                    pose.opacity = smooth(0.22, 0.78, f) * 0.72 * (1. - smooth(0.89, 1., f));
                } else {
                    pose.opacity *= 1. - arc * 0.94;
                }
            }
            EventKind::Imitation if !prime => {
                let copy = smooth(0.17, 0.45, f) * arc;
                let lag = (t * 0.72 - eye.order as f32 * 0.25).sin() * 0.11;
                pose.gaze = pose
                    .gaze
                    .mix(observer.gaze + Point::new(lag, -lag * 0.4), copy);
                pose.upper = mix(pose.upper, observer.upper, copy);
                pose.pupil = mix(pose.pupil, observer.pupil, copy);
            }
            EventKind::SlowTurn if prime => {
                pose.strain += arc * 0.15;
                pose.depth = arc * 0.35;
            }
            EventKind::Absence if prime => {
                pose.opacity *= 1. - arc * 0.95;
                pose.upper = pose.upper.max(arc * 0.86);
                pose.strain += (observer.gaze.x * 5.).sin() * arc * 0.37;
            }
            EventKind::TheOrganism => {
                let pulse = 0.3 + 0.7 * (t * 0.32 - eye.order as f32 * 0.3).sin().max(0.);
                pose.strain += arc * pulse * 0.38;
                pose.internal = arc * 0.36;
                pose.upper = pose.upper.max(arc * pulse * 0.32);
            }
            EventKind::DeepPupil if prime => {
                pose.depth = arc;
                pose.internal = arc * 0.63;
                pose.pupil = mix(pose.pupil, 0.8, arc);
                pose.upper = pose.upper.min(1. - arc * 0.88);
                pose.lower = pose.lower.min(1. - arc * 0.91);
            }
            _ => {}
        }
    }

    pub fn step(&mut self, now: f32, dt: f32, pointer: Option<Point>) {
        self.mouse.update(pointer, now, dt);
        if !self.view.usable {
            return;
        }
        self.director.tick(
            now,
            self.mouse.still,
            self.mouse.speed / 110.,
            self.art.horror,
            &mut self.rng,
        );
        if self
            .director
            .mutation_due(now, self.art.mutation, &mut self.rng)
        {
            self.eyes[0].mutation = self.eyes[0].mutation.max(self.director.evolution * 0.38);
        }
        let old = self.events.active;
        let fresh = self.events.tick(
            now,
            self.director.event_intensity(self.art.events),
            self.peers,
            &mut self.rng,
        );
        if let Some(prev) = old {
            let cut = prev.kind == EventKind::WatcherBehind
                && prev.age(now) > 2.4
                && self.eyes[0].brain.blinking(now);
            if cut {
                self.events.active = None;
            }
            if self.events.active.is_none() {
                if matches!(
                    prev.kind,
                    EventKind::Fracture | EventKind::PupilFracture | EventKind::Replacement
                ) && self.rng.chance(self.art.mutation * 0.44)
                {
                    self.eyes[0].mutation = self.rng.between(0.54, 0.88);
                }
                for eye in &mut self.eyes {
                    if eye.role != Role::Resident
                        && eye.role != Role::Infection
                        && eye.role != Role::Arrival
                        && eye.role != Role::FarResident
                    {
                        eye.life.dismiss(now - 1.71);
                    }
                }
            }
        }
        if let Some(kind) = fresh {
            self.start_event(kind, now, false, false);
        }
        self.eyes.retain(|eye| {
            let keep = eye.id == 1 || !eye.life.ended(now);
            if !keep {
                self.renderer.invalidate(eye.anatomy.rect);
            }
            keep
        });
        let residents = self
            .eyes
            .iter()
            .filter(|e| e.role == Role::Resident)
            .count();
        let density = if self.director.phase == Phase::Dormant {
            0.42
        } else {
            0.70 + 0.30 * self.director.activity()
        };
        if residents < ((self.art.eyes as f32 * density).ceil() as usize).max(1)
            && now >= self.spawn_at
        {
            let spawned = self.resident(now);
            self.spawn_at = now
                + if spawned {
                    self.art.spawn * self.rng.between(0.75, 1.31)
                } else {
                    4.0
                };
        }
        self.centers.clear();
        self.centers
            .extend(self.eyes.iter().map(|eye| (eye.id, eye.anatomy.center)));
        let event = self.events.active;
        let old_observer = self.eyes[0].brain.pose;
        let observer_closed = old_observer.upper > 0.67;
        let observer_gaze = old_observer.gaze;
        let neighbor_look = self
            .eyes
            .iter()
            .skip(1)
            .find(|e| e.brain.kind == Archetype::Colony)
            .map(|eye| eye.brain.pose.gaze);
        for eye in &mut self.eyes {
            // Minor structures keep independent budgets even during a manifestation.
            if eye.id != 1 && now < eye.logic_due {
                continue;
            }
            let logic_dt = if eye.id == 1 {
                dt
            } else {
                (now - eye.logic_at).clamp(0.01, 0.24)
            };
            eye.logic_at = now;
            eye.logic_due = now
                + if eye.id == 1 {
                    0.
                } else if eye.role == Role::Behind {
                    0.12
                } else if matches!(eye.role, Role::Far | Role::FarResident)
                    || eye.brain.pose.opacity < 0.25
                {
                    0.16
                } else if matches!(eye.role, Role::Wrong | Role::Infection) || event.is_some() {
                    0.032
                } else {
                    0.06
                };
            eye.brain.atmosphere(
                self.art.activity * (0.4 + 0.6 * self.director.activity()) + 0.12,
                self.director.blink_tempo(),
            );
            let near = self.mouse.position.map_or(0., |p| {
                1. - smooth(
                    0.37,
                    1.65,
                    (p - eye.anatomy.center).length() / eye.anatomy.radius,
                )
            });
            eye.brain.assessment(now, &self.mouse, &eye.life, near);
            Self::choose_target(
                eye,
                &self.centers,
                &self.mouse,
                self.remote.is_some(),
                self.view,
                now,
            );
            if eye.id == 1
                && self.mouse.still < 0.22
                && self.mouse.position.is_some()
                && matches!(
                    eye.brain.mood,
                    Mood::Watching | Mood::Curious | Mood::Alert | Mood::Excited
                )
                && !matches!(
                    eye.brain.target,
                    Target::Other(_) | Target::Outward(_) | Target::Remote
                )
            {
                eye.brain.target = Target::Cursor;
            }
            let mut wanted = Self::base_target(eye, &self.centers, &self.mouse, self.remote);
            if eye.brain.kind == Archetype::Colony {
                let wave = bell(((now + eye.order as f32 * 0.27).rem_euclid(13.7) - 10.7) / 0.72);
                wanted = wanted.mix(
                    neighbor_look.unwrap_or(observer_gaze),
                    wave * eye.brain.temper.sync,
                );
            }
            let near_only =
                eye.brain.kind != Archetype::Observer && near > 0.76 && self.mouse.still < 1.5;
            let (wanted, freeze, aura) = event.map_or((wanted, false, 0.), |event| {
                Self::during(eye, event, now, wanted, &self.mouse)
            });
            let stillness = eye.id == 1
                && self.director.phase == Phase::Tension
                && self.mouse.still > 3.8
                && (self.director.tension > 0.55);
            eye.brain
                .animate(now, logic_dt, wanted, &eye.life, freeze || stillness, aura);
            let mut pose = eye.brain.pose;
            let aging = if eye.id > 1 && eye.seed % 13 == 4 {
                self.art.horror * smooth(0.52, 0.74, eye.life.age(now) / eye.life.lifetime) * 0.84
            } else {
                0.
            };
            eye.mutation *= (1. - logic_dt * 0.000035).max(0.);
            pose.fracture = eye.mutation.max(aging);
            pose.age = 0.32 * smooth(280., 3500., now) + self.director.evolution * 0.44;
            if eye.id == 1 && self.art.profile == Profile::Abomination {
                let slow = (now * 0.012 + eye.seed as f32 % 17.).sin();
                pose.depth =
                    (self.director.tension - 0.47).max(0.) * 0.5 + self.director.evolution * 0.35;
                pose.internal = self.director.evolution * 0.22
                    + self.art.mutation * (slow - 0.85).max(0.) * 0.36;
                pose.membrane = (self.director.tension - 0.58).max(0.) * 0.41;
                pose.strain += 0.027 * (now * 0.47).sin();
            }
            if matches!(eye.role, Role::Far | Role::FarResident) {
                pose.opacity *= 0.29 + 0.16 * self.director.tension;
            } else if eye.id != 1 {
                pose.opacity *= 1. - 0.36 * self.art.darkness;
            }
            if near_only && eye.brain.kind == Archetype::Hidden {
                pose.opacity *= 0.19 + 0.80 * (1. - near);
                pose.upper = pose.upper.max(near * 0.49);
            } else if near_only && eye.brain.kind == Archetype::Parasite {
                pose.strain += near * 0.37;
                pose.upper = pose.upper.max(near * 0.32);
            }
            if observer_closed && eye.brain.kind == Archetype::Colony {
                let lag = bell(((now + eye.order as f32 * 0.2).rem_euclid(1.1) - 0.31) / 0.27);
                pose.upper = pose.upper.max(0.68 * lag);
            }
            if let Some(event) = event {
                Self::deformation(eye, &mut pose, event, now, old_observer);
            }
            eye.brain.pose = pose;
        }
    }

    pub fn quiet(&self, now: f32) -> bool {
        self.events.active.is_none()
            && !self
                .eyes
                .iter()
                .any(|eye| eye.brain.blinking(now) || eye.life.age(now) < 5.5)
    }
    pub fn population(&self) -> usize {
        self.eyes.len()
    }
    pub fn main_cells(&self) -> (usize, usize) {
        self.renderer.owned(1)
    }
    pub fn capture(&self) -> Vec<u8> {
        self.renderer.capture()
    }

    pub fn draw(&mut self, now: f32, overlay: Option<&str>) -> (&[u8], FrameStats) {
        let mut stamp = self.timings.is_some().then(Instant::now);
        let atmosphere = self.events.active.map_or(0., |e| {
            if matches!(
                e.kind,
                EventKind::SecondLayer | EventKind::TheOrganism | EventKind::Absence
            ) {
                let f = e.progress(now);
                smooth(0., 0.28, f) * (1. - smooth(0.75, 1., f))
            } else {
                0.
            }
        });
        self.tissue
            .update(now, self.view, &mut self.renderer, atmosphere);
        if let (Some(t), Some(times)) = (stamp.as_mut(), self.timings.as_mut()) {
            times[0] += t.elapsed().as_secs_f64() * 1e6;
            *t = Instant::now();
        }
        if self.view.usable {
            for eye in &mut self.eyes {
                if eye.id == 1 || now >= eye.render_due {
                    eye.anatomy.shade(eye.brain.pose, &mut self.renderer);
                    eye.render_due = now
                        + if eye.id == 1 {
                            0.
                        } else if eye.role == Role::Behind {
                            0.15
                        } else if matches!(eye.role, Role::Far | Role::FarResident)
                            || eye.brain.pose.opacity < 0.25
                        {
                            0.18
                        } else if matches!(eye.role, Role::Wrong | Role::Infection) {
                            0.033
                        } else {
                            0.055
                        };
                }
            }
        }
        if let (Some(t), Some(times)) = (stamp.as_mut(), self.timings.as_mut()) {
            times[1] += t.elapsed().as_secs_f64() * 1e6;
            *t = Instant::now();
        }
        let footer = Rect {
            x0: 0,
            y0: self.view.rows - 1,
            x1: self.view.cols,
            y1: self.view.rows,
        };
        if self.overlay_active || overlay.is_some() {
            self.renderer.invalidate(footer);
        }
        self.overlay_active = overlay.is_some();
        self.renderer.fill(&self.tissue.map);
        if self.view.usable {
            for eye in self.eyes.iter().filter(|e| e.role == Role::Behind) {
                self.renderer
                    .layer(eye.anatomy.rect, &eye.anatomy.cells, eye.id);
            }
            for eye in self
                .eyes
                .iter()
                .skip(1)
                .filter(|e| !e.role.front() && e.role != Role::Behind)
            {
                self.renderer
                    .layer(eye.anatomy.rect, &eye.anatomy.cells, eye.id);
            }
            let main = &self.eyes[0];
            self.renderer
                .layer(main.anatomy.rect, &main.anatomy.cells, main.id);
            for eye in self.eyes.iter().filter(|e| e.role.front()) {
                self.renderer
                    .layer(eye.anatomy.rect, &eye.anatomy.cells, eye.id);
            }
        }
        if let Some(text) = overlay {
            let x = self.view.cols.saturating_sub(text.chars().count()) / 2;
            self.renderer.overlay(x, self.view.rows - 1, text);
        }
        if let (Some(t), Some(times)) = (stamp.as_mut(), self.timings.as_mut()) {
            times[2] += t.elapsed().as_secs_f64() * 1e6;
            *t = Instant::now();
        }
        let result = self.renderer.diff();
        if let (Some(t), Some(times)) = (stamp, self.timings.as_mut()) {
            times[3] += t.elapsed().as_secs_f64() * 1e6;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Options;
    #[test]
    fn resolution_switch_keeps_identity_pose_and_active_event() {
        let mut art = Options::default().settings().unwrap().art;
        art.profile = Profile::Abomination;
        let mut scene = Scene::new(View::new(120, 50, 1200, 700), art.clone(), 8257, true, None);
        scene.start_event(EventKind::DeepPupil, 0., true, false);
        scene.step(6., 0.03, Some(Point::new(60., 20.)));
        let state = |s: &Scene| {
            s.eyes
                .iter()
                .map(|e| {
                    (
                        e.id,
                        e.seed,
                        e.relative,
                        e.scale,
                        e.life.birth,
                        e.mutation,
                        e.brain.pose,
                    )
                })
                .collect::<Vec<_>>()
        };
        let initial = state(&scene);
        let event = scene.events.active.unwrap();
        let ratio = scene.eyes[0].anatomy.radius / scene.view.cols as f32;
        for (i, detail) in crate::config::Detail::ALL.iter().copied().enumerate() {
            art.detail = detail;
            art.renderer = if detail == crate::config::Detail::Ultra {
                crate::config::RendererKind::Microdot
            } else {
                crate::config::RendererKind::Ascii
            };
            let next = View::new(120 + i * 27, 50 + i * 11, 1200, 700);
            scene.update_layout(next, art.clone());
            assert_eq!(initial, state(&scene));
            assert_eq!(scene.events.active.unwrap().since, event.since);
            assert!((scene.eyes[0].anatomy.radius / next.cols as f32 - ratio).abs() < 0.005);
            scene.draw(6., None);
        }
    }
    #[test]
    fn migration_keeps_the_entity_seed_between_scenes() {
        let art = Options::default().settings().unwrap().art;
        let view = View::new(135, 65, 0, 0);
        let mut left = Scene::new(view, art.clone(), 27, true, None);
        let mut right = Scene::new(view, art, 83, true, None);
        left.start_event(EventKind::Migration, 0., true, false);
        let Pulse::Migration(seed) = left.outgoing.unwrap() else {
            panic!("missing identity");
        };
        right.receive_migration(seed, 1.);
        assert_eq!(
            left.eyes
                .iter()
                .find(|eye| eye.role == Role::Departure)
                .unwrap()
                .seed,
            seed
        );
        assert_eq!(
            right
                .eyes
                .iter()
                .find(|eye| eye.role == Role::Arrival)
                .unwrap()
                .seed,
            seed
        );
    }
    #[test]
    fn ultra_only_braille_and_stable_dirty_frame() {
        let mut art = Options::default().settings().unwrap().art;
        art.detail = crate::config::Detail::Ultra;
        art.renderer = crate::config::RendererKind::Microdot;
        let mut s = Scene::new(View::new(150, 65, 750, 715), art, 63, true, None);
        s.step(3., 0.03, Some(Point::new(70., 30.)));
        let (_, stats) = s.draw(3., None);
        assert!(stats.changed > 200);
        let check = |cell: &crate::render::Cell| {
            *cell == crate::render::Cell::EMPTY
                || (0x2801..=0x28ff).contains(&(cell.glyph() as u32))
        };
        assert!(s.tissue.map.iter().all(check));
        assert!(s.eyes.iter().flat_map(|e| &e.anatomy.cells).all(check));
        assert_eq!(s.draw(3., None).1.bytes, 0);
        assert!(s.main_cells().1 > s.main_cells().0);
    }
    #[test]
    fn reproducible_event_frames() {
        fn frame(seed: u64, kind: EventKind) -> Vec<u8> {
            let art = Options::default().settings().unwrap().art;
            let mut scene = Scene::new(View::new(125, 58, 0, 0), art, seed, true, None);
            scene.start_event(kind, 0., true, false);
            for frame in 0..81 {
                scene.step(frame as f32 / 20., 0.05, Some(Point::new(80., 27.)));
                scene.draw(frame as f32 / 20., None);
            }
            scene.capture()
        }
        assert_eq!(
            frame(28, EventKind::Infection),
            frame(28, EventKind::Infection)
        );
        assert_ne!(
            frame(28, EventKind::Infection),
            frame(28, EventKind::Fracture)
        );
    }
    #[test]
    fn all_events_and_tiny_view() {
        let mut art = Options::default().settings().unwrap().art;
        art.ascii = true;
        for &event in EventKind::ALL {
            let mut s = Scene::new(View::new(84, 37, 0, 0), art.clone(), 63, true, None);
            s.start_event(event, 0., true, false);
            assert_eq!(s.events.active.unwrap().kind, event);
            for t in [0.0, 0.72, 4.8, 16.0, 34.0] {
                s.step(t, 0.03, Some(Point::new(60., 12.)));
                let (frame, _) = s.draw(t, None);
                assert!(frame.is_ascii());
            }
            s.update_layout(View::new(2, 1, 0, 0), art.clone());
            s.step(36., 0.1, None);
            assert!(s.draw(36., Some("EYE")).0.is_ascii());
        }
    }

    #[test]
    fn every_event_is_supported_by_microdot() {
        let mut art = Options::default().settings().unwrap().art;
        art.profile = Profile::Abomination;
        art.detail = crate::config::Detail::Ultra;
        art.renderer = crate::config::RendererKind::Microdot;
        for &event in EventKind::ALL {
            let mut scene = Scene::new(View::new(92, 43, 460, 473), art.clone(), 8257, true, None);
            scene.start_event(event, 0., true, false);
            let duration = scene.events.active.unwrap().duration;
            for t in [0., duration * 0.33, duration * 0.60, duration * 0.92] {
                scene.step(t, 0.1, Some(Point::new(53., 23.)));
                scene.draw(t, None);
                assert!(
                    scene
                        .eyes
                        .iter()
                        .flat_map(|e| &e.anatomy.cells)
                        .all(|&cell| cell == crate::render::Cell::EMPTY
                            || (0x2801..=0x28ff).contains(&(cell.glyph() as u32)))
                );
            }
        }
    }
    #[test]
    fn visible_observer_follows_the_mouse() {
        let mut art = Options::default().settings().unwrap().art;
        art.ascii = true;
        let mut scene = Scene::new(View::new(135, 65, 0, 0), art, 29, true, None);
        for frame in 0..39 {
            let t = frame as f32 / 30.;
            scene.step(t, 1. / 30., Some(Point::new(28., 27.)));
        }
        assert!(scene.eyes[0].brain.pose.gaze.x < -0.19);
        for frame in 39..69 {
            let t = frame as f32 / 30.;
            scene.step(t, 1. / 30., Some(Point::new(109., 30.)));
        }
        assert!(scene.eyes[0].brain.pose.gaze.x > 0.17);
        assert!(scene.draw(2.3, None).1.changed > 240);
        assert_eq!(scene.renderer.hit(67, 31), 1);
    }
}
