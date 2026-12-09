use std::{path::PathBuf, str::FromStr};

macro_rules! names {
    ($kind:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $kind { $($variant),+ }
        impl $kind {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }
        }
        impl FromStr for $kind {
            type Err = String;
            fn from_str(input: &str) -> Result<Self, String> {
                let value = input.trim().to_ascii_lowercase().replace('_', "-");
                Self::ALL.iter().copied().find(|kind| kind.name() == value)
                    .ok_or_else(|| format!("Неизвестное значение {}: {input}", stringify!($kind)))
            }
        }
    };
}
names!(Profile {
    Lurker => "lurker", Organism => "organism", Nightmare => "nightmare",
    Abyss => "abyss", Colony => "colony", Minimal => "minimal", Abomination => "abomination",
});
names!(Detail { Low => "low", Balanced => "balanced", High => "high", Extreme => "extreme", Ultra => "ultra" });
names!(RendererKind { Ascii => "ascii", Microdot => "microdot" });
names!(Palette { Natural => "natural", Ash => "ash", Amber => "amber", Teal => "teal", Violet => "violet" });
names!(Archetype {
    Observer => "observer", Parasite => "parasite", Blind => "blind", Hidden => "hidden",
    Broken => "broken", Dead => "dead", Colony => "colony", FalseEye => "false-eye", Hybrid => "hybrid",
});
names!(EventKind {
    Stare => "stare", Awakening => "awakening", Intruder => "intruder", Infection => "infection",
    Fracture => "fracture", Silence => "silence", WrongBlink => "wrong-blink", Impostor => "impostor",
    Witness => "witness", Nest => "nest", Refusal => "refusal", WatcherBehind => "watcher-behind",
    Pulse => "pulse", Hollow => "hollow", Migration => "migration",
    ImpossibleBlink => "impossible-blink", InternalObserver => "internal-observer",
    Horizon => "horizon", WrongDirection => "wrong-direction", Retreat => "retreat",
    SecondLayer => "second-layer", Replacement => "replacement", InwardGaze => "inward-gaze",
    Nesting => "nesting", DeadReflection => "dead-reflection", Unblinking => "unblinking",
    PupilFracture => "pupil-fracture", FalseDarkness => "false-darkness", Imitation => "imitation",
    SlowTurn => "slow-turn", Absence => "absence", TheOrganism => "organism",
    AnatomicalParadox => "anatomical-paradox", DeepPupil => "deep-pupil",
    PeripheralEntity => "peripheral-entity",
});

impl Detail {
    pub fn font(self) -> f32 {
        match self {
            Self::Low => 10.0,
            Self::Balanced => 7.0,
            Self::High => 5.0,
            Self::Extreme | Self::Ultra => 4.0,
        }
    }
    pub fn level(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Debug)]
pub struct Art {
    pub profile: Profile,
    pub detail: Detail,
    pub eyes: usize,
    pub spawn: f32,
    pub horror: f32,
    pub events: f32,
    pub tissue: f32,
    pub contrast: f32,
    pub anatomy: f32,
    pub palette: Palette,
    pub ascii: bool,
    pub renderer: RendererKind,
    pub darkness: f32,
    pub mutation: f32,
    pub activity: f32,
}
impl Art {
    pub fn microdot(&self) -> bool {
        self.renderer == RendererKind::Microdot && !self.ascii
    }
}
#[derive(Clone, Debug)]
pub struct Settings {
    pub art: Art,
    pub font: f32,
    pub fps: u32,
    pub global: bool,
    pub sync: bool,
    pub sync_events: bool,
    pub eco: bool,
}
#[derive(Default, Debug)]
pub struct Options {
    pub window: bool,
    pub keep_font: bool,
    pub diagnostics: bool,
    pub benchmark: bool,
    pub broker: bool,
    pub help: bool,
    pub capture: Option<PathBuf>,
    pub metrics: Option<PathBuf>,
    pub event: Option<EventKind>,
    pub archetype: Option<Archetype>,
    pub seed: Option<u64>,
    pub frames: Option<usize>,
    pub size: Option<(usize, usize)>,
    pub at: Option<f32>,
    values: Vec<(String, String)>,
}

fn num<T>(name: &str, text: &str, low: T, high: T) -> Result<T, String>
where
    T: FromStr + PartialOrd + std::fmt::Display,
{
    let value: T = text
        .parse()
        .map_err(|_| format!("{name}: неверное число {text}"))?;
    if value >= low && value <= high {
        Ok(value)
    } else {
        Err(format!("{name}: ожидается {low}–{high}"))
    }
}
fn flag(name: &str, value: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("{name}: ожидается true или false")),
    }
}

impl Options {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut opts = Self::default();
        let config = if let Some(index) = args.iter().position(|s| s == "--config") {
            Some(PathBuf::from(
                args.get(index + 1).ok_or("Нужен путь после --config")?,
            ))
        } else {
            std::env::var_os("EYE_CONFIG")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::current_exe().ok().and_then(|exe| {
                        exe.ancestors()
                            .skip(1)
                            .take(3)
                            .map(|folder| folder.join("eye.conf"))
                            .find(|path| path.is_file())
                    })
                })
        };
        let source = if let Some(path) = config {
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?
        } else {
            include_str!("../eye.conf").to_owned()
        };
        for (number, line) in source.lines().enumerate() {
            let line = line.split('#').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| format!("eye.conf, строка {}", number + 1))?;
            opts.value(key.trim(), value.trim())?;
        }

        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let key = arg
                .strip_prefix("--")
                .ok_or_else(|| format!("Неизвестный аргумент: {arg}"))?;
            match key {
                "help" => opts.help = true,
                "window" => opts.window = true,
                "keep-font" => opts.keep_font = true,
                "benchmark" => opts.benchmark = true,
                "diagnostics" => opts.diagnostics = true,
                "broker" => opts.broker = true,
                "ascii" => opts.value("ascii", "true")?,
                "no-global-cursor" => opts.value("global_cursor", "false")?,
                "no-sync" => opts.value("sync", "false")?,
                "sync-events" => opts.value("sync_events", "true")?,
                "no-eco" => opts.value("eco", "false")?,
                _ => {
                    let value = args
                        .next()
                        .ok_or_else(|| format!("Нужно значение после {arg}"))?;
                    match key {
                        "config" => {}
                        "event" => opts.event = Some(value.parse()?),
                        "archetype" => opts.archetype = Some(value.parse()?),
                        "capture" => opts.capture = Some(value.into()),
                        "metrics" => opts.metrics = Some(value.into()),
                        "frames" => opts.frames = Some(num("frames", value, 1, 100_000)?),
                        "size" => {
                            let (c, r) =
                                value.split_once('x').ok_or("Размер задаётся как 160x58")?;
                            opts.size = Some((
                                num("cols", c, 1, crate::geom::MAX_COLS)?,
                                num("rows", r, 1, crate::geom::MAX_ROWS)?,
                            ));
                        }
                        "at" => opts.at = Some(num("at", value, 0., 7200.)?),
                        _ => opts.value(&key.replace('-', "_"), value)?,
                    }
                }
            }
        }
        opts.settings()?;
        Ok(opts)
    }

    fn value(&mut self, key: &str, value: &str) -> Result<(), String> {
        let key = if key == "resolution" { "font" } else { key };
        match key {
            "seed" => self.seed = Some(num("seed", value, 0, u64::MAX)?),
            "profile" | "detail" | "font" | "fps" | "eyes" | "spawn" | "horror" | "events"
            | "tissue" | "contrast" | "anatomy" | "palette" | "global_cursor" | "sync"
            | "sync_events" | "eco" | "ascii" | "renderer" | "darkness" | "mutation"
            | "activity" => self.values.push((key.into(), value.into())),
            _ => return Err(format!("Неизвестная настройка {key}")),
        }
        Ok(())
    }
    fn get(&self, key: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
    pub fn settings(&self) -> Result<Settings, String> {
        let profile: Profile = self.get("profile").unwrap_or("nightmare").parse()?;
        let detail: Detail = self.get("detail").unwrap_or("high").parse()?;
        self.with_profile_detail(profile, detail)
    }
    pub fn with_profile_detail(
        &self,
        profile: Profile,
        detail: Detail,
    ) -> Result<Settings, String> {
        let (eyes, spawn, horror, events, tissue, contrast, anatomy, fps) = match profile {
            Profile::Lurker => (4, 29., 0.58, 0.36, 0.16, 1.0, 0.92, 27),
            Profile::Organism => (9, 14., 0.31, 0.29, 0.64, 1.0, 1.08, 36),
            Profile::Nightmare => (10, 17., 0.85, 0.62, 0.43, 1.08, 1., 36),
            Profile::Abyss => (4, 37., 0.74, 0.40, 0.15, 1.13, 1., 29),
            Profile::Colony => (17, 8., 0.64, 0.49, 0.57, 0.95, 0.94, 32),
            Profile::Minimal => (3, 35., 0.35, 0.13, 0., 1.02, 0.52, 22),
            Profile::Abomination => (9, 23., 0.97, 0.72, 0.52, 1.06, 1.20, 32),
        };
        let f = |k, default, a, b| self.get(k).map_or(Ok(default), |v| num(k, v, a, b));
        let b = |k, default| self.get(k).map_or(Ok(default), |v| flag(k, v));
        let detail_cap = match detail {
            Detail::Low => 26,
            Detail::Balanced => 34,
            Detail::High => 45,
            Detail::Extreme => 45,
            Detail::Ultra => 32,
        };
        Ok(Settings {
            art: Art {
                profile,
                detail,
                eyes: self
                    .get("eyes")
                    .map_or(Ok(eyes), |v| num("eyes", v, 1, 26))?,
                spawn: f("spawn", spawn, 2., 180.)?,
                horror: f("horror", horror, 0., 1.)?,
                events: f("events", events, 0., 1.)?,
                tissue: f("tissue", tissue, 0., 1.)?,
                contrast: f("contrast", contrast, 0.45, 1.7)?,
                anatomy: f("anatomy", anatomy, 0.25, 1.5)?,
                palette: self.get("palette").unwrap_or("natural").parse()?,
                ascii: b("ascii", false)?,
                renderer: self.get("renderer").map(str::parse).transpose()?.unwrap_or(
                    if detail == Detail::Ultra {
                        RendererKind::Microdot
                    } else {
                        RendererKind::Ascii
                    },
                ),
                darkness: f(
                    "darkness",
                    if profile == Profile::Abomination {
                        0.81
                    } else {
                        0.43
                    },
                    0.,
                    1.,
                )?,
                mutation: f(
                    "mutation",
                    if profile == Profile::Abomination {
                        0.82
                    } else {
                        horror * 0.48
                    },
                    0.,
                    1.,
                )?,
                activity: f(
                    "activity",
                    if profile == Profile::Abomination {
                        0.52
                    } else {
                        0.72
                    },
                    0.,
                    1.,
                )?,
            },
            font: f("font", detail.font(), 3., 24.)?.max(4.),
            fps: self
                .get("fps")
                .map_or(Ok(fps.min(detail_cap)), |v| num("fps", v, 5, 60))?,
            global: b("global_cursor", true)?,
            sync: b("sync", true)?,
            sync_events: b("sync_events", false)?,
            eco: b("eco", true)?,
        })
    }
}

pub const HELP: &str = "EYE · Procedural ASCII Biological Horror Engine\n\
Usage: eye [--window] [--profile NAME] [--detail LEVEL] [--seed N]\n\
  --config PATH       load settings from a file\n\
  --profile NAME      lurker, organism, nightmare, abyss, colony, minimal, abomination\n\
  --detail LEVEL      low, balanced, high, extreme, ultra\n\
  --font PT           Kitty window font size (4–24 pt; alias --resolution)\n\
  --keep-font         keep existing terminal font, including during D\n\
  --renderer NAME     ascii or microdot (ultra defaults to microdot)\n\
  --darkness N --mutation N --activity N  0–1 independently\n\
  --ascii             force 7-bit artwork\n\
  --event NAME        stage a particular rare event\n\
  --archetype NAME    isolate a particular eye family beside the Observer\n\
  --capture PATH      export one ANSI frame (use --size and --at)\n\
  --diagnostics       show terminal and compositor capabilities\n\
  --metrics PATH      optional bounded live measurements on exit\n\
  --benchmark         measure the renderer offline (use --frames and --size)\n\
  --no-global-cursor  track the mouse inside this terminal only\n\
  --no-sync           independent behavior; cursor sampling can still be shared\n\
  --sync-events       share selected rare events between opted-in windows\n\
  --fps N --eyes N --spawn SECONDS --horror N --events N --tissue N\n\
  --palette NAME --contrast N --anatomy N --no-eco\n\
Keys: q/Esc exit · Space blink · LMB close · p profile · d detail · f pause · s stats · r renderer · +/- font · h/H horror · ? help\n";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_numbers_and_enum_names() {
        assert!(num("fps", "NaN", 1.0, 60.0).is_err());
        assert!(num("rows", "99999", 1, 210).is_err());
        assert_eq!(
            "THE_stare".parse::<EventKind>(),
            Err("Неизвестное значение EventKind: THE_stare".into())
        );
        assert_eq!(
            "wrong_blink".parse::<EventKind>(),
            Ok(EventKind::WrongBlink)
        );
    }
    #[test]
    fn profile_and_overrides() {
        let mut opts = Options::default();
        opts.value("profile", "minimal").unwrap();
        opts.value("font", "4.4").unwrap();
        assert_eq!(opts.settings().unwrap().art.eyes, 3);
        assert_eq!(opts.settings().unwrap().font, 4.4);
        assert!(opts.value("undocumented", "1").is_err());
    }
}
