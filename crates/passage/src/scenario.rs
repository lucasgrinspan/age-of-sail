use crate::{HullClass, ShipSpec};
use glam::Vec2;
use glam::vec3;
use ocean::SeaState;

/// Small, repeatable sea trials. Only the initial conditions and the passing
/// front live here. No scenario prescribes a trajectory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Scenario {
    Calm,
    #[default]
    Chop,
    Swell,
    Storm,
    Squall,
    Fleet,
    Night,
    Crossing,
    Lee,
    Race,
}

impl Scenario {
    pub const ALL: [Self; 10] = [
        Self::Calm,
        Self::Chop,
        Self::Swell,
        Self::Storm,
        Self::Squall,
        Self::Fleet,
        Self::Night,
        Self::Crossing,
        Self::Lee,
        Self::Race,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Calm => "calm",
            Self::Chop => "chop",
            Self::Swell => "swell",
            Self::Storm => "storm",
            Self::Squall => "squall",
            Self::Fleet => "fleet",
            Self::Night => "night",
            Self::Crossing => "crossing",
            Self::Lee => "lee",
            Self::Race => "race",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Calm => "Glasswater Bay",
            Self::Chop => "The Windward Run",
            Self::Swell => "Cape Meridian",
            Self::Storm => "Drake Passage",
            Self::Squall => "The Black Squall",
            Self::Fleet => "Ships of the Line",
            Self::Night => "The Night Watch",
            Self::Crossing => "Across the Wake",
            Self::Lee => "The Weather Gauge",
            Self::Race => "The Tidal Race",
        }
    }

    pub fn water(self) -> SeaState {
        match self {
            Self::Calm => SeaState::calm(),
            Self::Crossing => {
                // A short fetch isolates the ship waves on a fast reach.
                let mut water = SeaState::calm();
                water.wind = Vec2::new(9.8, -8.3);
                water.gustiness = 0.046;
                water.fetch = 500.;
                water.exposure = 0.32;
                water.swell = [ocean::Swell::NONE; 2];
                water.current = Vec2::ZERO;
                water.tide = ocean::Tide::NONE;
                water
            }
            Self::Lee => {
                let mut sea = SeaState::chop();
                sea.wind = Vec2::new(10.5, -3.75);
                sea.gustiness = 0.03;
                sea.fetch = 6200.;
                sea.exposure = 0.71;
                sea.current = Vec2::ZERO;
                sea.tide = ocean::Tide::NONE;
                sea
            }
            Self::Race => {
                // A spring tide compressed into three minutes. The north
                // entrance receives a swell travelling against the flood.
                let mut sea = SeaState::chop();
                sea.wind = Vec2::new(6.9, -3.9);
                sea.exposure = 0.64;
                sea.fetch = 2700.;
                sea.cloud = 0.21;
                sea.storm = 0.;
                sea.current = Vec2::new(0.05, -0.04);
                sea.swell = [
                    ocean::Swell::new(3.38, 7.5, 3.04),
                    ocean::Swell::new(0.51, 4.5, 1.54),
                ];
                sea.whitecaps = 0.79;
                sea.tide = ocean::Tide {
                    amplitude: 1.68,
                    period: 180.,
                    phase: 0.,
                    flood: Vec2::new(-0.12, -1.37),
                };
                sea
            }
            Self::Chop | Self::Fleet => SeaState::chop(),
            Self::Swell => {
                let mut sea = SeaState::swell();
                // Long, steep train from a distant storm, crossing a
                // weaker local sea. No extra wind is needed at the ship.
                sea.swell[0] = ocean::Swell::new(9.75, 10.35, 0.36);
                sea.swell[0].spread = 0.18;
                sea.swell[0].bandwidth = 0.17;
                sea.swell[1].height = 2.72;
                sea.sharpness = 1.65;
                sea
            }
            Self::Storm => SeaState::storm(),
            Self::Night => {
                let mut high = SeaState::swell();
                high.wind = Vec2::new(8.45, -2.45);
                high.cloud = 0.17;
                high.storm = 0.;
                high.swell[0].height = 2.56;
                high.swell[1].height = 0.83;
                high.whitecaps = 0.53;
                high
            }
            Self::Squall => {
                let mut weather = SeaState::swell();
                weather.wind = Vec2::new(8., -7.6);
                weather.swell[0].height = 3.;
                weather.cloud = 0.56;
                weather
            }
        }
    }

    pub const fn hull(self) -> HullClass {
        match self {
            Self::Calm | Self::Crossing | Self::Race => HullClass::Cutter,
            Self::Chop | Self::Storm | Self::Squall | Self::Night | Self::Lee => HullClass::Brig,
            Self::Swell | Self::Fleet => HullClass::Frigate,
        }
    }

    pub const fn ships(self) -> usize {
        match self {
            Self::Fleet => 72,
            Self::Crossing | Self::Lee => 2,
            _ => 1,
        }
    }

    pub const fn canvas(self) -> f32 {
        match self {
            Self::Calm | Self::Crossing | Self::Lee | Self::Race => 1.,
            Self::Chop => 1.,
            Self::Swell => 1.,
            Self::Storm => 0.36,
            Self::Squall => 0.8,
            Self::Fleet => 0.925,
            Self::Night => 0.93,
        }
    }

    pub const fn speed(self) -> f32 {
        match self {
            Self::Calm => 0.36,
            Self::Race => 2.1,
            Self::Crossing => 5.3,
            Self::Lee => 8.6,
            Self::Chop => 2.3,
            Self::Swell | Self::Fleet => 6.,
            Self::Storm | Self::Squall | Self::Night => 5.,
        }
    }
}

impl std::str::FromStr for Scenario {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|s| s.id() == name)
            .ok_or_else(|| {
                format!(
                    "unknown sea trial '{name}' (calm, chop, swell, storm, squall, fleet, night, crossing, lee or race)"
                )
            })
    }
}

/// Refits change the ship's physical specification before it goes to sea.
/// They are examples of the public blueprint API, not speed or stability buffs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Outfit {
    #[default]
    Standard,
    Trader,
    Ballast,
    Storm,
}

impl Outfit {
    pub const ALL: [Self; 4] = [Self::Standard, Self::Trader, Self::Ballast, Self::Storm];
    pub const fn name(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Trader => "Trader",
            Self::Ballast => "Ballast",
            Self::Storm => "Storm",
        }
    }
    pub fn fit(self, mut spec: ShipSpec) -> ShipSpec {
        let mass = spec.mass;
        let draft = spec.draft;
        let length = spec.length;
        match self {
            Self::Standard => spec,
            Self::Trader => {
                // The lower rig, five holds, slightly stern-heavy.
                spec.sails.retain(|s| s.tier < 2);
                for j in -2..=2 {
                    spec = spec.with_load(
                        mass * 0.05,
                        vec3(0., 0.16 * draft, length * (0.13 * j as f32 + 0.018)),
                    );
                }
                spec
            }
            Self::Ballast => {
                for j in -1..=1 {
                    spec = spec.with_load(
                        mass * 0.04,
                        vec3(0., -0.82 * draft, length * 0.17 * j as f32),
                    );
                }
                spec
            }
            Self::Storm => {
                spec.sails.retain(|s| s.tier == 0);
                spec.with_load(mass * 0.07, vec3(0., -0.8 * draft, 0.))
            }
        }
    }
}
impl std::str::FromStr for Outfit {
    type Err = String;
    fn from_str(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|item| item.name().eq_ignore_ascii_case(name))
            .ok_or_else(|| "expected standard, trader, ballast, or storm".to_owned())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Launch {
    pub scenario: Scenario,
    pub hull: HullClass,
    pub outfit: Outfit,
    /// Includes the player's ship.
    pub ships: usize,
    pub seed: u64,
}

impl Launch {
    /// The two-ship crossing has a single vessel on a perpendicular course.
    /// Overriding the fleet size uses the usual line-ahead formation.
    pub(crate) const fn crossing(self) -> bool {
        matches!(self.scenario, Scenario::Crossing) && self.ships == 2
    }

    pub(crate) const fn paired_reach(self) -> bool {
        matches!(self.scenario, Scenario::Lee) && self.ships == 2
    }

    /// The pilotage channel is for a single hull. Custom multi-ship
    /// launches use the same weather without obstacles in the formation.
    pub const fn in_bay(self) -> bool {
        matches!(self.scenario, Scenario::Calm | Scenario::Race) && self.ships <= 1
    }
    pub const fn new(scenario: Scenario) -> Self {
        Self {
            scenario,
            hull: scenario.hull(),
            outfit: Outfit::Standard,
            ships: scenario.ships(),
            seed: 42,
        }
    }
}

impl Default for Launch {
    fn default() -> Self {
        Self::new(Scenario::default())
    }
}
