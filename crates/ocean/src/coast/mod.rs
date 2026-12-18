//! Local wave transformation over a fixed depth chart. The offshore Fourier
//! fields remain the source of every wave. Two incoming swell systems and
//! the local wind sea have separate propagation maps in each physical band.

mod chart;
#[cfg(feature = "gpu")]
mod gpu;
#[cfg(feature = "gpu")]
pub use gpu::GpuCoast;

use crate::{
    LENGTHS, Ocean, WaterSample,
    physics::{Grid, Physics, Surface, Transform},
    spectrum::{self, WindSea},
    weather::smoothstep,
};
use chart::{Atlas, DEPTH, LEVELS, SIDE, TideBlend, Train, Transfer};
use glam::{DVec2, Vec2, Vec3, Vec3Swizzles, Vec4, Vec4Swizzles};
use std::{f32::consts::TAU, sync::Arc};

/// Immutable, reusable bathymetry and directional propagation tables for a
/// square of charted water. Cloning is cheap, including across simulations.
/// [Ocean::set_coast] adds the time-varying waves separately.
#[derive(Clone)]
pub struct Coast {
    center: DVec2,
    width: f32,
    atlas: Arc<Atlas>,
}

impl Coast {
    /// Bake at a chart change or load screen. The depth function receives
    /// the east/south offset in metres from the chart centre. Return signed
    /// metres below chart datum, positive underwater and negative on land.
    /// The centre itself is an absolute coordinate in double precision.
    pub fn new(center: DVec2, width_m: f32, depth: impl Fn(Vec2) -> f32) -> Self {
        assert!(center.is_finite() && width_m.is_finite() && width_m > 0.);
        Self {
            center,
            width: width_m,
            atlas: Arc::new(Atlas::new(width_m, depth)),
        }
    }

    /// Share the propagation solution at a different absolute location.
    pub fn at(&self, center: DVec2) -> Self {
        assert!(center.is_finite());
        Self {
            center,
            ..self.clone()
        }
    }

    /// Absolute chart centre, east and south in metres.
    pub fn center(&self) -> DVec2 {
        self.center
    }

    /// Edge length in metres.
    pub fn width(&self) -> f32 {
        self.width
    }
}

// In each band the full real field already exists. Its quadrature and
// both quadratures of each swell suffice to recover all three analytic
// fields by subtraction, including the residual wind sea.
const AUX: usize = 5;
const GROUPS: usize = 3;
const CELLS: usize = SIDE * SIDE;

struct Layer {
    transform: Transform,
    coefficients: [Vec<Vec4>; AUX],
    grids: [Grid; AUX],
    enabled: [bool; AUX],
    from: [Vec<Transfer>; GROUPS],
    to: [Vec<Transfer>; GROUPS],
    // Bernstein coefficients for the variances of the travelling families.
    energy: [Vec3; 3],
    band: usize,
}

/// Condition three independent Gaussian components on their already-drawn
/// offshore sum. This preserves the covariance of each family and their
/// exact sum for this seed without modifying the offshore random stream.
fn split(h: Vec2, variance: Vec3, seed: u64, id: usize) -> [Vec2; 2] {
    let sum = variance.element_sum();
    if sum == 0. {
        return [Vec2::ZERO; 2];
    }
    let [a, b, wind] = std::array::from_fn(|j| {
        let salt = [
            0x1c02_6834_352e_ade7,
            0xa3b3_5a71_862b_c91d,
            0x8f59_4e81_21a6_b4bf,
        ][j];
        spectrum::gaussian(seed ^ salt, id) * (0.5 * variance[j].sqrt())
    });
    let residual = h - (a + b + wind);
    [
        a + residual * (variance.x / sum),
        b + residual * (variance.y / sum),
    ]
}

fn quadrature(pair: Vec4) -> Vec4 {
    Vec4::new(pair.y, -pair.x, pair.w, -pair.z)
}

impl Layer {
    fn new(band: usize) -> Self {
        let maps = || std::array::from_fn(|_| vec![Transfer::IDENTITY; CELLS * LEVELS]);
        Self {
            transform: Transform::new(),
            coefficients: std::array::from_fn(|_| vec![Vec4::ZERO; spectrum::CELL_COUNT]),
            grids: std::array::from_fn(|i| Grid::auxiliary(band, i)),
            enabled: [false; AUX],
            from: maps(),
            to: maps(),
            energy: [Vec3::ZERO; 3],
            band,
        }
    }

    fn variance(&self, w: f32) -> Vec3 {
        let [a, b, c] = self.energy;
        a.lerp(b, w).lerp(b.lerp(c, w), w).max(Vec3::ZERO)
    }

    fn transition(&mut self, params: &Forcing<'_>, initial_weight: Option<f32>) {
        let Forcing { ocean, sea, atlas } = params;
        let band = self.band;
        let state = ocean.target;
        let dk = TAU / LENGTHS[band];
        let extent = spectrum::extent(band);
        let mut energy = [glam::DVec3::ZERO; 3];
        let mut gradient = glam::DVec3::ZERO;
        let offset = band * spectrum::CELL_COUNT;
        for z in -extent..=extent {
            for x in -extent..=extent {
                let k = Vec2::new(x as f32, z as f32) * dk;
                let magnitude = k.length();
                if magnitude == 0. || !spectrum::represented(band, magnitude) {
                    continue;
                }
                let i = spectrum::index(x, z, 0);
                let full = ocean.spectrum.coefficients[offset + i];
                let variance = Vec3::from_array(sea.components(magnitude, k / magnitude))
                    * (spectrum::window(band, TAU / magnitude) * dk * dk);
                let [a, b] = split(full.zw(), variance, ocean.seed, offset + i);
                let mut left = full.xy();
                for (index, end) in [(0, a), (2, b)] {
                    let old = self.coefficients[index][i];
                    let start = match initial_weight {
                        Some(w) => old.xy().lerp(old.zw(), w),
                        None => Vec2::ZERO,
                    };
                    let value = Vec4::new(start.x, start.y, end.x, end.y);
                    self.coefficients[index][i] = value;
                    self.coefficients[index + 1][i] = quadrature(value);
                    left -= start;
                }
                self.coefficients[4][i] = quadrature(full);
                let start = [
                    self.coefficients[0][i].xy(),
                    self.coefficients[2][i].xy(),
                    left,
                ];
                let end = [a, b, full.zw() - a - b];
                for j in 0..GROUPS {
                    let power = 2. * f64::from(end[j].length_squared());
                    energy[0][j] += 2. * f64::from(start[j].length_squared());
                    energy[1][j] += 2. * f64::from(start[j].dot(end[j]));
                    energy[2][j] += power;
                    gradient[j] += power * f64::from(magnitude);
                }
            }
        }
        self.energy = energy.map(|e| e.as_vec3());
        let used = self.energy[0] + self.energy[2];
        for (i, active) in self.enabled.iter_mut().enumerate() {
            let power = if i < 4 {
                used[i / 2]
            } else {
                used.element_sum()
            };
            *active = power > 1.0e-15;
            if !*active {
                self.grids[i].clear();
            }
        }
        let mut plans = [None; GROUPS];
        for (j, plan) in plans.iter_mut().enumerate() {
            if gradient[j] > 1.0e-14 {
                let (direction, spread) = if j < 2 {
                    let s = state.swell[j];
                    (s.direction, s.spread.clamp(0.06, 1.))
                } else {
                    (state.wind, if band == 0 { 0.46 } else { 0.72 })
                };
                let length = TAU * (energy[2][j] / gradient[j]) as f32;
                *plan = Some(Train {
                    direction,
                    spread,
                    length,
                });
            }
        }
        // Separate tide planes are independent. A private scoped group
        // avoids holding the application's task pool during chart changes.
        let retain = self.energy[0];
        std::thread::scope(|pool| {
            let mut source = self
                .from
                .each_mut()
                .map(|field| field.as_chunks_mut::<CELLS>().0.iter_mut());
            let mut target = self
                .to
                .each_mut()
                .map(|field| field.as_chunks_mut::<CELLS>().0.iter_mut());
            for idx in 0..LEVELS {
                let source = source.each_mut().map(|s| s.next().unwrap());
                let target = target.each_mut().map(|s| s.next().unwrap());
                pool.spawn(move || {
                    for (j, (old, new)) in source.into_iter().zip(target).enumerate() {
                        // Preserve the interpolated map on an interruption.
                        // Concluded fronts only need a bulk copy.
                        if let Some(w) = initial_weight {
                            if w == 1. {
                                old.copy_from_slice(new);
                            } else if w > 0. {
                                for (a, b) in old.iter_mut().zip(new.iter()) {
                                    *a = a.lerp(*b, w);
                                }
                            }
                        }
                        if let Some(train) = plans[j] {
                            atlas.project(train, idx, new);
                        } else {
                            new.copy_from_slice(old);
                        }
                        if retain[j] < 1.0e-10 || initial_weight.is_none() {
                            old.copy_from_slice(new);
                        }
                    }
                });
            }
        });
        self.update(ocean, true);
    }

    fn update(&mut self, ocean: &Ocean, reset: bool) {
        let b = ocean.spectrum.bands[self.band].without_setup();
        for ((g, c), active) in self
            .grids
            .iter_mut()
            .zip(&self.coefficients)
            .zip(self.enabled)
        {
            if !active {
                continue;
            }
            g.set_offset(ocean.drift() - ocean.origin());
            g.update(&mut self.transform, b, c, ocean.time(), reset);
        }
    }
}

struct Forcing<'a> {
    ocean: &'a Ocean,
    sea: WindSea,
    atlas: &'a Atlas,
}

pub(crate) struct Coastal {
    pub chart: Coast,
    center: Vec2,
    layers: [Layer; 2],
    #[cfg(feature = "gpu")]
    revision: Arc<()>,
    #[cfg(feature = "gpu")]
    history: Arc<()>,
}

impl Coastal {
    pub fn new(ocean: &Ocean, chart: Coast) -> Self {
        let mut coastal = Self {
            center: (chart.center - ocean.origin()).as_vec2(),
            chart,
            layers: std::array::from_fn(Layer::new),
            #[cfg(feature = "gpu")]
            revision: Arc::new(()),
            #[cfg(feature = "gpu")]
            history: Arc::new(()),
        };
        coastal.transition(ocean, None);
        coastal
    }

    pub fn transition(&mut self, ocean: &Ocean, initial: Option<[f32; 2]>) {
        let forcing = Forcing {
            ocean,
            sea: WindSea::new(ocean.target()),
            atlas: &self.chart.atlas,
        };
        let [low, high] = &mut self.layers;
        if std::thread::available_parallelism().is_ok_and(|n| n.get() >= 2 * LEVELS) {
            std::thread::scope(|pool| {
                pool.spawn(|| low.transition(&forcing, initial.map(|w| w[0])));
                high.transition(&forcing, initial.map(|w| w[1]));
            });
        } else {
            low.transition(&forcing, initial.map(|w| w[0]));
            high.transition(&forcing, initial.map(|w| w[1]));
        }
        #[cfg(feature = "gpu")]
        {
            self.revision = Arc::new(());
            if ocean.spectrum.bands[0].is_cut() {
                self.history = Arc::new(());
            }
        }
    }

    pub fn update(&mut self, ocean: &Ocean) {
        for layer in &mut self.layers {
            layer.update(ocean, false);
        }
    }

    pub fn rebase(&mut self, ocean: &Ocean) {
        self.center = (self.chart.center - ocean.origin()).as_vec2();
        for layer in &mut self.layers {
            for grid in &mut layer.grids {
                grid.set_offset(ocean.drift() - ocean.origin());
            }
        }
    }

    pub fn sample(&self, ocean: &Ocean, xz: Vec2) -> WaterSample {
        let u = (xz - self.center) / self.chart.width;
        if u.abs().max_element() >= 0.5 {
            return ocean.physics.sample(xz, ocean.conditions);
        }
        let patch = Probe { ocean, coast: self };
        let (q, s) = Physics::invert(xz, |q| patch.surface(q));
        let mut normal = s.dz.truncate().cross(s.dx.truncate());
        normal.y = normal.y.max(0.05);
        let dt = 0.0125;
        let rate = (patch.value(q, dt) - patch.value(q, -dt)) / (2. * dt);
        let c = ocean.conditions;
        WaterSample {
            height: s.d.y + c.tide,
            normal: normal.normalize(),
            velocity: rate.truncate() + Vec3::new(c.current.x, c.rise, c.current.y),
        }
    }
}

struct Probe<'a> {
    ocean: &'a Ocean,
    coast: &'a Coastal,
}

impl Probe<'_> {
    /// Holding q fixed in the offshore grid follows a material particle.
    /// The chart under that particle moves with the integrated current.
    fn value(&self, q: Vec2, dt: f32) -> Vec4 {
        let ocean = self.ocean;
        let c = ocean.conditions;
        let point = |g: &Grid| {
            let d = g.position(q);
            if dt == 0. { d } else { d + dt * g.velocity(q) }
        };
        let u = ((q - self.coast.center) + c.current * dt) / self.coast.chart.width;
        let edge = u.abs().max_element();
        let uv = u + 0.5;
        let raw = ocean.physics.grids.each_ref().map(point);
        let offshore = raw[0] + raw[1];
        if edge >= 0.5 {
            return offshore;
        }
        let levels = TideBlend::new(c.tide + dt * c.rise);
        let mut wave = Vec4::ZERO;
        let mut setup = 0.;
        let mut variance = 0.;
        for layer in &self.coast.layers {
            let band = layer.band;
            let b = ocean.spectrum.bands[band].at(ocean.time() + f64::from(dt));
            let full = raw[band] - Vec4::Y * b.setup;
            let [a, ai, other, bi, imag] = layer.grids.each_ref().map(point);
            let real = [a, other, full - a - other];
            let imaginary = [ai, bi, imag - ai - bi];
            let power = layer.variance(b.weight);
            let mut local = 0.;
            for j in 0..GROUPS {
                let next = levels.lookup(&layer.to[j], uv);
                let t = if b.weight == 1. {
                    next
                } else {
                    levels.lookup(&layer.from[j], uv).lerp(next, b.weight)
                };
                let amp = t.xy().length_squared();
                local += amp * power[j];
                let d = real[j] * t.x - imaginary[j] * t.y;
                let lateral = Vec2::new(1., t.z).normalize().rotate(d.xz());
                wave += Vec4::new(lateral.x, d.y, lateral.y, 0.);
            }
            variance += local;
            setup += b.setup * (local / power.element_sum().max(1.0e-12)).min(1.4);
        }
        let depth = chart::sample(&self.coast.chart.atlas.bed, DEPTH, uv) + c.tide + dt * c.rise;
        let projected = limit(wave, variance, setup, depth);
        projected.lerp(offshore, smoothstep((edge - 0.41) / 0.09))
    }

    fn surface(&self, q: Vec2) -> Surface {
        let d = self.value(q, 0.);
        let dx = 0.13;
        let derivative = |along: Vec2| {
            (self.value(q + along * dx, 0.) - self.value(q - along * dx, 0.)) / (2. * dx)
        };
        Surface {
            d,
            dx: Vec4::X + derivative(Vec2::X),
            dz: Vec4::Z + derivative(Vec2::Y),
        }
    }
}

/// Soft shoulder preserving the linear part of the response.
fn shoulder(x: f32) -> f32 {
    let r = x.max(0.65);
    (0.65 + 0.35 * (r - 0.65) / (r - 0.30)) / r
}

/// A Rayleigh distribution of individual wave heights truncated at γh
/// retains 1 - exp(-(γh/H_rms)^2) of its mean squared height. Apply that
/// mean loss and a separate smooth limit to isolated breaking extremes.
fn limit(wave: Vec4, variance: f32, setup: f32, depth: f32) -> Vec4 {
    if depth <= 0. {
        return Vec4::ZERO;
    }
    let height = 0.73 * depth;
    let energy = 1. - (-height * height / (8. * variance).max(1.0e-12)).exp();
    let gain = energy.sqrt();
    let peak = wave.y * gain + setup * energy;
    let h = peak * shoulder(peak.abs() / (0.5 * height));
    let orbit = wave.xz() * gain;
    let d = orbit * shoulder(orbit.length() / (0.32 * depth));
    Vec4::new(d.x, h, d.y, 0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breaking_limits_both_elevation_and_particle_excursion() {
        let swell = Vec4::new(-1.2, 6., 1.8, 0.);
        assert_eq!(limit(swell, 4., 0., -1.), Vec4::ZERO);
        assert_eq!(limit(swell, 4., 0., 0.), Vec4::ZERO);
        assert_eq!(limit(swell, 4., 0., 40.), swell);
        for i in 1..100 {
            let depth = i as f32 * 0.25;
            for sign in [1., -1.] {
                let d = limit(swell * sign, 4., 0.24, depth);
                assert!(d.y.abs() <= 0.365 * depth);
                assert!(d.xz().length() <= 0.32 * depth);
            }
        }
    }
}
