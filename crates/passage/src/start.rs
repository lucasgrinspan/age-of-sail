//! Embedded hosts can build a local fleet without hard-coding a new trial.
use super::{HullClass, Launch, Ocean, Outfit, Scenario, SeaState, Ship, ShipSpec, fleet};
use glam::{DVec2, Quat, Vec2, Vec3};
use std::sync::Arc;

/// Initial control of the helm. Subsequent orders take precedence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Watch {
    /// No heading order. Starts with a centred rudder.
    Helm,
    /// Steer this compass bearing in radians.
    Course(f32),
    /// Follow the example squadron north. The starting position is the
    /// assigned station. The lookouts may alter course and canvas.
    Station,
}

/// One local, physical vessel. Share a blueprint for each repeated rig.
/// Distinct rigs and loads can be mixed freely in the same fleet.
#[derive(Clone, Debug)]
pub struct VesselStart {
    pub spec: Arc<ShipSpec>,
    /// East and south in metres, relative to the launch origin.
    pub position: Vec2,
    /// Radians clockwise from north.
    pub heading: f32,
    /// Through-water XZ motion in m/s. Can include initial leeway.
    pub velocity: Vec2,
    /// Exposed fraction of total sail area at launch.
    pub canvas: f32,
    pub watch: Watch,
}

impl VesselStart {
    /// Start under full sail, holding the given heading at launch. Speed
    /// is the initial value in m/s. Pressure and drag take over immediately.
    pub fn underway(spec: Arc<ShipSpec>, position: Vec2, heading: f32, speed: f32) -> Self {
        let (sin, cos) = heading.sin_cos();
        Self {
            spec,
            position,
            heading,
            velocity: Vec2::new(sin, -cos) * speed,
            canvas: 1.,
            watch: Watch::Course(heading),
        }
    }

    pub(super) fn spawn(self, ocean: &Ocean, flow: Option<super::Flow>) -> (Ship, fleet::Pilot) {
        let weather = ocean.weather(self.position);
        let sea = super::ambient(ocean, self.position, flow);
        let p = Vec3::new(self.position.x, sea.height, self.position.y);
        let mut ship = Ship::new(self.spec, p, self.heading);
        // Start on the local surface instead of dropping into a crest.
        ship.orientation = Quat::from_rotation_arc(Vec3::Y, sea.normal).slerp(Quat::IDENTITY, 0.33)
            * ship.orientation;
        let motion =
            weather.current + flow.map_or(Vec2::ZERO, |f| f.delta(self.position)) + self.velocity;
        ship.velocity = Vec3::new(motion.x, sea.velocity.y, motion.y);
        ship.position.y -= ship.spec.loaded_draft() - ship.spec.draft;
        ship.water_velocity = sea.velocity;
        ship.set_canvas(self.canvas);
        ship.prepare(weather.wind);
        let mut pilot = fleet::Pilot::new(self.position, self.watch == Watch::Station);
        if let Watch::Course(goal) = self.watch {
            pilot.course = Some(goal);
        }
        (ship, pilot)
    }
}

/// Editable initial conditions for [super::Simulation::from_plan]. Start
/// with [Launch::plan]. The flagship has ID 0 and the escorts keep list order.
///
/// ```
/// use glam::{DVec2, Vec2, Vec3};
/// use passage::{HullClass, Launch, Order, Scenario, ShipSpec, Simulation, VesselStart};
/// use std::sync::Arc;
///
/// let mut plan = Launch::new(Scenario::Chop).plan();
/// plan.anchor = DVec2::new(18_531_036.5, -4_920_051.25);
/// plan.weather.current = Vec2::new(1.3, 0.2);
/// let mut trader = ShipSpec::new(HullClass::Cutter);
/// trader.sails.retain(|sail| sail.tier == 0);
/// let trader = trader.with_load(6000., Vec3::new(0., -0.9, 2.));
/// plan.escorts.push(VesselStart::underway(
///     Arc::new(trader), Vec2::new(-115., -10.), 0.2, 4.,
/// ));
/// let mut sim = Simulation::from_plan(plan);
/// sim.set_wind_shadows(true);
/// sim.set_wakes(true);
/// sim.issue(1, Order::Canvas(0.53)).unwrap();
/// sim.step();
/// assert_eq!(sim.ships().len(), 2);
/// ```
#[derive(Clone, Debug)]
pub struct LaunchPlan {
    /// Trial label, default lighting, and local pilotage chart for a solo
    /// Calm or Race launch. The fields below specify the actual sailing conditions.
    pub scenario: Scenario,
    pub seed: u64,
    pub anchor: DVec2,
    pub weather: SeaState,
    /// Whether to run the stock 16 s / 70 s squall forecast.
    pub squall: bool,
    /// Name of the flagship's original refit, for display only.
    pub outfit: Outfit,
    pub flagship: VesselStart,
    pub escorts: Vec<VesselStart>,
}

impl Launch {
    /// Expand a preset into editable weather, shared ship blueprints,
    /// stations and orders. Stock trials use this exact same launch path.
    pub fn plan(self) -> LaunchPlan {
        let specs = HullClass::ALL.map(|class| Arc::new(ShipSpec::new(class)));
        let station = |id| {
            let (position, class) = fleet::station(id, self);
            let base = &specs[HullClass::ALL.iter().position(|h| *h == class).unwrap()];
            let spec = if id == 0 && self.outfit != Outfit::Standard {
                Arc::new(self.outfit.fit((**base).clone()))
            } else {
                Arc::clone(base)
            };
            let crossing = self.crossing() && id == 1;
            let (heading, velocity) = if crossing {
                (std::f32::consts::FRAC_PI_2, Vec2::new(8.6, 0.))
            } else {
                (0., Vec2::new(0., -self.scenario.speed()))
            };
            let watch = if self.crossing() || self.paired_reach() {
                Watch::Course(heading)
            } else if id != 0 {
                Watch::Station
            } else if class == HullClass::Cutter {
                Watch::Helm
            } else {
                Watch::Course(heading)
            };
            VesselStart {
                spec,
                position,
                heading,
                velocity,
                canvas: self.scenario.canvas(),
                watch,
            }
        };
        LaunchPlan {
            anchor: DVec2::ZERO,
            scenario: self.scenario,
            seed: self.seed,
            weather: self.scenario.water(),
            squall: self.scenario == Scenario::Squall,
            outfit: self.outfit,
            flagship: station(0),
            escorts: (1..self.ships).map(station).collect(),
        }
    }
}
