//! Lightweight, deterministic-session atmosphere controller. Evaluation is infrequent;
//! all heavy rendering remains in the scene on dirty regions.
use crate::geom::{Rng, mix};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Dormant,
    Observation,
    Curiosity,
    Unease,
    Tension,
    Manifestation,
    Aftermath,
}

pub struct Director {
    pub phase: Phase,
    until: f32,
    poll_at: f32,
    pub tension: f32,
    pub evolution: f32,
    mutation_at: f32,
}
impl Director {
    pub fn new(rng: &mut Rng) -> Self {
        Self {
            phase: Phase::Observation,
            until: rng.between(25., 80.),
            poll_at: 0.,
            tension: 0.12,
            evolution: 0.,
            mutation_at: rng.between(310., 790.),
        }
    }
    pub fn begin_event(&mut self, now: f32, duration: f32) {
        self.phase = Phase::Manifestation;
        self.until = now + duration;
    }
    pub fn tick(&mut self, now: f32, still: f32, arousal: f32, horror: f32, rng: &mut Rng) {
        if now < self.poll_at {
            return;
        }
        self.poll_at = now + 0.73;
        let drive = match self.phase {
            Phase::Dormant => 0.03,
            Phase::Observation => 0.17,
            Phase::Curiosity => 0.33,
            Phase::Unease => 0.53,
            Phase::Tension => 0.82,
            Phase::Manifestation => 1.,
            Phase::Aftermath => 0.16,
        };
        self.tension = mix(self.tension, drive * (0.32 + 0.68 * horror), 0.12);
        if now < self.until {
            return;
        }
        let r = rng.unit();
        self.phase = match self.phase {
            Phase::Dormant => {
                if arousal > 0.25 || r < 0.38 {
                    Phase::Observation
                } else {
                    Phase::Dormant
                }
            }
            Phase::Observation => {
                if still > 35. && r < 0.45 {
                    Phase::Dormant
                } else if r < 0.49 {
                    Phase::Curiosity
                } else if r < 0.49 + 0.19 * horror {
                    Phase::Unease
                } else {
                    Phase::Observation
                }
            }
            Phase::Curiosity => {
                if still > 20. && r < 0.3 {
                    Phase::Dormant
                } else if r < 0.58 * horror {
                    Phase::Unease
                } else {
                    Phase::Observation
                }
            }
            Phase::Unease => {
                if r < 0.49 * horror {
                    Phase::Tension
                } else {
                    Phase::Observation
                }
            }
            Phase::Tension => {
                if r < 0.24 {
                    Phase::Unease
                } else {
                    Phase::Aftermath
                }
            }
            Phase::Manifestation => Phase::Aftermath,
            Phase::Aftermath => {
                if still > 30. && r < 0.55 {
                    Phase::Dormant
                } else {
                    Phase::Observation
                }
            }
        };
        self.until = now
            + match self.phase {
                Phase::Dormant => rng.between(22., 95.),
                Phase::Observation => rng.between(23., 95.),
                Phase::Curiosity => rng.between(17., 45.),
                Phase::Unease => rng.between(13., 42.),
                Phase::Tension => rng.between(17., 60.),
                Phase::Manifestation => 8.,
                Phase::Aftermath => rng.between(35., 115.),
            };
    }
    pub fn event_intensity(&self, intensity: f32) -> f32 {
        let scale = match self.phase {
            Phase::Dormant | Phase::Aftermath => 0.,
            Phase::Observation => 0.18,
            Phase::Curiosity => 0.42,
            Phase::Unease => 0.72,
            Phase::Tension => 1.,
            Phase::Manifestation => 0.,
        };
        intensity * scale
    }
    pub fn activity(&self) -> f32 {
        match self.phase {
            Phase::Dormant => 0.24,
            Phase::Observation => 0.77,
            Phase::Curiosity => 1.,
            Phase::Unease => 0.72,
            Phase::Tension => 0.47,
            Phase::Manifestation => 0.85,
            Phase::Aftermath => 0.45,
        }
    }
    pub fn blink_tempo(&self) -> f32 {
        if self.phase == Phase::Tension {
            0.32
        } else {
            (0.65 + 0.5 * self.activity()).clamp(0.35, 1.15)
        }
    }
    pub fn mutation_due(&mut self, now: f32, chance: f32, rng: &mut Rng) -> bool {
        if now < self.mutation_at {
            return false;
        }
        self.mutation_at = now + rng.between(270., 970.);
        if rng.chance(chance * (0.26 + 0.64 * self.tension)) {
            self.evolution = (self.evolution + rng.between(0.055, 0.23)).min(1.);
            true
        } else {
            self.evolution *= 0.73;
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_session_is_bounded_and_can_return_to_normal() {
        let mut rng = Rng(8257);
        let mut d = Director::new(&mut rng);
        let mut seen = [false; 7];
        for t in 0..7200 {
            let now = t as f32;
            let quiet = if (t / 170) % 3 == 0 { 60. } else { 2. };
            let activity = if quiet > 20. { 0. } else { 0.72 };
            if t == 300 {
                d.begin_event(now, 12.);
            }
            d.tick(now, quiet, activity, 0.97, &mut rng);
            d.mutation_due(now, 0.82, &mut rng);
            assert!((0.0..=1.0).contains(&d.evolution));
            seen[d.phase as usize] = true;
        }
        assert!(seen[Phase::Manifestation as usize]);
        assert!(seen[Phase::Aftermath as usize]);
        assert!(seen[Phase::Observation as usize]);
        assert!(seen.iter().filter(|&&s| s).count() >= 5);
    }
}
