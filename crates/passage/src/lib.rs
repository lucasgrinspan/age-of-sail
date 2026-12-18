//! Headless, fixed-tick sea trials. No renderer, OS input, or wall clock.
//!
//! A host applies [Order]s at the start of ticks. Each ship then observes the
//! same sea at the same instant. World coordinates are local to one tangent
//! patch, in metres (X east, Y up, Z south). No camera-dependent dynamics.
//!
//! ```
//! use glam::{DVec2, Vec3Swizzles};
//! use passage::{HZ, Launch, Order, Scenario, Simulation};
//!
//! let launch = Launch::new(Scenario::Crossing);
//! let anchor = DVec2::new(19_337_541.125, -17_202_191.75);
//! let mut sim = Simulation::new_at(launch, anchor);
//! sim.set_wakes(true);
//! let issued = sim.issue(0, Order::Course(0.0)).unwrap();
//! assert_eq!(issued.tick, 0);
//!
//! for _ in 0..20 * HZ {
//!     if sim.tick == 16 * HZ {
//!         sim.issue(0, Order::Canvas(0.6));
//!         sim.set_weather(Scenario::Chop.water(), 24.);
//!     }
//!     sim.step();
//! }
//!
//! let fix = sim.absolute_xz(0).unwrap();
//! let p = sim.player().position.xz();
//! let water = sim.sample_water(0, p);
//! assert!(fix.is_finite() && water.velocity.is_finite());
//! ```
mod air;
pub mod bay;
pub mod current;
mod fleet;
mod gust;
mod scenario;
mod start;
pub mod surf;
pub mod wakes;

use glam::{DVec2, Vec2, Vec3, Vec3Swizzles};
pub use gust::RigWind;
pub use ocean::{Ocean, SeaState, Weather};
use rayon::prelude::*;
pub use scenario::{Launch, Outfit, Scenario};
pub use start::{LaunchPlan, VesselStart, Watch};
pub use vessel::{HullClass, Ship, ShipSpec, WaterSample};

pub const HZ: u64 = 60;
pub const STEP: f32 = 1. / HZ as f32;
pub const KNOTS: f32 = 3600. / 1852.;

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Order {
    /// Signed fraction of maximum wheel angle, positive to starboard.
    Helm(f32),
    /// Ask the helmsman to hold a heading in radians clockwise from north.
    Course(f32),
    /// Set the whole rig by area, working up through successive tiers.
    Canvas(f32),
    /// Set one sail by area, preserving all other sail orders.
    Sail(usize, f32),
    /// Signed brace/sheet angle, or None to return this sheet to the crew.
    Trim(usize, Option<f32>),
    AutoTrim,
    /// Yards athwartships, fore-and-aft sheets eased to their limits.
    /// Whether a sail backs or draws then depends on apparent wind.
    SquareYards,
    Direct(bool),
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Issued {
    pub tick: u64,
    pub ship: usize,
    pub order: Order,
}

pub struct Simulation {
    pub ocean: Ocean,
    pub launch: Launch,
    pub tick: u64,
    /// Fixed reference for marks, terrain and the formation's start.
    anchor: DVec2,
    // Difference between regional advection and the water mass carrying
    // the flagship's short-range wake.
    drift_correction: DVec2,
    ships: Vec<Ship>,
    pilots: Vec<fleet::Pilot>,
    winds: Vec<RigWind>,
    surf: Option<surf::Surf>,
    bed: Option<vessel::Seabed>,
    reaction: Option<vessel::GroundReaction>,
    fleet: fleet::Squadron,
    wakes: wakes::Wakes,
    air: air::Air,
    forecast: bool,
    /// Number of consecutive pairs of marks cleared in Glasswater Bay.
    pub gates: usize,
    /// True on ticks with an impulse against the Glasswater chart.
    pub grounded: bool,
}

impl Simulation {
    pub fn new(launch: Launch) -> Self {
        Self::new_at(launch, DVec2::ZERO)
    }

    /// Spawn the trial at a point in a horizontal Cartesian chart. Keep these
    /// coordinates separate from the ship's small, local f32 pose.
    pub fn new_at(launch: Launch, anchor: DVec2) -> Self {
        let mut plan = launch.plan();
        plan.anchor = anchor;
        Self::from_plan(plan)
    }

    /// Start a new local patch with a custom sea, fleet and initial watch
    /// assignments. See [LaunchPlan] for an example.
    pub fn from_plan(plan: LaunchPlan) -> Self {
        let launch = Launch {
            scenario: plan.scenario,
            hull: plan.flagship.spec.class,
            outfit: plan.outfit,
            ships: 1 + plan.escorts.len(),
            seed: plan.seed,
        };
        let anchor = plan.anchor;
        let mut ocean = Ocean::new(plan.weather, launch.seed);
        ocean.set_origin(anchor);
        if launch.in_bay() {
            ocean.set_coast(Some(bay::COAST.at(anchor + bay::CENTER.as_dvec2())));
        }
        let field = Flow::for_launch(launch, Vec2::ZERO, &ocean);
        let (mut ships, pilots): (Vec<Ship>, _) = std::iter::once(plan.flagship)
            .chain(plan.escorts)
            .map(|start| start.spawn(&ocean, field))
            .unzip();
        // The first setting of the yards gives each centre of effort a
        // position. Refine it in the local air before shedding any wakes.
        let winds = ships
            .iter_mut()
            .map(|ship| {
                let mut wind = RigWind::default();
                wind.sample(&ocean, ship);
                ship.prepare_with_wind(wind.midships, &wind.offsets);
                wind
            })
            .collect();
        Self {
            ocean,
            launch,
            tick: 0,
            anchor,
            drift_correction: DVec2::ZERO,
            bed: launch.in_bay().then(|| vessel::Seabed::new(&ships[0].spec)),
            reaction: None,
            ships,
            pilots,
            winds,
            surf: launch.in_bay().then(surf::Surf::new),
            fleet: fleet::Squadron::default(),
            wakes: wakes::Wakes::default(),
            air: air::Air::default(),
            forecast: plan.squall,
            gates: 0,
            grounded: false,
        }
    }

    /// East and south coordinates of a ship on this unbounded plane.
    pub fn absolute_xz(&self, id: usize) -> Option<DVec2> {
        self.ships
            .get(id)
            .map(|s| self.ocean.origin() + s.position.xz().as_dvec2())
    }

    /// Add this offset to a launch-relative chart point to get local metres.
    pub fn chart_offset(&self) -> Vec2 {
        (self.anchor - self.ocean.origin()).as_vec2()
    }

    /// Move the numerical origin, preserving every absolute location. Hosts
    /// with additional entities should apply the returned XZ displacement.
    /// The origin should stay near the ships to maintain f32 precision.
    pub fn rebase(&mut self, new_origin: DVec2) -> Vec2 {
        let shift = self.ocean.origin() - new_origin;
        self.ocean.set_origin(new_origin);
        for ship in &mut self.ships {
            let p = (ship.position.xz().as_dvec2() + shift).as_vec2();
            ship.position.x = p.x;
            ship.position.z = p.y;
        }
        self.wakes.rebase(shift);
        shift.as_vec2()
    }

    pub fn ships(&self) -> &[Ship] {
        &self.ships
    }
    pub fn player(&self) -> &Ship {
        &self.ships[0]
    }
    /// Estimated under-keel clearance in charted water, in metres. Uses
    /// the five grounding stations, the tide and loaded draft. Excludes
    /// individual waves. Open ocean has no depth chart and returns None.
    pub fn under_keel(&self) -> Option<f32> {
        self.launch
            .in_bay()
            .then(|| bay::under_keel(self.player(), self.weather().tide, self.chart_offset()))
    }

    /// Reaction of the chart bed on the moulded hull at the last step.
    /// Separate from the lateral constraints at cliffs and rocks.
    pub fn ground_reaction(&self) -> Option<vessel::GroundReaction> {
        self.reaction
    }

    /// Record the flagship's applied waterplane, rudder and body loads.
    pub fn trace_forces(&mut self, enabled: bool) {
        self.ships[0].trace_forces(enabled);
    }
    pub fn heading_order(&self) -> Option<f32> {
        self.pilots[0].course
    }
    pub fn weather(&self) -> Weather {
        self.weather_at(self.player().position.xz())
    }

    /// Conditions at a local point. Includes set and drift over the
    /// charted bottom, before the ship's own wake and sail loads.
    pub fn weather_at(&self, p: Vec2) -> Weather {
        let mut w = self.ocean.weather(p);
        if self.launch.in_bay() {
            w.current = bay::CURRENTS.sample(p - self.chart_offset(), w.current, w.tide);
        }
        w
    }

    /// Extra advection of the flagship's local pressure patch due to
    /// nonuniform currents. The ocean drift itself stays regional.
    pub fn wake_drift_offset(&self, seconds: f32) -> DVec2 {
        let Some(flow) = Flow::for_launch(self.launch, self.chart_offset(), &self.ocean) else {
            return DVec2::ZERO;
        };
        self.drift_correction
            + flow.delta(self.player().position.xz()).as_dvec2() * f64::from(seconds)
    }

    /// Simulate water running over a particular ship's deck. This opt-in,
    /// per-hull grid changes the vessel's loads, so choose ships consistently
    /// across peers and replays. Enabling on a ship with a grid keeps its state.
    pub fn set_deck_water(&mut self, id: usize, enabled: bool) -> bool {
        let Some(ship) = self.ships.get_mut(id) else {
            return false;
        };
        ship.set_deck_water(enabled);
        true
    }

    /// Couple hulls through each other's dispersive waves. Disabled by
    /// default. Enabling starts new histories and disabling releases them.
    /// A solo ship never allocates any interaction grids.
    pub fn set_wakes(&mut self, enabled: bool) {
        self.wakes.set(enabled, &self.ships);
    }

    /// Whether ship-wave interactions were requested for this simulation.
    pub fn wakes_enabled(&self) -> bool {
        self.wakes.enabled()
    }

    /// Couple rigs through the air. Off by default, like water wakes.
    /// Disabling releases all stored history. A solitary ship has no shadow.
    pub fn set_wind_shadows(&mut self, enabled: bool) {
        self.air.set(enabled, &self.ships);
    }

    pub fn wind_shadows_enabled(&self) -> bool {
        self.air.enabled()
    }

    /// Mean change in the 10 m wind across this rig from other ships on
    /// the last tick, world XZ m/s. Regional weather remains undisturbed.
    pub fn wind_delta(&self, id: usize) -> Vec2 {
        self.air.sample(id).0
    }

    /// Air supplied to a rig at the last step, including the gusts and
    /// other ships' disturbances. The positions are from before integration.
    pub fn rig_wind(&self, id: usize) -> Option<&RigWind> {
        self.winds.get(id)
    }

    /// Disturbance from other ships only. Add it to the regional wind at
    /// this sail's location before applying shear and ship motion.
    pub fn sail_wind_delta(&self, id: usize, sail: usize) -> Option<Vec2> {
        self.ships.get(id)?.sails.get(sail)?;
        let (mean, offsets) = self.air.sample(id);
        Some(mean + offsets.get(sail).copied().unwrap_or(Vec2::ZERO))
    }

    /// Only disturbances from ships other than `target`, at local XZ.
    /// An index outside the fleet includes every ship. Inactive water has
    /// zero elevation and velocity, with an upward vertical normal.
    pub fn wake_sample(&self, target: usize, local_xz: Vec2) -> WaterSample {
        self.wakes.add_at(target, local_xz, WaterSample::default())
    }

    /// Near-shore water and wet ground in chart space, when sailing in the bay.
    pub fn surf(&self) -> Option<&surf::Surf> {
        self.surf.as_ref()
    }

    /// Combined local water at any point, including tide, current, ambient
    /// waves and all enabled wakes except the target ship's own wave.
    pub fn sample_water(&self, target: usize, local_xz: Vec2) -> WaterSample {
        let offset = self.chart_offset();
        let flow = Flow::for_launch(self.launch, offset, &self.ocean);
        let mut water = ambient(&self.ocean, local_xz, flow);
        if let Some(surf) = &self.surf {
            water = surf.apply(local_xz - offset, water);
        }
        self.wakes.add_at(target, local_xz, water)
    }

    /// A host changing the weather takes over from the scenario's forecast.
    pub fn set_weather(&mut self, state: SeaState, seconds: f32) {
        self.forecast = false;
        self.ocean.transition(state, seconds);
    }

    /// The same path services window input, headless replays and other
    /// controllers. Invalid indices or non-finite orders have no effect.
    pub fn issue(&mut self, id: usize, order: Order) -> Option<Issued> {
        let ship = self.ships.get_mut(id)?;
        let watch = self.pilots.get_mut(id)?;
        match order {
            Order::Helm(helm) if helm.is_finite() => {
                ship.orders.helm = helm.clamp(-1., 1.);
                watch.course = None;
            }
            Order::Course(rad) if rad.is_finite() => {
                watch.course = Some(rad.rem_euclid(std::f32::consts::TAU));
            }
            Order::Canvas(f) if f.is_finite() => ship.set_canvas(f),
            Order::Sail(i, f) if i < ship.sails.len() && f.is_finite() => ship.set_sail(i, f),
            Order::Trim(i, a) if i < ship.sails.len() && a.is_none_or(f32::is_finite) => {
                ship.trim(i, a)
            }
            Order::AutoTrim => ship.auto_trim(),
            Order::SquareYards => {
                let right = ship.forward().cross(Vec3::Y);
                let lee = ship.apparent_wind.dot(right).signum();
                for i in 0..ship.sails.len() {
                    let plan = &ship.spec.sails[i];
                    let angle = if plan.kind == vessel::SailKind::Square {
                        0.
                    } else {
                        lee * plan.limit
                    };
                    ship.trim(i, Some(angle));
                }
            }
            Order::Direct(direct) => {
                ship.orders.direct = direct;
            }
            _ => return None,
        }
        watch.keep_station = false;
        Some(Issued {
            tick: self.tick,
            ship: id,
            order,
        })
    }

    /// Integrate one tick. When the player crosses a kilometre, move the
    /// origin in whole 1024 m cells. External hosts can observe this via
    /// [Ocean::origin] or keep long-lived coordinates with [Self::absolute_xz].
    pub fn step(&mut self) {
        if self.forecast {
            if self.tick == HZ * 16 {
                self.ocean.transition(SeaState::storm(), 27.);
            } else if self.tick == HZ * 70 {
                self.ocean.transition(SeaState::swell(), 39.);
            }
        }
        self.air.update(&self.ships, &self.ocean, self.tick);
        self.wakes.advance(&self.ships, &self.ocean, self.tick);
        self.ocean.advance(STEP);
        self.wakes.align(&self.ships, &self.ocean, self.tick + 1);
        let chart = self.chart_offset();
        let water = &self.ocean;
        let flow = Flow::for_launch(self.launch, chart, water);
        if let Some(flow) = flow {
            if let Some(bank) = &mut self.surf {
                bank.step(self.ships[0].position.xz(), water, flow, self.tick + 1);
            }
            self.drift_correction +=
                flow.delta(self.player().position.xz()).as_dvec2() * f64::from(STEP);
        }
        let n = self.ships.len();
        if n > 1 {
            self.fleet.update(
                &mut self.ships,
                &mut self.pilots,
                water,
                self.tick,
                self.anchor,
            );
        }
        let origin = self.player().position.xz();
        let advance = |(id, (ship, air)): (usize, (&mut Ship, &mut RigWind))| {
            let watch = &self.pilots[id];
            if let Some(goal) = watch.course {
                ship.orders.helm = ship.steer_to(goal);
            }
            air.sample(water, ship);
            air.disturb(self.air.sample(id));
            let query = |p: Vec2| {
                let mut local = ambient(water, p, flow);
                if let Some(surf) = &self.surf {
                    local = surf.apply(p - chart, local);
                }
                self.wakes.at_hull(id, p, local)
            };
            if ship.position.xz().distance_squared(origin) > 260. * 260. {
                ship.step_with_wind_coarse(STEP, air.midships, &air.offsets, query);
            } else {
                ship.step_with_wind(STEP, air.midships, &air.offsets, query);
            }
        };
        if n >= 48 {
            self.ships
                .par_iter_mut()
                .zip(&mut self.winds)
                .enumerate()
                .with_min_len(12)
                .for_each(advance);
        } else {
            self.ships
                .iter_mut()
                .zip(&mut self.winds)
                .enumerate()
                .for_each(advance);
        }
        self.fleet.contact(&mut self.ships);
        if self.launch.in_bay() {
            let tide = self.weather().tide;
            self.grounded = bay::grounding(&mut self.ships[0], tide, chart);
            if let Some(bed) = self.bed.as_mut() {
                let ship = &mut self.ships[0];
                let up = (ship.orientation * Vec3::Y).y;
                let lowest = ship.position.y
                    - ship.spec.draft
                    - (1. - up * up).max(0.).sqrt() * ship.spec.length * 0.58;
                let bearing = bed.resolve(ship, 0.51, |p| {
                    if lowest > -4.8 {
                        bay::ground(p - chart)
                    } else {
                        -bay::sounding(p - chart)
                    }
                });
                self.grounded |= bearing.clearance <= 0.;
                self.reaction = Some(bearing);
            }
            if let Some(gate) = bay::CHANNEL.get(self.gates)
                && gate.crossed(origin - chart, self.player().position.xz() - chart)
            {
                self.gates += 1;
            }
        }
        const CELL: f32 = 1024.;
        let local = self.player().position.xz();
        if local.abs().max_element() > CELL {
            let offset = (local / CELL).round() * CELL;
            self.rebase(self.ocean.origin() + offset.as_dvec2());
        }
        self.tick += 1;
    }
}

// Hold the two spatially uniform forcing terms for all probes on a tick.
#[derive(Clone, Copy)]
struct Flow {
    offset: Vec2,
    regional: Vec2,
    tide: f32,
}

impl Flow {
    fn for_launch(launch: Launch, offset: Vec2, ocean: &Ocean) -> Option<Self> {
        launch.in_bay().then(|| {
            let w = ocean.weather(Vec2::ZERO);
            Self {
                offset,
                regional: w.current,
                tide: w.tide,
            }
        })
    }
    fn delta(self, p: Vec2) -> Vec2 {
        bay::CURRENTS.sample(p - self.offset, self.regional, self.tide) - self.regional
    }
}

fn ambient(ocean: &Ocean, p: Vec2, flow: Option<Flow>) -> WaterSample {
    let mut s = ocean.sample(p);
    if let Some(flow) = flow {
        let delta = flow.delta(p);
        s.velocity.x += delta.x;
        s.velocity.z += delta.y;
    }
    WaterSample {
        height: s.height,
        normal: s.normal,
        velocity: s.velocity,
    }
}
