//! Self-contained Age of Sail rigid-body dynamics.
//!
//! The caller owns the clock, weather and ocean. Sample them in a local
//! tangent plane, in SI units. +X points east, +Y up, -Z north. Vec2 means
//! (x,z). Wind and current velocities point **towards** their destinations.
//! A heading of zero puts the bow on -Z. Angles are radians.
//!
//! ```
//! use glam::{Vec2, Vec3};
//! use std::sync::Arc;
//! use vessel::{HullClass, ShipSpec, Ship, WaterSample};
//! let spec = Arc::new(ShipSpec::new(HullClass::Brig));
//! let mut brig = Ship::new(spec, Vec3::ZERO, 0.0);
//! let wind = Vec2::new(9.0, -2.0);
//! brig.set_canvas(0.8);
//! brig.prepare(wind);
//! for _ in 0..300 {
//!     brig.orders.helm = brig.steer_to(0.0);
//!     brig.step(1.0 / 60.0, wind, |_| WaterSample::default());
//! }
//! assert!(brig.speed() > 0.0);
//! ```

mod deck;
mod hydro;
mod immersion;
pub mod lines;
mod loading;
mod rig;
mod support;
pub use support::{GroundReaction, Seabed};
mod spec;

pub use deck::{DeckCell, DeckEdge, DeckWater};
use glam::{Quat, Vec2, Vec3, Vec3Swizzles};
pub use loading::PointLoad;
pub use spec::*;
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

/// Eulerian sample in world space. Velocity includes current and wave motion.
#[derive(Debug, Clone, Copy)]
pub struct WaterSample {
    pub height: f32,
    pub velocity: Vec3,
    pub normal: Vec3,
}

impl Default for WaterSample {
    fn default() -> Self {
        Self {
            height: 0.,
            velocity: Vec3::ZERO,
            normal: Vec3::Y,
        }
    }
}

/// Desired actions. Setting an order never changes rigid-body state directly.
#[derive(Debug, Clone, Copy, Default)]
pub struct Orders {
    /// -1.0 hard to port, 0.0 amidships, +1.0 hard to starboard.
    pub helm: f32,
    /// Take the tiller and sheets in hand. Actuators respond more quickly.
    pub direct: bool,
}

/// What a lookout can infer from the shape and pressure of a sail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SailStatus {
    Furled,
    Luffing,
    Drawing,
    Aback,
}

impl SailStatus {
    pub fn name(self) -> &'static str {
        match self {
            Self::Furled => "Furled",
            Self::Luffing => "Luffing",
            Self::Drawing => "Drawing",
            Self::Aback => "Aback",
        }
    }
}

/// Dynamic values corresponding to one entry in [ShipSpec::sails].
#[derive(Debug, Clone, Copy, Default)]
pub struct SailState {
    /// Rotation about +Y. Positive moves the starboard yardarm forward
    /// or the clew of a fore-and-aft sail to starboard.
    pub angle: f32,
    /// Actual fraction of the sail exposed, 0 to 1.
    pub set: f32,
    /// Ordered fraction of the sail exposed.
    pub target: f32,
    /// Desired manual angle in radians. None gives the crew the sheets.
    pub trim: Option<f32>,
    /// -1..1. Positive pressure toward -Z on square canvas or +X on
    /// fore-and-aft canvas, before rotation by [Self::angle].
    pub billow: f32,
    /// Apparent airflow in m/s in the ship's XZ plane at the centre of
    /// effort, including wind shear and rig motion. Zero on stowed cloth.
    pub airflow: Vec2,
    /// Signed sine of the incidence angle. Same sign convention as billow.
    pub incidence: f32,
    /// World-space aerodynamic force in newtons.
    pub force: Vec3,
}

/// A load from the most recent tick. Both components use world axes.
/// The application point is an offset from midships, in metres, so
/// translating the origin does not invalidate the sample.
#[derive(Clone, Copy, Debug, Default)]
pub struct Applied {
    pub arm: Vec3,
    /// Newtons.
    pub force: Vec3,
}

/// Optional instrumentation of the forces actually passed to the body
/// integrator. Only enabled ships allocate a log. Waterplane loads include
/// buoyancy, wave slope, radiation damping and slamming. Keel, lateral
/// resistance, mast immersion and green water on deck contribute to the
/// resultant loads separately from these hull pressure arrows.
#[derive(Debug, Clone, Default)]
pub struct ForceTrace {
    pressures: [Applied; 2 * hydro::FULL_STATIONS],
    samples: usize,
    pub rudder: Applied,
    /// Water force on the wet portions of the set sails, world axes, N.
    pub canvas_water: Vec3,
    /// Its moment about the loaded centre of gravity, world axes, N m.
    pub canvas_water_moment: Vec3,
    /// Extra longitudinal force from the handling preset, in newtons.
    pub assist: Vec3,
    /// Resultant force including gravity, in newtons.
    pub net: Vec3,
    /// Resultant moment about the loaded centre of mass, in newton metres.
    pub moment: Vec3,
}
impl ForceTrace {
    /// Port then starboard, starting at the bow. Empty until the first step.
    pub fn waterplane(&self) -> &[Applied] {
        &self.pressures[..self.samples]
    }
}

/// A clone captures the vessel's state for replay, prediction or rollback.
/// Keep the `sails` and `spec.sails` indices paired for its lifetime.
#[derive(Debug, Clone)]
pub struct Ship {
    pub spec: Arc<ShipSpec>,
    /// Midship design waterline position in world space.
    pub position: Vec3,
    /// Hull to world.
    pub orientation: Quat,
    pub velocity: Vec3,
    /// Angular velocity about world axes, rad/s.
    pub angular_velocity: Vec3,
    pub orders: Orders,
    pub sails: Vec<SailState>,
    /// Actual rudder angle, positive for trailing edge to starboard.
    pub rudder: f32,
    /// Air velocity relative to midships in world space.
    pub apparent_wind: Vec3,
    /// Mean water velocity over the wetted hull, in world space.
    pub water_velocity: Vec3,
    /// Speed of the bow striking water in the last step, m/s.
    pub bow_impact: f32,
    // Reused scratch. No per-tick allocations, even on a refitted rig.
    rig: Vec<rig::Panel>,
    hydro: hydro::Memory,
    deck: Option<Box<DeckWater>>,
    trace: Option<Box<ForceTrace>>,
    inertia: loading::Inertia,
}

/// World-space forces and their moments about midships.
#[derive(Default)]
struct Loads {
    force: Vec3,
    torque: Vec3,
}

impl Loads {
    #[inline]
    fn apply(&mut self, offset: Vec3, force: Vec3) {
        self.force += force;
        self.torque += offset.cross(force);
    }
}

/// Horizontal basis for course, hull drag and water-relative steering.
struct Level {
    forward: Vec3,
    right: Vec3,
}

impl Ship {
    /// Start upright at the given location with full sail. Use
    /// [Ship::prepare] for a rig already trimmed to the current breeze.
    pub fn new(spec: Arc<ShipSpec>, position: Vec3, heading: f32) -> Self {
        let count = spec.sails.len();
        let direct = spec.class == HullClass::Cutter;
        Self {
            inertia: spec.compile_inertia(),
            rig: spec
                .sails
                .iter()
                .map(|s| rig::Panel::at(s, 0., 1.))
                .collect(),
            spec,
            position,
            orientation: Quat::from_rotation_y(-heading),
            velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            orders: Orders { direct, helm: 0. },
            sails: vec![
                SailState {
                    set: 1.,
                    target: 1.,
                    ..SailState::default()
                };
                count
            ],
            hydro: hydro::Memory::default(),
            deck: None,
            trace: None,
            rudder: 0.,
            apparent_wind: Vec3::ZERO,
            water_velocity: Vec3::ZERO,
            bow_impact: 0.,
        }
    }

    /// Toggle optional instrumentation for this hull. No extra water probes.
    pub fn trace_forces(&mut self, enabled: bool) {
        if enabled {
            self.trace.get_or_insert_with(Box::default);
        } else {
            self.trace = None;
        }
    }

    pub fn trace(&self) -> Option<&ForceTrace> {
        self.trace.as_deref()
    }

    /// World-space centre of effort in the current pose, also available
    /// before the first step. Useful when sampling wind for [Self::step_with_wind].
    pub fn sail_center(&self, index: usize) -> Option<Vec3> {
        Some(self.position + self.orientation * self.rig.get(index)?.center)
    }

    /// Fraction of exposed sail area interacting with the water at the
    /// last step. A furled sail reports zero.
    pub fn sail_immersion(&self, index: usize) -> Option<f32> {
        Some(1. - self.rig.get(index)?.exposure)
    }

    /// Total area of set canvas interacting with the sea in square metres.
    pub fn submerged_sail_area(&self) -> f32 {
        self.rig
            .iter()
            .zip(&self.spec.sails)
            .zip(&self.sails)
            .map(|((panel, spec), sail)| (1. - panel.exposure) * spec.area * sail.set)
            .sum()
    }

    /// Load at a sail's centre of effort, useful even with tracing disabled.
    pub fn sail_load(&self, index: usize) -> Option<Applied> {
        let panel = self.rig.get(index)?;
        Some(Applied {
            arm: self.orientation * panel.center,
            force: self.sails[index].force,
        })
    }

    /// Derived from the actual pressure and trim, independent of crew orders.
    pub fn sail_status(&self, index: usize) -> SailStatus {
        let sail = &self.sails[index];
        let square = self.spec.sails[index].kind == SailKind::Square;
        if sail.set < 0.001 {
            SailStatus::Furled
        } else if sail.billow.abs() < 0.24
            || sail.incidence.abs() < 0.075
            || sail.incidence * sail.billow < 0.
        {
            SailStatus::Luffing
        } else if (square && sail.billow < 0.) || (!square && sail.billow * sail.angle < -0.04) {
            SailStatus::Aback
        } else {
            SailStatus::Drawing
        }
    }

    pub fn forward(&self) -> Vec3 {
        self.orientation * Vec3::NEG_Z
    }

    fn level(&self) -> Level {
        let forward = (self.forward() * Vec3::new(1., 0., 1.)).normalize_or(Vec3::NEG_Z);
        Level {
            forward,
            right: forward.cross(Vec3::Y),
        }
    }

    /// Heading in [0, 2π), clockwise from north.
    pub fn heading(&self) -> f32 {
        let f = self.forward();
        let heading = f.x.atan2(-f.z).rem_euclid(TAU);
        if heading >= TAU { 0. } else { heading }
    }

    /// Heel in radians. A positive value means starboard rail down.
    pub fn roll(&self) -> f32 {
        let world_up = self.orientation.conjugate() * Vec3::Y;
        (-world_up.x).atan2(world_up.y)
    }

    /// Positive for bow up.
    pub fn pitch(&self) -> f32 {
        self.forward().y.clamp(-1., 1.).asin()
    }

    /// Signed horizontal speed over ground along the heading in m/s.
    pub fn speed(&self) -> f32 {
        self.velocity.dot(self.level().forward)
    }

    /// Signed speed through the water along the heading in m/s.
    pub fn log_speed(&self) -> f32 {
        (self.velocity - self.water_velocity).dot(self.level().forward)
    }

    /// Instantaneous rate of change of course, positive to starboard.
    pub fn heading_rate(&self) -> f32 {
        let bow = self.forward();
        let dbow = self.angular_velocity.cross(bow);
        (bow.x * dbow.z - bow.z * dbow.x) / bow.xz().length_squared().max(0.01)
    }

    /// Feed a helm order back each tick to steer a compass course.
    /// Accounts for sternway. This only suggests wheel travel and cannot
    /// turn a ship without flow over the rudder.
    pub fn steer_to(&self, heading: f32) -> f32 {
        let error = (heading - self.heading() + PI).rem_euclid(TAU) - PI;
        let u = self.log_speed();
        let response = (self.spec.length / (u.abs() + 2.0) * 0.225).clamp(0.36, 1.125);
        let angle = (error - response * self.heading_rate()) * 4.0;
        angle.clamp(-1., 1.) * if u < -0.6 { -1. } else { 1. }
    }

    /// Advance one simulation tick. Designed for fixed steps of 1/60 s.
    /// Weather and the water samples should refer to the same instant.
    /// Fourteen waterplane probes, plus rig samples in a knockdown and
    /// rail samples when [Self::set_deck_water] is enabled.
    pub fn step(&mut self, dt: f32, wind: Vec2, water: impl FnMut(Vec2) -> WaterSample) {
        self.step_with_wind(dt, wind, &[], water);
    }

    /// Six waterplane probes for distant vessels. Keeps the complete rig
    /// including knockdown samples, inertia tensor and all six degrees of freedom.
    pub fn step_coarse(&mut self, dt: f32, wind: Vec2, water: impl FnMut(Vec2) -> WaterSample) {
        self.step_with_wind_coarse(dt, wind, &[], water);
    }

    /// Like [Self::step], with additive horizontal wind offsets per sail.
    /// Both inputs are world XZ velocities in m/s at the 10 m reference
    /// height. The rig handles shear and ship motion. Missing entries are
    /// zero, extras ignored. Hull windage and [Self::apparent_wind] use
    /// `wind` at midships. The slice is borrowed only for this tick.
    pub fn step_with_wind(
        &mut self,
        dt: f32,
        wind: Vec2,
        sail_offsets: &[Vec2],
        water: impl FnMut(Vec2) -> WaterSample,
    ) {
        self.integrate::<{ hydro::FULL_STATIONS }>(dt, wind, sail_offsets, water);
    }

    /// [Self::step_with_wind] using the six-probe hull from [Self::step_coarse].
    pub fn step_with_wind_coarse(
        &mut self,
        dt: f32,
        wind: Vec2,
        sail_offsets: &[Vec2],
        water: impl FnMut(Vec2) -> WaterSample,
    ) {
        self.integrate::<{ hydro::COARSE_STATIONS }>(dt, wind, sail_offsets, water);
    }

    fn integrate<const N: usize>(
        &mut self,
        dt: f32,
        wind: Vec2,
        sail_offsets: &[Vec2],
        mut water: impl FnMut(Vec2) -> WaterSample,
    ) {
        debug_assert!(dt.is_finite() && dt > 0.0 && dt <= 0.05);
        let basis = self.level();
        let mut loads = Loads::default();
        let breeze = rig::Wind { wind, sail_offsets };
        self.crew(dt, breeze, false);
        let drag = self.hydrodynamics::<N>(dt, &mut water, &basis, &mut loads);
        // Skip the additional rig probes while sailing upright. Fade in
        // over roughly 52–68° of tilt so crossing the threshold never
        // applies an impulse. Actual wetting depends on the local waves.
        let up = (self.orientation * Vec3::Y).y;
        if up < 0.62 {
            let t = ((0.62 - up) * 4.).min(1.);
            let weight = t * t * (3. - 2. * t);
            self.wet_rig(dt, weight, &mut water, &mut loads);
        } else if let Some(trace) = &mut self.trace {
            trace.canvas_water = Vec3::ZERO;
            trace.canvas_water_moment = Vec3::ZERO;
        }
        let air = self.aerodynamics(dt, &basis, breeze);
        loads.force += air.force;
        loads.torque += air.torque;
        let thrust = air.force.dot(basis.forward);
        let assist = self.surge_assist(&basis, thrust, drag);
        loads.apply(self.orientation * self.inertia.center, assist);
        if let Some(mut deck) = self.deck.take() {
            deck.step(self, dt, &mut water, &mut loads);
            self.deck = Some(deck);
        }
        if let Some(t) = &mut self.trace {
            t.assist = assist;
            t.net = loads.force;
            t.moment = loads.torque - (self.orientation * self.inertia.center).cross(loads.force);
        }
        self.advance_body(dt, loads);
        self.apparent_wind = Vec3::new(wind.x, 0., wind.y) - self.velocity;
    }

    /// Arcade response acts only on net longitudinal drive and resistance.
    /// It decreases in strong wind and at speed. Reducing it further while
    /// coasting preserves momentum through the wind. A value of one for
    /// Handling::acceleration disables this term entirely.
    fn surge_assist(&self, basis: &Level, thrust: f32, drag: f32) -> Vec3 {
        let relative = self.velocity - self.water_velocity;
        let surge = relative.dot(basis.forward);
        let air_speed_sq = (self.apparent_wind.xz() + relative.xz()).length_squared();
        let drive = (thrust / (self.inertia.mass * 0.004)).clamp(0., 1.);
        let boost = (self.spec.handling.acceleration - 1.) * (0.35 + 0.65 * drive) * 12.
            / ((air_speed_sq + 8.).sqrt() + 0.27 * surge * surge);
        basis.forward * (boost * (thrust - drag))
    }

    fn advance_body(&mut self, dt: f32, loads: Loads) {
        let inertia = self.inertia;
        let cg = self.orientation * inertia.center;
        let velocity = self.velocity + self.angular_velocity.cross(cg);
        let angular = self.orientation.conjugate() * self.angular_velocity;
        let torque = self.orientation.conjugate() * (loads.torque - cg.cross(loads.force));
        // Euler's rigid body equation in hull axes, then a Lie-group
        // update. The incremental rotation leaves its own axis invariant.
        let spin = inertia.inverse * (torque - angular.cross(inertia.tensor * angular));
        let angular = angular + dt * spin;
        self.angular_velocity = self.orientation * angular;
        self.orientation = (self.orientation * Quat::from_scaled_axis(angular * dt)).normalize();
        // Integrate translation at the actual CG, then recover the public
        // position and velocity at the hull's design waterline origin.
        let next_cg = self.orientation * inertia.center;
        let velocity = velocity + loads.force * (dt / inertia.mass);
        self.position += dt * velocity + (cg - next_cg);
        self.velocity = velocity - self.angular_velocity.cross(next_cg);
    }
}

/// Slew an actuator without overshooting.
fn approach(value: f32, target: f32, travel: f32) -> f32 {
    value + (target - value).clamp(-travel, travel)
}
