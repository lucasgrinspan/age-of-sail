//! Short starts from ordinary launch plans. No saved poses, changed
//! physics, special commands or forced outcome. The live window advances
//! the same orders as the exporter while preparing the starting point.
use super::{Options, logbook};
use age_of_sail::camera::CameraMode;
use clap::ValueEnum;
use passage::{HullClass, Outfit, Scenario};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Drill {
    Shore,
    Knockdown,
}

impl Drill {
    pub fn name(self) -> &'static str {
        match self {
            Self::Shore => "Off the Rocks",
            Self::Knockdown => "The Knockdown",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Shore => "F7",
            Self::Knockdown => "F8",
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            Self::Shore => "Compare 334° with 333°. Watch the depth as the tide turns.",
            Self::Knockdown => {
                "Press R at 58 seconds. Try again at 60 seconds, then leave all sail set."
            }
        }
    }

    pub fn start(self) -> f32 {
        match self {
            Self::Shore => 36.,
            Self::Knockdown => 54.,
        }
    }

    /// Install the preset. The application keeps the user's graphics,
    /// sound and interaction preferences on both launch paths.
    pub fn install(self, o: &mut Options) {
        o.demo = false;
        o.orders = None;
        o.replay = None;
        o.chart = false;
        o.rig_list = self == Self::Knockdown;
        o.forces = true;
        o.time = self.start();
        o.pan = 0.;
        match self {
            Self::Shore => {
                o.scenario = Scenario::Race;
                o.ship = Some(HullClass::Cutter);
                o.outfit = Outfit::Standard;
                o.fleet = Some(1);
                o.seed = 42;
                o.canvas = None;
                o.course = Some(334.);
                o.camera = CameraMode::Chase;
                o.orbit = 56.;
                o.elevation = 3.;
                o.zoom = 1.08;
            }
            Self::Knockdown => {
                let physics = (o.wake_physics, o.wind_shadows, o.deck_water);
                logbook::decode(include_bytes!("../trials/knockdown.json"), o)
                    .expect("checked built-in knockdown voyage");
                (o.wake_physics, o.wind_shadows, o.deck_water) = physics;
                o.camera = CameraMode::Survey;
                o.orbit = -43.;
                o.elevation = -14.;
                o.zoom = 0.87;
            }
        }
        o.drill = Some(self);
    }
}
