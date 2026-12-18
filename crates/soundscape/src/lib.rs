//! Stereo sailing sound synthesized from the local vessel and weather.
//! No audio hardware or samples are required for offline rendering.
//!
//! ```
//! use soundscape::{Cue, Scene, Synth};
//! let mut synth = Synth::new(48_000, 123);
//! let mut tick = [0.; 2 * 800];
//! synth.update(Scene { wind: 9.5, speed: 6., ..Scene::default() });
//! synth.cue(Cue::Canvas);
//! synth.render(&mut tick);
//! assert!(tick.iter().any(|&x| x.abs() > 0.001));
//! ```

use glam::Vec3;
use vessel::{SailStatus, Ship};

mod dsp;
mod foley;
mod synth;
pub use synth::Synth;

mod live;
pub use live::Audio;

/// Discrete orders and environmental events. Play `Thunder` after the
/// sound propagation delay associated with a visible strike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    Helm,
    Canvas,
    Brace,
    Thunder,
}

/// One snapshot per simulation step. Distances are metres, velocities are m/s.
/// Positive pan places the sound to the listener's right.
#[derive(Debug, Clone, Copy)]
pub struct Scene {
    /// Camera distance from midships.
    pub distance: f32,
    /// Hull length controls timber and slamming resonances.
    pub length: f32,
    /// Apparent wind speed at the ship.
    pub wind: f32,
    /// Direction from which the wind arrives, projected onto camera right.
    pub wind_pan: f32,
    /// Ship's forward axis projected onto camera right.
    pub bow_pan: f32,
    /// Absolute forward speed through the water.
    pub speed: f32,
    /// Absolute vertical orbital velocity under the hull.
    pub heave: f32,
    /// Bow entry speed at the most recent physics tick.
    pub impact: f32,
    /// Shallow flow energy on the weather deck, 0 to 1.
    pub deck_rush: f32,
    /// Projection of the active flow centre onto camera right.
    pub deck_pan: f32,
    /// Incoming and draining discharge, cubic metres per second.
    pub intake: f32,
    pub drainage: f32,
    /// Distance-attenuated kinetic power of surf hitting the shore, kW.
    pub shore: f32,
    /// Bearing of the active surf projected onto camera right.
    pub shore_pan: f32,
    /// Rate of rocking around the long and transverse axes, in rad/s.
    pub strain: f32,
    /// Fraction of total sail area luffing.
    pub luffing: f32,
    /// Fraction of total sail area being hauled.
    pub hauling: f32,
    /// Local rainfall from zero to one.
    pub rain: f32,
    /// Local storm intensity from zero to one.
    pub storm: f32,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            distance: 50.,
            length: 29.,
            wind: 0.,
            wind_pan: 0.,
            bow_pan: 0.,
            speed: 0.,
            heave: 0.,
            impact: 0.,
            deck_rush: 0.,
            deck_pan: 0.,
            intake: 0.,
            drainage: 0.,
            shore: 0.,
            shore_pan: 0.,
            strain: 0.,
            luffing: 0.,
            hauling: 0.,
            rain: 0.,
            storm: 0.,
        }
    }
}

impl Scene {
    /// `camera_right` is the world direction of screen right. Rain and storm
    /// are local intensities between zero and one. Set `distance` for zoom.
    pub fn from_ship(ship: &Ship, camera_right: Vec3, rain: f32, storm: f32) -> Self {
        let right = camera_right.normalize_or_zero();
        let mut luffing = 0.;
        let mut hauling = 0.;
        let mut total = 0.;
        for (i, (cloth, sail)) in ship.sails.iter().zip(&ship.spec.sails).enumerate() {
            total += sail.area;
            if ship.sail_status(i) == SailStatus::Luffing {
                luffing += cloth.set * sail.area;
            }
            hauling += (10. * (cloth.target - cloth.set).abs()).min(1.) * sail.area;
        }
        let local_rate = ship.orientation.conjugate() * ship.angular_velocity;
        let mut deck_rush = 0.;
        let mut deck_pan = 0.;
        let mut intake = 0.;
        let mut drainage = 0.;
        if let Some(water) = ship.deck_water().filter(|w| w.volume() > 0.) {
            let [nx, nz] = water.size();
            let a = water.cell_size().element_product();
            let mut power = 0.;
            let mut centroid = glam::Vec2::ZERO;
            // Weight the location by kinetic energy and entrained air.
            // A stationary puddle should be almost silent.
            for (k, c) in water.cells().iter().enumerate() {
                if c.depth <= 0. {
                    continue;
                }
                let weight = c.depth * (c.velocity.length_squared() + 0.4 * c.foam);
                power += weight;
                centroid += weight * glam::Vec2::new((k % nx) as f32 + 0.5, (k / nx) as f32 + 0.5);
            }
            intake = water.inflow();
            drainage = water.outflow();
            let energy = power * a;
            deck_rush = (energy / (energy + 3.8)).sqrt();
            if power > 0.00001 {
                let at =
                    centroid / power / glam::Vec2::new(nx as f32, nz as f32) * 2. - glam::Vec2::ONE;
                let p = ship.orientation * Vec3::new(at.x, 0., at.y);
                deck_pan = p.dot(right).clamp(-1., 1.);
            }
        }
        Self {
            length: ship.spec.length,
            wind: ship.apparent_wind.length(),
            wind_pan: -ship.apparent_wind.normalize_or_zero().dot(right),
            bow_pan: ship.forward().dot(right),
            speed: ship.log_speed().abs(),
            heave: ship.water_velocity.y.abs(),
            impact: ship.bow_impact,
            deck_rush,
            deck_pan,
            intake,
            drainage,
            shore: 0.,
            shore_pan: 0.,
            strain: local_rate.x.hypot(local_rate.z),
            luffing: luffing / total.max(1.),
            hauling: hauling / total.max(1.),
            rain,
            storm,
            ..Default::default()
        }
    }
}
