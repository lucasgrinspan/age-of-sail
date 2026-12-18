//! Discretize one continuous directional spectrum. Render and dynamics use
//! the same modes, not independent random approximations of a named sea state.

use crate::{LENGTHS, SeaState, Swell, weather::smoothstep};
use glam::{Vec2, Vec4, Vec4Swizzles};
use std::f32::consts::{PI, TAU};

pub(crate) const N: usize = 256;
const G: f32 = 9.81;
const TENSION_OVER_DENSITY: f32 = 0.000_073;
pub(crate) const CELL_COUNT: usize = N * N;
// Dedicated headless hosts need neither storage nor spectral construction
// time for the two purely optical bands.
const ACTIVE_BANDS: usize = if cfg!(feature = "gpu") {
    LENGTHS.len()
} else {
    2
};

/// Adjacent radial bands overlap in wavenumber. Their *energy* tapers
/// sum to one. Exclude Nyquist rows and columns on both transform sizes.
const CROSSOVER_METRES: [[f32; 2]; 3] = [[24.0, 38.0], [4.0, 6.5], [0.65, 1.06]];

const RIPPLE_CUTOFF: f32 = 0.045;

/// Do not traverse the large zero-padded corners on each weather change.
pub(crate) fn extent(band: usize) -> i32 {
    let cutoff = CROSSOVER_METRES.get(band).map_or(RIPPLE_CUTOFF, |w| w[0]);
    (LENGTHS[band] / cutoff).ceil() as i32
}

pub(crate) fn window(band: usize, wavelength: f32) -> f32 {
    let mut weight = 1.0;
    if band != 0 {
        let [lo, hi] = CROSSOVER_METRES[band - 1];
        weight *= 1.0 - smoothstep((wavelength - lo) / (hi - lo));
    }
    if band < CROSSOVER_METRES.len() {
        let [lo, hi] = CROSSOVER_METRES[band];
        weight *= smoothstep((wavelength - lo) / (hi - lo));
    } else {
        weight *= smoothstep((wavelength - RIPPLE_CUTOFF) / 0.047);
    }
    weight
}

pub(crate) fn represented(band: usize, k: f32) -> bool {
    window(band, TAU / k) > 0.0
}

pub(crate) fn omega(k: f32) -> f32 {
    ((G + TENSION_OVER_DENSITY * k * k) * k).sqrt()
}

/// Width of the angular distribution narrows at the spectral peak and
/// broadens towards short waves. The last term normalizes the truncated
/// Donelan et al. (1985) distribution over the unit circle.
fn spreading(ratio: f32, angle: f32) -> f32 {
    let beta = if (0.56..0.95).contains(&ratio) {
        2.61 * ratio.powf(1.3)
    } else if (0.95..1.6).contains(&ratio) {
        2.28 * ratio.powf(-1.3)
    } else {
        1.24
    };
    0.5 * beta / ((beta * angle).cosh().powi(2) * (beta * PI).tanh())
}

/// Log-normal swell packet specified by significant wave height. A narrow
/// low-frequency packet has no appreciable influence on the ripple bands.
struct Packet {
    swell: Swell,
    peak: f32,
    low: f32,
    high: f32,
}

impl Packet {
    fn new(mut swell: Swell) -> Self {
        swell.direction = swell.direction.normalize_or(Vec2::X);
        swell.bandwidth = swell.bandwidth.max(0.05);
        swell.spread = swell.spread.clamp(0.06, 1.0);
        let peak = (TAU / swell.period.max(0.2)).powi(2) / G;
        let bound = (6.0 * swell.bandwidth).exp();
        Self {
            swell,
            peak,
            low: peak / bound,
            high: peak * bound,
        }
    }

    fn energy(&self, k: f32, unit: Vec2) -> f32 {
        let s = &self.swell;
        if s.height <= 0.0 || k < self.low || k > self.high {
            return 0.0;
        }
        let dist = (k / self.peak).ln() / s.bandwidth;
        let theta = s.direction.dot(unit).clamp(-1.0, 1.0).acos() / s.spread;
        (s.height * 0.25).powi(2) * (-0.5 * (dist * dist + theta * theta)).exp()
            / (TAU * s.bandwidth * s.spread * k * k)
    }
}

pub(crate) struct WindSea {
    direction: Vec2,
    peak: f32,
    gain: f32,
    swells: [Packet; 2],
}

impl WindSea {
    pub(crate) fn new(state: SeaState) -> Self {
        let speed = state.wind.length().max(0.1);
        let fetch = state.fetch.max(1.0);
        // JONSWAP peak and equilibrium range. Limit maturity at the fully
        // developed peak frequency so arbitrarily large fetch stays sensible.
        let peak = (22.0 * (G * G / (fetch * speed)).cbrt()).max(0.84 * G / speed);
        let alpha = 0.076 * (speed * speed / (G * fetch)).powf(0.22);
        let gain = if state.fetch <= 0.0 || state.wind.length_squared() < 0.01 {
            0.0
        } else {
            G * G * alpha.clamp(0.0081, 0.023) * state.exposure.max(0.0).powi(2)
        };
        Self {
            direction: state.wind / speed,
            peak,
            gain,
            swells: state.swell.map(Packet::new),
        }
    }

    /// Variance density per square radian/metre in Cartesian k space.
    pub(crate) fn components(&self, k: f32, unit: Vec2) -> [f32; 3] {
        let freq = omega(k);
        let ratio = freq / self.peak;
        let mut density = 0.0;
        if self.gain > 0.0 && ratio > 0.32 {
            let angle = self.direction.dot(unit).clamp(-1.0, 1.0).acos();
            let sigma = if ratio < 1.0 { 0.07 } else { 0.09 };
            let peak_shape = (-0.5 * ((ratio - 1.0) / sigma).powi(2)).exp();
            let jonswap =
                self.gain / freq.powi(5) * (-1.25 / ratio.powi(4) + 3.3f32.ln() * peak_shape).exp();
            // Convert dω dθ to dk_x dk_z = k dk dθ.
            let group_velocity = (G + 3.0 * TENSION_OVER_DENSITY * k * k) / (2.0 * freq);
            density = jonswap * spreading(ratio, angle) * group_velocity / k;
        }

        [
            self.swells[0].energy(k, unit),
            self.swells[1].energy(k, unit),
            density,
        ]
    }

    fn energy(&self, k: f32, unit: Vec2) -> f32 {
        let [a, b, wind] = self.components(k, unit);
        wind + a + b
    }
}

/// Stateless seeded Box-Muller pair. Adding a band or changing static
/// filtering never advances another component's random stream.
pub(crate) fn gaussian(seed: u64, index: usize) -> Vec2 {
    let mut h = seed.wrapping_add((index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^= h >> 31;
    let u = ((h as u32 as f64 + 0.5) / 4_294_967_296.0) as f32;
    let angle = (h >> 32) as f32 * (TAU / 4_294_967_296.0);
    Vec2::from_angle(angle) * (-2.0 * u.ln()).sqrt()
}

pub(crate) fn index(x: i32, z: i32, band: usize) -> usize {
    let coord = |i: i32| i as usize & (N - 1);
    band * CELL_COUNT + coord(z) * N + coord(x)
}

/// Variance of horizontal strain in a unit direction n. Each wave with
/// variance E contributes E (n·k)^4 / |k|². Taking the directional maximum
/// distinguishes crossing seas from two wave trains piling up in line.
/// Accumulate this quartic once per front, before horizontal orbit scaling.
#[derive(Default)]
struct Strain([f64; 5]);

impl Strain {
    fn add(&mut self, k: Vec2, energy: f32) {
        let factor = energy / k.length_squared();
        let xx = k.x * k.x;
        let xz = k.x * k.y;
        let zz = k.y * k.y;
        let terms = [xx * xx, xx * xz, xx * zz, xz * zz, zz * zz];
        for (sum, term) in self.0.iter_mut().zip(terms) {
            *sum += f64::from(factor * term);
        }
    }

    fn rms(self) -> f32 {
        const AXES: usize = 64;
        let [a, b, c, d, e] = self.0.map(|v| v as f32);
        let mut maximum = 0.0f32;
        for i in 0..AXES {
            let (z, x) = (i as f32 * (PI / AXES as f32)).sin_cos();
            let xx = x * x;
            let xz = x * z;
            let zz = z * z;
            maximum = maximum
                .max(xx * (a * xx + 4. * b * xz + 6. * c * zz) + zz * (4. * d * xz + e * zz));
        }
        // At a maximizing direction the transverse derivative vanishes.
        // Convexity of the fourth-power sum bounds sampling loss by cos⁴.
        maximum.sqrt() / (0.5 * PI / AXES as f32).cos().powi(2)
    }
}

/// xy and zw are the complex coefficients before and after the front.
/// Interpolate in *fixed wavevector bins*. Rotating the wave field itself
/// would move every distant crest sideways by hundreds of metres.
pub(crate) struct Spectrum {
    pub coefficients: Vec<Vec4>,
    pub bands: [Band; 4],
    #[cfg(feature = "gpu")]
    pub revision: std::sync::Arc<()>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Band {
    from_shape: f32,
    to_shape: f32,
    strain: [f32; 2],
    threshold: f32,
    started: f64,
    duration: f32,
    /// Bernstein coefficients for 2 Σ k |h0|² as envelopes interpolate.
    /// Horizontal displacement narrows crests and otherwise lowers the mean
    /// of the displaced surface relative to chart datum.
    volume: [f32; 3],
}

pub(crate) struct Blend {
    pub weight: f32,
    pub weight_rate: f32,
    pub shape: f32,
    pub shape_rate: f32,
    pub requested_shape: f32,
    strain: f32,
    pub setup: f32,
    pub setup_rate: f32,
}

impl Band {
    pub(crate) fn without_setup(mut self) -> Self {
        self.volume = [0.; 3];
        self
    }
    #[cfg(feature = "gpu")]
    pub fn is_cut(&self) -> bool {
        self.duration == 0.0
    }

    pub fn transition_span(&self) -> (f64, f64) {
        (self.started, self.started + f64::from(self.duration))
    }

    pub fn at(&self, time: f64) -> Blend {
        let (weight, rate) = if self.duration == 0.0 {
            (1.0, 0.0)
        } else {
            let t = ((time - self.started) as f32 / self.duration).clamp(0.0, 1.0);
            (smoothstep(t), 6.0 * t * (1.0 - t) / self.duration)
        };
        let requested_shape = self.from_shape + (self.to_shape - self.from_shape) * weight;
        let requested_rate = (self.to_shape - self.from_shape) * rate;
        // The norm of the blended spectrum is bounded by the blend of its
        // endpoint norms. Carry that bound across interruptions as well.
        let [start, end] = self.strain;
        let strain = start + weight * (end - start);
        let excess = strain * requested_shape - self.threshold;
        let (shape, shape_rate) = if excess > 0. {
            // Softly saturate principal strain, retaining the full height
            // spectrum and a continuous analytic particle velocity. A
            // Gaussian sea can still produce isolated overturning crests.
            let ratio = 0.005 / (0.005 + excess);
            let shape = (self.threshold + excess * ratio) / strain;
            let strain_rate = rate * (end - start);
            let slope = strain_rate * requested_shape + strain * requested_rate;
            (
                shape,
                (ratio * ratio * slope - shape * strain_rate) / strain,
            )
        } else {
            (requested_shape, requested_rate)
        };
        let [a, b, c] = self.volume;
        let left = (1.0 - weight) * a + weight * b;
        let right = (1.0 - weight) * b + weight * c;
        let volume = (1.0 - weight) * left + weight * right;
        Blend {
            weight,
            weight_rate: rate,
            shape,
            shape_rate,
            requested_shape,
            strain,
            setup: shape * volume,
            setup_rate: shape_rate * volume + shape * rate * 2.0 * (right - left),
        }
    }
}

impl Spectrum {
    pub fn new(state: SeaState, seed: u64) -> Self {
        let mut spectrum = Self {
            coefficients: vec![Vec4::ZERO; CELL_COUNT * ACTIVE_BANDS],
            bands: [Band::default(); 4],
            #[cfg(feature = "gpu")]
            revision: std::sync::Arc::new(()),
        };
        spectrum.transition(state, seed, 0.0, 0.0);
        spectrum
    }

    pub fn transition(&mut self, state: SeaState, seed: u64, time: f64, seconds: f32) {
        let sea = WindSea::new(state);
        for (band, &length) in LENGTHS.iter().take(ACTIVE_BANDS).enumerate() {
            let initial = self.bands[band].at(time);
            let dk = TAU / length;
            let mut volume = [0.0f64; 3];
            let mut strain = Strain::default();
            let extent = extent(band).min(N as i32 / 2 - 1);
            for z in -extent..=extent {
                for x in -extent..=extent {
                    let vector = Vec2::new(x as f32, z as f32) * dk;
                    let k = vector.length();
                    if k == 0.0 {
                        continue;
                    }
                    let weight = window(band, TAU / k);
                    if weight == 0.0 {
                        continue;
                    }
                    let id = index(x, z, band);
                    // h(k,t) later includes the conjugate partner at -k.
                    // Each Gaussian pair has mean squared modulus 2.
                    let rms = (sea.energy(k, vector / k) * weight).sqrt() * dk;
                    let end = if rms > 0.0 {
                        gaussian(seed, id) * (0.5 * rms)
                    } else {
                        Vec2::ZERO
                    };
                    let old = self.coefficients[id];
                    let begin = old.xy().lerp(old.zw(), initial.weight);
                    self.coefficients[id] = Vec4::new(begin.x, begin.y, end.x, end.y);
                    volume[0] += f64::from(2.0 * k * begin.length_squared());
                    volume[1] += f64::from(2.0 * k * begin.dot(end));
                    volume[2] += f64::from(2.0 * k * end.length_squared());
                    if band < 2 {
                        strain.add(vector, 2. * end.length_squared());
                    }
                }
            }
            self.bands[band] = Band {
                from_shape: initial.requested_shape,
                to_shape: state.sharpness.clamp(0.0, 2.0) * [1.0, 0.91, 0.78, 0.65][band],
                strain: [initial.strain, if band < 2 { strain.rms() } else { 0. }],
                // A unit compression is a fold. Keep it over four standard
                // deviations out even if both hull-scale bands line up.
                threshold: if band == 0 { 0.190 } else { 0.125 },
                started: time,
                duration: seconds * [1.75, 1.18, 1.03, 1.0][band],
                volume: volume.map(|x| x as f32),
            };
        }
        #[cfg(feature = "gpu")]
        {
            self.revision = std::sync::Arc::new(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strain_is_directional_and_invariant_under_rotation() {
        for angle in [0., 0.076, 0.865, 1.43] {
            let k = Vec2::from_angle(angle) * 0.1;
            let mut crossing = Strain::default();
            let mut parallel = Strain::default();
            for vector in [k, k.perp()] {
                crossing.add(vector, 4.);
                parallel.add(k, 4.);
            }
            assert!((crossing.rms() - 0.2).abs() < 0.0002);
            assert!((parallel.rms() - 0.08f32.sqrt()).abs() < 0.0002);
        }
    }

    #[test]
    fn steep_front_limits_only_orbit_width_and_keeps_analytic_rates() {
        let mut source = Spectrum::new(SeaState::storm(), 7);
        for band in &source.bands[..2] {
            let b = band.at(0.);
            assert_eq!(b.shape, b.requested_shape);
        }
        let intense = SeaState {
            swell: [Swell::new(12., 8., 0.17), Swell::new(6., 7., 0.17)],
            sharpness: 1.9,
            ..SeaState::storm()
        };
        source.transition(intense, 7, 0., 10.);
        let band = source.bands[0];
        let t = 9.;
        let before = band.at(t - 0.005);
        let b = band.at(t);
        let after = band.at(t + 0.005);
        assert!(b.shape < b.requested_shape && b.strain * b.shape <= 0.195);
        assert!(((after.shape - before.shape) / 0.01 - b.shape_rate).abs() < 0.0001);
        assert!(((after.setup - before.setup) / 0.01 - b.setup_rate).abs() < 0.0001);

        source.transition(SeaState::calm(), 7, t, 9.);
        let resumed = source.bands[0].at(t);
        assert_eq!(b.shape, resumed.shape);
        assert!((b.setup - resumed.setup).abs() < 0.00001);
    }

    #[test]
    fn crossover_windows_conserve_power_and_fit_the_grids() {
        for i in 1..=10_000 {
            let wavelength = 0.1 * (i as f32 * 0.001).exp();
            let mut power = 0.0;
            for (b, length) in LENGTHS.into_iter().enumerate() {
                let weight = window(b, wavelength);
                if weight != 0.0 {
                    let limit = if b < 2 { 64.0 } else { 128.0 };
                    assert!(length / wavelength < limit);
                }
                power += weight;
            }
            assert!((power - 1.0).abs() < 1.0e-6);
        }
    }
}
