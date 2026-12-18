//! Wind, tides and a shared directional ocean in metres and seconds.
//!
//! [`Ocean`] owns the simulation clock. Advance it once per fixed tick, then
//! pass the same read-only ocean to every ship and render the result. There is
//! no per-vessel random wave state. A positive X velocity travels east, a
//! negative Z velocity north. Sample positions are horizontal (X, Z) in the
//! local frame defined by [`Ocean::set_origin`].
//!
//! ```
//! use glam::Vec2;
//! use ocean::{Ocean, SeaState};
//! let mut water = Ocean::new(SeaState::swell(), 42);
//! water.advance(1.0 / 60.0);
//! let bow = water.sample(Vec2::new(0.0, -12.0));
//! let wind = water.weather(Vec2::ZERO).wind;
//! assert!(bow.normal.y > 0.0);
//! assert!(wind.length() > 0.0);
//! ```

mod coast;
pub use coast::Coast;
#[cfg(feature = "gpu")]
pub use coast::GpuCoast;

#[cfg(feature = "gpu")]
mod gpu;
mod physics;
#[cfg(feature = "gpu")]
mod pressure;
mod spectrum;
mod weather;
#[cfg(feature = "gpu")]
mod wind;
#[cfg(feature = "gpu")]
pub use wind::{GpuWind, WIND_WGSL};

#[cfg(feature = "gpu")]
pub use gpu::GpuOcean;
#[cfg(feature = "gpu")]
pub use pressure::GpuPressure;
pub use weather::{SeaState, Swell, Tide, Weather};

use glam::{DVec2, Vec2, Vec3};
use physics::Physics;
use spectrum::Spectrum;
use weather::{Atmosphere, Conditions};

/// World-space repeat length of each band in metres, longest first.
/// Deliberately avoid a common short period between patches.
pub const LENGTHS: [f32; 4] = [1_187.0, 191.0, 31.0, 4.93];

// Reduce in double precision before passing positions to either FFT grid.
// The wave phase at a local point p depends on (p + origin - drift) / length.
fn wrapped_uv(meters: DVec2, band: usize) -> Vec2 {
    (meters / f64::from(LENGTHS[band])).fract().as_vec2()
}

/// A point on the *displaced* surface at a requested horizontal position.
#[derive(Clone, Copy, Debug)]
pub struct WaterSample {
    /// Elevation above chart datum, including tide.
    pub height: f32,
    /// Unit vector pointing out of the water.
    pub normal: Vec3,
    /// Material velocity including wave orbits, tidal stream and mean set.
    pub velocity: Vec3,
}

/// CPU simulation. A GPU, window, or render thread is never needed here.
pub struct Ocean {
    seed: u64,
    time: f64,
    origin: DVec2,
    target: SeaState,
    atmosphere: Atmosphere,
    conditions: Conditions,
    spectrum: Spectrum,
    physics: Physics,
    coastal: Option<Box<coast::Coastal>>,
    drift: DVec2,
    wind_drift: DVec2,
}

impl Ocean {
    pub fn new(state: SeaState, seed: u64) -> Self {
        let spectrum = Spectrum::new(state, seed);
        let atmosphere = Atmosphere::new(state);
        let conditions = atmosphere.conditions(0.0);
        let mut physics = Physics::new();
        physics.update(&spectrum, 0.0, DVec2::ZERO, true);
        Self {
            seed,
            time: 0.0,
            origin: DVec2::ZERO,
            target: state,
            atmosphere,
            conditions,
            spectrum,
            physics,
            coastal: None,
            drift: DVec2::ZERO,
            wind_drift: DVec2::ZERO,
        }
    }

    pub fn time(&self) -> f64 {
        self.time
    }

    /// Absolute east and south coordinates of the local origin, in metres.
    /// Initially zero.
    pub fn origin(&self) -> DVec2 {
        self.origin
    }

    /// Set the absolute coordinates of local (0, 0). Callers must translate
    /// their own positions by `old_origin - new_origin`. This preserves the
    /// phases, weather, interpolation interval, elapsed time and physical
    /// drift. The next GPU update uses local coordinates in this same frame.
    ///
    /// ```
    /// use glam::{DVec2, Vec2};
    /// use ocean::{Ocean, SeaState};
    /// let mut sea = Ocean::new(SeaState::swell(), 19);
    /// let ship = DVec2::new(16_450_012.75, -8_000_313.5);
    /// sea.set_origin(ship);
    /// let before = sea.sample(Vec2::ZERO);
    /// sea.set_origin(ship + DVec2::new(512.0, -256.0));
    /// let after = sea.sample((ship - sea.origin()).as_vec2());
    /// assert!((before.height - after.height).abs() < 0.001);
    /// ```
    pub fn set_origin(&mut self, origin: DVec2) {
        assert!(origin.is_finite());
        self.origin = origin;
        self.physics.set_offset(self.drift - origin);
        if let Some(mut patch) = self.coastal.take() {
            patch.rebase(self);
            self.coastal = Some(patch);
        }
    }

    /// Attach a chart to the active wave spectrum. Pass `None` to release
    /// all local propagation state. Inside a chart, [Self::sample] includes
    /// wave shadow, refraction, shoaling and depth-limited breaking.
    pub fn set_coast(&mut self, chart: Option<Coast>) {
        self.coastal = chart.map(|chart| Box::new(coast::Coastal::new(self, chart)));
    }

    /// The currently attached chart, if any.
    pub fn coast(&self) -> Option<&Coast> {
        self.coastal.as_ref().map(|patch| &patch.chart)
    }

    /// Integrated tidal and mean current displacement in XZ metres,
    /// independent of the local origin.
    pub fn drift(&self) -> DVec2 {
        self.drift
    }

    /// Integrated air displacement used for gust advection in XZ metres,
    /// independent of the local origin.
    pub fn wind_drift(&self) -> DVec2 {
        self.wind_drift
    }

    /// Water and air drift a short time after this tick. Suitable for
    /// phase-coherent display between updates. No CPU probes are advanced.
    pub fn drifts_after(&self, seconds: f32) -> (DVec2, DVec2) {
        assert!(seconds >= 0. && seconds.is_finite());
        if seconds == 0. {
            return (self.drift, self.wind_drift);
        }
        let (water, air) = self
            .atmosphere
            .drift(self.time, self.time + f64::from(seconds));
        (self.drift + water, self.wind_drift + air)
    }

    /// Last requested regional conditions, including any transition still
    /// under way. Use [Self::weather] to read current local conditions.
    pub fn target(&self) -> SeaState {
        self.target
    }

    /// Start a veer, squall or other change of weather. Air reaches the target
    /// in `seconds`, the wind sea takes a little longer and the longest waves
    /// retain energy for 1.75 times as long. Interruptible. Pass zero for a cut.
    pub fn transition(&mut self, target: SeaState, seconds: f32) {
        assert!(seconds.is_finite() && seconds >= 0.0);
        let weights = self
            .coastal
            .as_ref()
            .map(|_| std::array::from_fn(|i| self.spectrum.bands[i].at(self.time).weight));
        self.target = target;
        self.atmosphere.transition(self.time, target, seconds);
        self.spectrum
            .transition(target, self.seed, self.time, seconds);
        self.conditions = self.atmosphere.conditions(self.time);
        self.physics
            .update(&self.spectrum, self.time, self.drift - self.origin, true);
        if let Some(mut patch) = self.coastal.take() {
            patch.transition(self, weights);
            self.coastal = Some(patch);
        }
    }

    /// Advance by a nonnegative interval. May skip ticks for a time jump, with
    /// no frequency quantization and no iterative wave integration.
    pub fn advance(&mut self, dt: f32) {
        assert!(dt.is_finite() && dt >= 0.0);
        if dt == 0.0 {
            return;
        }
        let next = self.time + f64::from(dt);
        let (water, air) = self.atmosphere.drift(self.time, next);
        self.time = next;
        self.drift += water;
        self.wind_drift += air;
        self.conditions = self.atmosphere.conditions(self.time);
        self.physics
            .update(&self.spectrum, self.time, self.drift - self.origin, false);
        if let Some(mut patch) = self.coastal.take() {
            patch.update(self);
            self.coastal = Some(patch);
        }
    }

    /// Air and sea velocities at local XZ. Subtract the ship's velocity
    /// from the air velocity to obtain apparent wind.
    pub fn weather(&self, xz: Vec2) -> Weather {
        self.conditions
            .sample(self.origin + xz.as_dvec2(), self.wind_drift, self.seed)
    }

    /// Water at local XZ. Hull dynamics use the two longest bands. Ripples below the
    /// four-to-six-metre crossover are resolved by the GPU for lighting, not
    /// aliased onto a sparse set of buoyancy probes.
    pub fn sample(&self, xz: Vec2) -> WaterSample {
        if let Some(patch) = self.coastal.as_ref() {
            return patch.sample(self, xz);
        }
        self.physics.sample(xz, self.conditions)
    }
}
