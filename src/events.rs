use crate::{config::EventKind, geom::Rng};

#[derive(Clone, Copy)]
pub struct Active {
    pub kind: EventKind,
    pub since: f32,
    pub duration: f32,
    pub peer: u16,
    pub received: bool,
}
impl Active {
    pub fn age(self, now: f32) -> f32 {
        (now - self.since).max(0.)
    }
    pub fn progress(self, now: f32) -> f32 {
        (self.age(now) / self.duration).clamp(0., 1.)
    }
}

pub struct Events {
    pub active: Option<Active>,
    cooldowns: [f32; EventKind::ALL.len()],
    next: f32,
}
impl Events {
    pub fn new(now: f32, intensity: f32, rng: &mut Rng) -> Self {
        Self {
            active: None,
            cooldowns: [0.; EventKind::ALL.len()],
            next: now + Self::gap(intensity, rng),
        }
    }
    fn gap(intensity: f32, rng: &mut Rng) -> f32 {
        53. + -rng.between(0.011, 0.99).ln() * 155. / intensity.max(0.12)
    }
    fn timing(event: EventKind) -> (f32, f32, f32) {
        // Base duration, cooldown in seconds, relative chance after the cooldown.
        match event {
            EventKind::Stare => (6.7, 180., 1.00),
            EventKind::Awakening => (16.0, 700., 0.43),
            EventKind::Intruder => (13.3, 1150., 0.26),
            EventKind::Infection => (14.0, 990., 0.31),
            EventKind::Fracture => (9.7, 410., 0.56),
            EventKind::Silence => (9.8, 275., 0.63),
            EventKind::WrongBlink => (1.6, 225., 0.75),
            EventKind::Impostor => (16.2, 655., 0.42),
            EventKind::Witness => (31.5, 1300., 0.21),
            EventKind::Nest => (19.4, 1150., 0.22),
            EventKind::Refusal => (13.2, 365., 0.54),
            EventKind::WatcherBehind => (9.5, 1420., 0.18),
            EventKind::Pulse => (7.2, 235., 0.67),
            EventKind::Hollow => (8.4, 350., 0.43),
            EventKind::Migration => (11.5, 3600., 0.062),
            EventKind::ImpossibleBlink => (2.5, 520., 0.35),
            EventKind::InternalObserver => (20., 1300., 0.30),
            EventKind::Horizon => (26., 2100., 0.16),
            EventKind::WrongDirection => (19., 740., 0.36),
            EventKind::Retreat => (23., 900., 0.28),
            EventKind::SecondLayer => (26., 1500., 0.21),
            EventKind::Replacement => (19., 2000., 0.18),
            EventKind::InwardGaze => (21., 1050., 0.29),
            EventKind::Nesting => (32., 1800., 0.18),
            EventKind::DeadReflection => (23., 1250., 0.26),
            EventKind::Unblinking => (74., 1500., 0.17),
            EventKind::PupilFracture => (16., 1050., 0.27),
            EventKind::FalseDarkness => (33., 1600., 0.19),
            EventKind::Imitation => (25., 1250., 0.25),
            EventKind::SlowTurn => (37., 930., 0.25),
            EventKind::Absence => (24., 1650., 0.17),
            EventKind::TheOrganism => (47., 4500., 0.046),
            EventKind::AnatomicalParadox => (13., 1550., 0.21),
            EventKind::DeepPupil => (23., 1140., 0.26),
            EventKind::PeripheralEntity => (30., 1600., 0.17),
        }
    }
    pub fn tick(
        &mut self,
        now: f32,
        intensity: f32,
        peers: usize,
        rng: &mut Rng,
    ) -> Option<EventKind> {
        if self
            .active
            .is_some_and(|event| now < event.since + event.duration)
        {
            return None;
        }
        self.active = None;
        if intensity <= 0. || now < self.next {
            return None;
        }
        self.next = now + Self::gap(intensity, rng);
        let mut choices = [0.0; EventKind::ALL.len()];
        let mut total = 0.;
        for (i, &event) in EventKind::ALL.iter().enumerate() {
            if now < self.cooldowns[i]
                || (event == EventKind::Migration && (peers == 0 || now < 1200.))
                || (event == EventKind::TheOrganism && now < 900.)
            {
                continue;
            }
            let weight = Self::timing(event).2;
            choices[i] = weight;
            total += weight;
        }
        if total == 0. {
            return None;
        }
        let mut select = rng.between(0., total);
        for (i, weight) in choices.into_iter().enumerate() {
            if weight == 0. {
                continue;
            }
            if select < weight {
                return Some(EventKind::ALL[i]);
            }
            select -= weight;
        }
        None
    }
    pub fn start(
        &mut self,
        kind: EventKind,
        now: f32,
        peer: u16,
        received: bool,
        forced: bool,
        rng: &mut Rng,
    ) {
        let (duration, cooldown, _) = Self::timing(kind);
        self.cooldowns[kind as usize] = now + cooldown;
        self.active = Some(Active {
            kind,
            since: now,
            duration: duration
                * if forced || received {
                    1.
                } else {
                    rng.between(0.86, 1.20)
                },
            peer,
            received,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_overlap_and_cooldown() {
        let mut rng = Rng(8);
        let mut events = Events::new(0., 1., &mut rng);
        events.start(EventKind::Stare, 1., 0, false, true, &mut rng);
        assert!(events.tick(2., 1., 2, &mut rng).is_none());
        events.tick(10., 1., 2, &mut rng);
        assert!(events.active.is_none() && events.cooldowns[0] > 110.);
    }
}
