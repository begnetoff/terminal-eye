use crate::{
    anatomy::Pose,
    config::Archetype,
    geom::{Point, Rng, bell, mix, smooth},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Watching,
    Curious,
    Alert,
    Irritated,
    Stupor,
    Exhausted,
    Excited,
    Asleep,
    Anomaly,
}
impl Mood {
    // response, aperture, dilation, interval between blinks
    pub fn parameters(self) -> (f32, f32, f32, f32) {
        match self {
            Self::Watching => (9.3, 0.00, 0.61, 1.00),
            Self::Curious => (12.1, -0.05, 0.67, 0.84),
            Self::Alert => (16.0, -0.08, 0.49, 0.46),
            Self::Irritated => (10.1, 0.18, 0.53, 0.61),
            Self::Stupor => (6.2, 0.04, 0.69, 2.38),
            Self::Exhausted => (5.0, 0.32, 0.73, 0.71),
            Self::Excited => (19.0, -0.04, 0.72, 0.61),
            Self::Asleep => (2.2, 0.87, 0.76, 4.60),
            Self::Anomaly => (10.8, 0.15, 0.78, 1.17),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Target {
    Cursor,
    Observer,
    Other(u16),
    Point(Point),
    Outward(Point),
    Direct,
    Remote,
}

#[derive(Clone, Copy)]
pub struct Temper {
    pub curious: f32,
    nerve: f32,
    response: f32,
    pub follow: f32,
    pub peer_bias: f32,
    blink: f32,
    pub attention: f32,
    activity: f32,
    pub sync: f32,
    pub anomalous: f32,
}
impl Temper {
    fn new(kind: Archetype, rng: &mut Rng, horror: f32) -> Self {
        let mut t = Self {
            curious: rng.between(0.36, 0.86),
            nerve: rng.between(0.2, 0.77),
            response: rng.between(0.73, 1.21),
            follow: rng.between(0.29, 0.85),
            peer_bias: rng.between(0.11, 0.60),
            blink: rng.between(0.64, 1.39),
            attention: rng.between(2.2, 10.5),
            activity: rng.between(0.44, 0.91),
            sync: rng.between(0.25, 0.78),
            anomalous: horror * rng.between(0.61, 1.),
        };
        match kind {
            Archetype::Observer => {
                t.follow = 0.86;
                t.attention *= 1.4;
                t.peer_bias = 0.28;
            }
            Archetype::Parasite => {
                t.nerve = 0.94;
                t.response *= 1.43;
                t.peer_bias = 0.87;
                t.attention *= 0.54;
            }
            Archetype::Blind => {
                t.follow = 0.16;
                t.response *= 0.43;
                t.attention *= 2.6;
            }
            Archetype::Hidden => {
                t.blink *= 1.5;
                t.nerve = 0.84;
            }
            Archetype::Broken => {
                t.nerve = 0.83;
                t.activity = 0.77;
                t.anomalous = 0.96;
            }
            Archetype::Dead => {
                t.follow = 0.;
                t.activity = 0.;
                t.response = 0.14;
                t.attention *= 5.;
            }
            Archetype::Colony => {
                t.sync = 0.92;
                t.peer_bias = 0.62;
            }
            Archetype::FalseEye => {
                t.response *= 0.70;
                t.attention *= 1.7;
            }
            Archetype::Hybrid => {
                t.nerve = 0.91;
                t.anomalous *= 1.12;
            }
        }
        t
    }
}

#[derive(Default)]
pub struct Mouse {
    pub position: Option<Point>,
    pub velocity: Point,
    pub speed: f32,
    pub repeated: f32,
    pub still: f32,
    previous_move: f32,
    recent: Point,
}
impl Mouse {
    pub fn update(&mut self, point: Option<Point>, now: f32, dt: f32) {
        let shift = if let (Some(old), Some(next)) = (self.position, point) {
            next - old
        } else {
            Point::ZERO
        };
        let length = shift.length();
        if length > 0.19 {
            let elapsed = (now - self.previous_move).clamp(0.025, 0.35);
            let reversal = (shift.x * self.recent.x + shift.y * self.recent.y) < -0.12;
            self.repeated =
                (self.repeated * 0.9 + if reversal { 0.18 } else { -0.012 }).clamp(0., 1.);
            self.recent = shift;
            self.velocity = self.velocity.mix(shift * elapsed.recip(), 0.46);
            if self.velocity.length() > 1100. {
                self.velocity = self.velocity * (1100. / self.velocity.length());
            }
            self.previous_move = now;
        } else {
            self.velocity = self.velocity * (-7.0 * dt).exp();
            self.repeated *= (-0.16 * dt).exp();
        }
        self.position = point;
        self.speed = self.velocity.length();
        self.still = (now - self.previous_move).max(0.);
    }
}

pub struct Life {
    pub birth: f32,
    pub lifetime: f32,
    pub pace: f32,
    pub dismissed: Option<f32>,
    mature: bool,
}
impl Life {
    pub fn new(kind: Archetype, now: f32, rng: &mut Rng, mature: bool) -> Self {
        let lifetime = match kind {
            Archetype::Observer => f32::INFINITY,
            Archetype::Dead => rng.between(110., 245.),
            Archetype::Hidden | Archetype::FalseEye => rng.between(17., 54.),
            _ => rng.between(32., 154.),
        };
        Self {
            birth: now,
            lifetime,
            pace: rng.between(0.77, 1.44),
            dismissed: None,
            mature,
        }
    }
    pub fn age(&self, now: f32) -> f32 {
        (now - self.birth).max(0.)
    }
    pub fn dismiss(&mut self, now: f32) {
        self.dismissed.get_or_insert(now);
    }
    pub fn ended(&self, now: f32) -> bool {
        self.dismissed.is_some_and(|start| now - start > 1.70) || self.age(now) > self.lifetime
    }
    pub fn envelope(&self, now: f32, kind: Archetype) -> (f32, f32, f32, f32, f32) {
        let age = self.age(now);
        let delay = if kind == Archetype::FalseEye { 1.8 } else { 0. };
        let phase = if self.mature {
            8.
        } else {
            (age - delay) / self.pace
        };
        let formed = smooth(-0.32, 2.1, phase);
        let born = self.mature || age > 0. || now >= self.birth;
        let alpha = if born {
            0.23 * smooth(0., 1.6, age) + 0.77 * smooth(0.60, 3.7, phase)
        } else {
            0.
        };
        let lid = 1. - smooth(1.82, 5.2, phase)
            + 0.032 * bell((phase - 3.37) / 0.18) * (phase * 36.).sin();
        let elderly = if self.lifetime.is_finite() {
            smooth(self.lifetime - 12., self.lifetime, age)
        } else {
            0.
        };
        let death = if kind == Archetype::Dead {
            (0.65 + age * 0.002).min(0.97)
        } else {
            elderly * 0.82
        };
        let mut closing = elderly;
        let mut fade = 1. - elderly * 0.93;
        if let Some(time) = self.dismissed {
            let since = now - time;
            closing = closing.max(smooth(0., 0.48, since));
            fade *= 1. - smooth(0.30, 1.70, since);
        }
        (
            formed,
            if self.mature { fade } else { alpha * fade },
            lid.max(closing).clamp(0., 1.),
            death,
            phase,
        )
    }
}

pub struct Brain {
    pub kind: Archetype,
    pub temper: Temper,
    pub mood: Mood,
    pub target: Target,
    pub attention_until: f32,
    mood_until: f32,
    next_blink: f32,
    blink_start: f32,
    blink_length: f32,
    partial: f32,
    next_micro: f32,
    micro_start: f32,
    micro: Point,
    gaze: Point,
    velocity: Point,
    pupil: f32,
    pub pose: Pose,
    pub rng: Rng,
    pub revived_until: f32,
    double_blink: bool,
    arousal: f32,
    frozen: bool,
    ambient_activity: f32,
    blink_tempo: f32,
}
impl Brain {
    pub fn new(kind: Archetype, seed: u64, now: f32, horror: f32) -> Self {
        let mut rng = Rng(seed);
        let temper = Temper::new(kind, &mut rng, horror);
        let initial = if kind == Archetype::Observer {
            Target::Cursor
        } else {
            Target::Direct
        };
        Self {
            kind,
            temper,
            mood: Mood::Watching,
            target: initial,
            attention_until: now + rng.between(3.1, 8.7),
            mood_until: now + rng.between(4.7, 11.),
            next_blink: now + rng.between(3.0, 7.6),
            blink_start: -99.,
            blink_length: 0.48,
            partial: 1.,
            next_micro: now + rng.between(0.78, 3.1),
            micro_start: -0.5,
            micro: Point::ZERO,
            gaze: Point::ZERO,
            velocity: Point::ZERO,
            pupil: 0.61,
            pose: Pose::default(),
            rng,
            revived_until: -1.,
            double_blink: false,
            arousal: 0.,
            frozen: false,
            ambient_activity: 1.,
            blink_tempo: 1.,
        }
    }
    pub fn atmosphere(&mut self, active: f32, blink: f32) {
        self.ambient_activity = active.clamp(0.12, 1.4);
        self.blink_tempo = blink.clamp(0.2, 1.5);
    }
    pub fn blink(&mut self, now: f32, degree: f32) {
        self.blink_start = now;
        self.partial = degree;
        self.blink_length = self.rng.between(0.37, 0.55)
            * if self.kind == Archetype::Broken {
                1.37
            } else {
                1.
            };
        self.next_blink = now
            + self.blink_length
            + self.rng.between(3.9, 9.7) * self.mood.parameters().3 * self.temper.blink
                / self.blink_tempo;
    }
    pub fn blinking(&self, now: f32) -> bool {
        now - self.blink_start < self.blink_length && now >= self.blink_start
    }

    pub fn assessment(&mut self, now: f32, mouse: &Mouse, life: &Life, near: f32) {
        if self.kind == Archetype::Dead && now > self.revived_until {
            if now > self.mood_until {
                self.mood_until = now + self.rng.between(33., 102.);
                if life.age(now) > 30. && self.rng.chance(self.temper.anomalous * 0.14) {
                    self.revived_until = now + self.rng.between(1.3, 3.5);
                }
            }
            return;
        }
        if mouse.speed > 118. && self.arousal < 0.5 && now + 1.1 > self.mood_until {
            self.mood_until = now;
        }
        if now < self.mood_until {
            return;
        }
        let roll = self.rng.unit();
        let mood = if mouse.still > 47. && roll < 0.83 {
            Mood::Asleep
        } else if mouse.still > 18. && roll < 0.61 {
            Mood::Exhausted
        } else if mouse.repeated > 0.6 && roll < 0.66 {
            Mood::Irritated
        } else if mouse.speed > 110. {
            if roll < 0.76 {
                Mood::Alert
            } else {
                Mood::Excited
            }
        } else if near > 0.6 && roll < self.temper.curious {
            Mood::Curious
        } else if roll < 0.037 * self.temper.anomalous {
            Mood::Anomaly
        } else if roll < 0.16 {
            Mood::Stupor
        } else if roll < 0.37 {
            Mood::Curious
        } else {
            Mood::Watching
        };
        if mood == Mood::Stupor {
            self.target = Target::Direct;
            self.attention_until = now + self.rng.between(1.5, 4.7);
        }
        self.mood = mood;
        self.mood_until = now + self.rng.between(4.8, 14.8);
        self.arousal = (mouse.speed / 150.).min(1.);
    }

    pub fn animate(
        &mut self,
        now: f32,
        dt: f32,
        desired: Point,
        life: &Life,
        force_still: bool,
        aura: f32,
    ) {
        let (response, aperture, pupil, _) = self.mood.parameters();
        let (formation, opacity, birth_lids, death, phase) = life.envelope(now, self.kind);
        let alive = self.kind != Archetype::Dead || now <= self.revived_until;
        let dt = dt.clamp(0., 0.24);
        if alive && !force_still {
            if now >= self.next_micro {
                self.micro = Point::new(
                    self.rng.between(-0.040, 0.040),
                    self.rng.between(-0.029, 0.029),
                ) * self.temper.activity
                    * self.ambient_activity;
                self.micro_start = now;
                self.next_micro = now
                    + self.rng.between(0.67, 4.4)
                        / ((0.7 + self.temper.nerve * 0.44) * self.ambient_activity);
            }
            let target = desired + self.micro * bell((now - self.micro_start - 0.04) / 0.102);
            // Critically damped pursuit in closed form, stable even after an idle period.
            let spring = response * self.temper.response * (0.58 + 0.42 * self.ambient_activity);
            let decay = (-spring * dt).exp();
            let displacement = self.gaze - target;
            let rate = self.velocity + displacement * spring;
            self.gaze = target + (displacement + rate * dt) * decay;
            self.velocity = (self.velocity - rate * (spring * dt)) * decay;
            self.frozen = false;
        } else if !self.frozen {
            self.velocity = Point::ZERO;
            self.frozen = true;
        }
        if now >= self.next_blink && alive && !force_still {
            let small = self.rng.chance(0.20 + 0.15 * self.temper.nerve);
            let n = if small {
                self.rng.between(0.32, 0.83)
            } else {
                1.
            };
            self.blink(now, n);
            if !self.double_blink && self.rng.chance(0.12 * self.temper.nerve) {
                self.next_blink = now + self.blink_length + 0.09;
                self.double_blink = true;
            } else {
                self.double_blink = false;
            }
        }
        let t = (now - self.blink_start) / self.blink_length;
        let blink = smooth(0., 0.23, t) * (1. - smooth(0.32, 1.0, t)) * self.partial;
        let lower_blink = smooth(0.05, 0.29, t) * (1. - smooth(0.36, 0.92, t)) * self.partial;
        let pulse = if alive && !force_still {
            0.017 * self.ambient_activity * (now * 1.30 + self.life_phase()).sin()
        } else {
            0.
        };
        let p = (pupil + pulse - 0.076 * self.arousal
            + 0.045 * aura
            + 0.074 * (1. - smooth(2.6, 6.3, phase)))
        .clamp(0.41, 0.82);
        if !force_still && alive {
            self.pupil = mix(self.pupil, p, 1. - (-4.3 * dt).exp());
        }
        let nerve = self.temper.nerve;
        let ripple = if !force_still && alive {
            let age = life.age(now);
            let t = (age + self.life_phase()).rem_euclid(7.9) - 6.8;
            bell(t / 0.13) * (age * (32. + 4. * nerve)).sin() * nerve
        } else {
            0.
        };
        self.arousal *= (-0.27 * dt).exp();
        self.pose = Pose {
            gaze: self.gaze,
            pupil: self.pupil,
            formation,
            opacity,
            upper: birth_lids.max((aperture + blink + ripple * 0.032).max(0.)),
            lower: birth_lids.max((aperture * 0.61 + lower_blink + ripple * 0.027).max(0.)),
            strain: ripple * 0.48,
            death,
            fracture: 0.,
            ghost: 0.,
            membrane: 0.,
            internal: 0.,
            depth: 0.,
            reflection: 0.,
            age: 0.,
            drift: if force_still {
                self.pose.drift
            } else {
                now * (0.38 + 0.15 * self.temper.activity)
            },
        };
    }
    fn life_phase(&self) -> f32 {
        self.temper.curious * 17.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn growth_blink_and_death() {
        let mut rng = Rng(30);
        let mut life = Life::new(Archetype::Parasite, 1., &mut rng, false);
        let mut brain = Brain::new(Archetype::Parasite, 12, 1., 0.8);
        brain.animate(1.15, 0.15, Point::ZERO, &life, false, 0.);
        assert!(brain.pose.formation < 0.5 && brain.pose.upper > 0.9);
        brain.blink(9., 1.);
        brain.animate(9.15, 0.15, Point::new(0.3, 0.07), &life, false, 0.);
        assert!(brain.pose.upper > 0.75);
        brain.animate(10.2, 0.15, Point::new(0.3, 0.07), &life, false, 0.);
        assert!(brain.pose.upper < 0.2 && brain.pose.gaze.x > 0.15);
        life.dismiss(12.);
        assert!(!life.ended(12.9));
        assert!(life.ended(14.));
    }

    #[test]
    fn ageless_observer_has_finite_opacity() {
        let mut rng = Rng(2);
        let life = Life::new(Archetype::Observer, 0., &mut rng, true);
        let (shape, opacity, lid, death, _) = life.envelope(10_000., Archetype::Observer);
        assert_eq!((shape, opacity, lid, death), (1., 1., 0., 0.));
    }
}
