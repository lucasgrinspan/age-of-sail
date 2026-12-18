//! Forcing on one local tangent patch. All vectors point *towards* their
//! destination. A westerly is positive X. Velocities use SI units.

use glam::{DVec2, DVec3, Vec2, Vec3Swizzles};
use std::f64::consts::TAU;

/// A distant wave train, independent of the wind over this patch.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Swell {
    /// Significant wave height, four standard deviations, in metres.
    pub height: f32,
    /// Peak period, in seconds.
    pub period: f32,
    /// Direction of travel in the XZ plane. Normalized on input.
    pub direction: Vec2,
    /// Angular spread in radians, one standard deviation.
    pub spread: f32,
    /// Relative bandwidth, standard deviation of log wavenumber.
    pub bandwidth: f32,
}

impl Swell {
    pub const NONE: Self = Self {
        height: 0.0,
        period: 10.0,
        direction: Vec2::X,
        spread: 0.25,
        bandwidth: 0.25,
    };

    /// `bearing` is the compass heading **to** which waves travel, in radians.
    pub fn new(height: f32, period: f32, bearing: f32) -> Self {
        Self {
            height,
            period,
            direction: Vec2::new(bearing.sin(), -bearing.cos()),
            ..Self::NONE
        }
    }
}

/// Relative to chart datum. Flood runs fastest at mean water, goes slack at
/// high water, then reverses with the ebb.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Tide {
    pub amplitude: f32,
    /// Period in simulation seconds.
    pub period: f32,
    /// Phase in radians at time zero. Zero is rising through datum.
    pub phase: f32,
    /// Maximum flood velocity, XZ metres per second.
    pub flood: Vec2,
}

impl Tide {
    pub const NONE: Self = Self {
        amplitude: 0.0,
        period: 44_714.0,
        phase: 0.0,
        flood: Vec2::ZERO,
    };
}

/// Forcing at the edge of a patch. Low and high frequencies respond at
/// different rates during [transitions](crate::Ocean::transition).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SeaState {
    /// Mean wind at 10 metres above the water.
    pub wind: Vec2,
    /// Relative gust fluctuations. Set to zero for repeatable polar trials.
    pub gustiness: f32,
    /// Upwind fetch in metres. Zero suppresses locally generated waves.
    pub fetch: f32,
    /// Amplitude multiplier for local wind waves. A sheltered basin can have
    /// enough breeze to sail while much of the wind sea is stopped by a mole.
    pub exposure: f32,
    /// Two independent long-period components. Either can be disabled.
    pub swell: [Swell; 2],
    /// Background set, before tidal currents.
    pub current: Vec2,
    pub tide: Tide,
    /// Rain, cloud fraction, storm intensity. Each in [0, 1].
    pub rain: f32,
    pub cloud: f32,
    pub storm: f32,
    /// Requested horizontal displacement multiplier. At 1 the longest band
    /// has circular orbits. Shorter bands use progressively narrower orbits.
    /// In unusually steep seas orbital width saturates as the directional
    /// strain approaches overturning. Vertical wave energy is preserved.
    pub sharpness: f32,
    /// Whitecap intensity. 0 for a clean face, 1 for an exposed ocean.
    pub whitecaps: f32,
}

impl SeaState {
    /// Sheltered anchorage under a light land breeze.
    pub fn calm() -> Self {
        Self {
            wind: Vec2::new(3.4, -1.55),
            gustiness: 0.22,
            fetch: 320.0,
            exposure: 0.22,
            swell: [Swell::new(0.047, 4.6, 1.3), Swell::NONE],
            current: Vec2::new(0.03, 0.09),
            tide: Tide {
                amplitude: 0.85,
                period: 420.0,
                phase: 0.0,
                flood: Vec2::new(0.28, -0.11),
            },
            rain: 0.0,
            cloud: 0.13,
            storm: 0.0,
            sharpness: 1.0,
            whitecaps: 0.0,
        }
    }

    /// Young wind sea on a broad reach with a crossing residual swell.
    pub fn chop() -> Self {
        Self {
            wind: Vec2::new(10.7, -4.3),
            gustiness: 0.21,
            fetch: 18_000.0,
            exposure: 1.04,
            swell: [Swell::new(0.97, 6.3, 0.34), Swell::new(0.49, 4.9, 1.96)],
            current: Vec2::new(0.28, -0.17),
            tide: Tide::NONE,
            rain: 0.0,
            cloud: 0.36,
            storm: 0.04,
            sharpness: 1.5,
            whitecaps: 0.85,
        }
    }

    /// Long greybacks outrunning their parent storm. The wind sea is small.
    pub fn swell() -> Self {
        Self {
            wind: Vec2::new(8.7, -6.8),
            gustiness: 0.14,
            fetch: 14_000.0,
            exposure: 0.83,
            swell: [
                Swell {
                    spread: 0.21,
                    bandwidth: 0.21,
                    ..Swell::new(6.5, 9.1, 0.72)
                },
                Swell::new(2.05, 7.3, -0.47),
            ],
            current: Vec2::new(-0.26, -0.64),
            tide: Tide::NONE,
            rain: 0.0,
            cloud: 0.46,
            storm: 0.09,
            sharpness: 1.58,
            whitecaps: 0.80,
        }
    }

    /// An exposed southern ocean, with an older cross-sea under a gale.
    pub fn storm() -> Self {
        Self {
            wind: Vec2::new(22.9, 4.6),
            gustiness: 0.36,
            fetch: 237_000.0,
            exposure: 1.05,
            swell: [Swell::new(8.0, 10.3, 2.31), Swell::new(4.6, 7.7, 0.58)],
            current: Vec2::new(1.15, -0.38),
            tide: Tide::NONE,
            rain: 0.91,
            cloud: 0.98,
            storm: 1.0,
            sharpness: 1.55,
            whitecaps: 1.35,
        }
    }
}

impl Default for SeaState {
    fn default() -> Self {
        Self::chop()
    }
}

/// Local forcing for the ship, sky and spray at one position and instant.
#[derive(Clone, Copy, Debug)]
pub struct Weather {
    pub wind: Vec2,
    pub current: Vec2,
    pub tide: f32,
    pub rain: f32,
    pub cloud: f32,
    pub storm: f32,
}

/// An inherited tide must retain its own clock while a second one grows.
/// Store sin/cos coefficients for a vector (X current, height, Z current).
/// Components with the same period combine exactly, even after a long
/// sequence of interrupted changes between tidal districts.
#[derive(Clone, Copy)]
struct Constituent {
    omega: f64,
    sine: DVec3,
    cosine: DVec3,
}

impl From<Tide> for Constituent {
    fn from(tide: Tide) -> Self {
        let (s, c) = f64::from(tide.phase).sin_cos();
        let x = f64::from(tide.flood.x);
        let y = f64::from(tide.amplitude);
        let z = f64::from(tide.flood.y);
        Self {
            omega: TAU / f64::from(tide.period.max(1.0)),
            sine: DVec3::new(-x * s, y * c, -z * s),
            cosine: DVec3::new(x * c, y * s, z * c),
        }
    }
}

impl Constituent {
    fn at(self, time: f64) -> (DVec3, DVec3) {
        let (s, c) = (self.omega * time).sin_cos();
        (
            self.sine * s + self.cosine * c,
            self.sine * c - self.cosine * s,
        )
    }

    /// Integral of harmonic current under a cubic weather envelope. The
    /// central moments avoid integrating over every intermediate tick on a
    /// large time jump. Use the series for short steps to avoid cancellation
    /// at e.g. 60 Hz with a 12-hour constituent.
    fn integral(self, midpoint: f64, dt: f64, weight: [f64; 4]) -> DVec2 {
        let a = self.omega * dt * 0.5;
        let (value, derivative) = self.at(midpoint);
        // Even moments integrate x^j cos(a x), odd ones x^j sin(a x),
        // averaged over the local interval -1 <= x <= 1.
        let [m0, m1, m2, m3] = if a.abs() < 0.1 {
            let b = a * a;
            [
                1.0 - b * (1.0 / 6.0 - b * (1.0 / 120.0 - b / 5040.0)),
                a * (1.0 / 3.0 - b * (1.0 / 30.0 - b * (1.0 / 840.0 - b / 45360.0))),
                1.0 / 3.0 - b * (1.0 / 10.0 - b * (1.0 / 168.0 - b / 6480.0)),
                a * (1.0 / 5.0 - b * (1.0 / 42.0 - b * (1.0 / 1080.0 - b / 55440.0))),
            ]
        } else {
            let (s, c) = a.sin_cos();
            let m0 = s / a;
            let m1 = (m0 - c) / a;
            let m2 = (s - 2.0 * m1) / a;
            let m3 = (3.0 * m2 - c) / a;
            [m0, m1, m2, m3]
        };
        let even = weight[0] * m0 + weight[2] * m2;
        let odd = weight[1] * m1 + weight[3] * m3;
        dt * (even * value.xz() + odd * derivative.xz())
    }
}

#[derive(Clone, Default)]
struct Forcing {
    mean: Conditions,
    tides: Vec<Constituent>,
}

impl From<SeaState> for Forcing {
    fn from(s: SeaState) -> Self {
        let mut tides = Vec::new();
        if s.tide.amplitude != 0.0 || s.tide.flood != Vec2::ZERO {
            tides.push(s.tide.into());
        }
        Self {
            mean: Conditions {
                wind: s.wind,
                gustiness: s.gustiness,
                current: s.current,
                tide: 0.0,
                rise: 0.0,
                rain: s.rain,
                cloud: s.cloud,
                storm: s.storm,
                whitecaps: s.whitecaps,
            },
            tides,
        }
    }
}

impl Forcing {
    fn at(&self, time: f64) -> Conditions {
        let mut c = self.mean;
        for tide in &self.tides {
            let (value, derivative) = tide.at(time);
            c.current += value.xz().as_vec2();
            c.tide += value.y as f32;
            c.rise += (tide.omega * derivative.y) as f32;
        }
        c
    }

    fn approach(&mut self, target: &Self, amount: f32) {
        if amount == 0.0 {
            return;
        }
        if amount == 1.0 {
            self.clone_from(target);
            return;
        }
        self.mean = self.mean.blend(target.mean, amount, 0.0);
        let w = f64::from(amount);
        for tide in &mut self.tides {
            tide.sine *= 1.0 - w;
            tide.cosine *= 1.0 - w;
        }
        for other in &target.tides {
            if let Some(tide) = self.tides.iter_mut().find(|t| t.omega == other.omega) {
                tide.sine += w * other.sine;
                tide.cosine += w * other.cosine;
            } else {
                self.tides.push(Constituent {
                    omega: other.omega,
                    sine: w * other.sine,
                    cosine: w * other.cosine,
                });
            }
        }
        self.tides
            .retain(|t| t.sine.length_squared() + t.cosine.length_squared() > 1.0e-20);
    }

    fn integrate(&self, start: f64, end: f64, weight: [f64; 4], total: &mut (DVec2, DVec2)) {
        let dt = end - start;
        let span = dt * (weight[0] + weight[2] / 3.0);
        total.0 += span * self.mean.current.as_dvec2();
        total.1 += span * self.mean.wind.as_dvec2();
        for tide in &self.tides {
            total.0 += tide.integral(start + 0.5 * dt, dt, weight);
        }
    }
}

pub(crate) struct Atmosphere {
    from: Forcing,
    to: Forcing,
    start: f64,
    duration: f64,
}

impl Atmosphere {
    pub fn new(to: SeaState) -> Self {
        Self {
            from: Forcing::default(),
            to: to.into(),
            start: 0.0,
            duration: 0.0,
        }
    }

    pub fn transition(&mut self, time: f64, state: SeaState, seconds: f32) {
        let (amount, _) = self.blend(time);
        self.from.approach(&self.to, amount);
        self.to = state.into();
        self.start = time;
        self.duration = f64::from(seconds);
    }

    fn blend(&self, time: f64) -> (f32, f32) {
        if self.duration == 0.0 {
            return (1.0, 0.0);
        }
        let x = ((time - self.start) / self.duration).clamp(0.0, 1.0);
        (
            (x * x * (3.0 - 2.0 * x)) as f32,
            (6.0 * x * (1.0 - x) / self.duration) as f32,
        )
    }

    pub fn conditions(&self, time: f64) -> Conditions {
        let (amount, rate) = self.blend(time);
        let target = self.to.at(time);
        if amount == 1.0 {
            return target;
        }
        self.from.at(time).blend(target, amount, rate)
    }

    /// Water and air displacement over an arbitrary interval, split at the
    /// front's bounds. During a veer, express smoothstep in local coordinates
    /// about the midpoint and integrate both contributing weather fields.
    pub fn drift(&self, start: f64, end: f64) -> (DVec2, DVec2) {
        const STEADY: [f64; 4] = [1.0, 0.0, 0.0, 0.0];
        let mut total = (DVec2::ZERO, DVec2::ZERO);
        let finish = self.start + self.duration;
        if self.duration == 0.0 || start >= finish {
            self.to.integrate(start, end, STEADY, &mut total);
            return total;
        }
        if start < self.start {
            self.from
                .integrate(start, end.min(self.start), STEADY, &mut total);
        }
        let a = start.max(self.start);
        let b = end.min(finish);
        if b > a {
            let half = (b - a) * 0.5;
            let u = (a - self.start + half) / self.duration;
            let v = half / self.duration;
            let w = [
                u * u * (3.0 - 2.0 * u),
                6.0 * u * (1.0 - u) * v,
                3.0 * (1.0 - 2.0 * u) * v * v,
                -2.0 * v * v * v,
            ];
            let previous = [1.0 - w[0], -w[1], -w[2], -w[3]];
            self.from.integrate(a, b, previous, &mut total);
            self.to.integrate(a, b, w, &mut total);
        }
        if end > finish {
            self.to.integrate(finish, end, STEADY, &mut total);
        }
        total
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Conditions {
    pub wind: Vec2,
    pub gustiness: f32,
    pub current: Vec2,
    pub tide: f32,
    pub rise: f32,
    pub rain: f32,
    pub cloud: f32,
    pub storm: f32,
    pub whitecaps: f32,
}

impl Conditions {
    fn blend(self, to: Self, w: f32, rate: f32) -> Self {
        Self {
            wind: self.wind.lerp(to.wind, w),
            gustiness: lerp(self.gustiness, to.gustiness, w),
            current: self.current.lerp(to.current, w),
            tide: lerp(self.tide, to.tide, w),
            rise: lerp(self.rise, to.rise, w) + (to.tide - self.tide) * rate,
            rain: lerp(self.rain, to.rain, w),
            cloud: lerp(self.cloud, to.cloud, w),
            storm: lerp(self.storm, to.storm, w),
            whitecaps: lerp(self.whitecaps, to.whitecaps, w),
        }
    }

    pub fn sample(self, world: DVec2, drift: DVec2, seed: u64) -> Weather {
        let p = world - drift;
        let seed = (seed ^ (seed >> 32)) as u32;
        // Different spatial and temporal scales keep the advancing fields
        // from looking like one painted cloud layer sliding over the ships.
        let broad = noise(p * 0.0042, seed);
        let gust = broad * 0.58
            + noise(p * 0.016, seed ^ 0xe8a1) * 0.32
            + noise((p - world * 0.12) * 0.058, seed ^ 0xe985) * 0.22;
        let veer = noise(p * 0.009, seed ^ 0x2385) * 0.55 + broad * 0.22;
        let wind =
            self.wind * (1.0 + self.gustiness * gust) + self.wind.perp() * (veer * self.gustiness);
        Weather {
            wind,
            current: self.current,
            tide: self.tide,
            rain: (self.rain * (1.0 + broad * 0.34)).clamp(0.0, 1.0),
            cloud: self.cloud,
            storm: self.storm,
        }
    }
}

fn noise(p: DVec2, seed: u32) -> f32 {
    let base = p.floor();
    let i = base.as_i64vec2().as_ivec2();
    let f = (p - base).as_vec2();
    let s = f * f * (3.0 - 2.0 * f);
    let value = |x: i32, y: i32| {
        let a = (x as u32).wrapping_mul(0x9e37_79b1);
        let b = (y as u32).wrapping_mul(0x85eb_ca77);
        let mut h = a ^ b ^ seed;
        h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
        h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
        (h ^ (h >> 16)) as i32 as f32 / 2_147_483_648.0
    };
    let row = |y| lerp(value(i.x, y), value(i.x.wrapping_add(1), y), s.x);
    lerp(row(i.y), row(i.y.wrapping_add(1)), s.y)
}

pub(crate) fn lerp(a: f32, b: f32, w: f32) -> f32 {
    a + w * (b - a)
}

pub(crate) fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
