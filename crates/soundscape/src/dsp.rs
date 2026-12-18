//! Small stateful signal primitives. Vec2 in a filter is stereo (L,R).
use glam::Vec2;
use std::f32::consts::TAU;

/// Xorshift64*. One stream per renderer, independent of game randomness.
pub(super) struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9e37_79b9_7f4a_7c15).max(1))
    }

    #[inline]
    pub fn unit(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as f32 * (1. / 16_777_216.)
    }

    #[inline]
    pub fn bipolar(&mut self) -> f32 {
        2. * self.unit() - 1.
    }

    pub fn stereo(&mut self) -> Vec2 {
        Vec2::new(self.bipolar(), self.bipolar())
    }
}

/// Gentle equal-power panning, with unity gain in both channels at centre.
pub(super) fn pan(right: f32) -> Vec2 {
    let p = if right.is_finite() {
        right.clamp(-0.95, 0.95)
    } else {
        0.
    };
    Vec2::new((1. - p).sqrt(), (1. + p).sqrt())
}

/// Flush tiny envelope tails before they enter the audio-rate math.
pub(super) fn release(value: &mut f32, decay: f32) {
    *value *= 1. - decay;
    if *value < 1e-10 {
        *value = 0.;
    }
}

/// Two cascaded low-pass stages with one high-pass stage.
pub(super) struct Band {
    fast: Vec2,
    smooth: Vec2,
    slow: Vec2,
    hi: f32,
    lo: f32,
}

impl Band {
    pub fn new(rate: f32, lo: f32, hi: f32) -> Self {
        Self {
            fast: Vec2::ZERO,
            smooth: Vec2::ZERO,
            slow: Vec2::ZERO,
            hi: 1. - (-TAU * hi / rate).exp(),
            lo: 1. - (-TAU * lo / rate).exp(),
        }
    }

    #[inline]
    pub fn next(&mut self, noise: Vec2) -> Vec2 {
        self.fast += (noise - self.fast) * self.hi;
        self.smooth += (self.fast - self.smooth) * self.hi;
        self.slow += (self.smooth - self.slow) * self.lo;
        (self.smooth - self.slow) * 1.33
    }
}

/// Damped rotating mode, continuously excited by white noise. Rotating the
/// two states together keeps the mode stable during glides in the rigging.
#[derive(Default)]
pub(super) struct Mode {
    state: Vec2,
    turn: Vec2,
    excitation: f32,
}

impl Mode {
    pub fn tune(&mut self, rate: f32, frequency: f32, bandwidth: f32) {
        let damping = (-0.5 * TAU * bandwidth / rate).exp();
        self.turn = Vec2::from_angle(TAU * frequency.min(rate * 0.4) / rate) * damping;
        self.excitation = (6. * (1. - damping * damping)).sqrt();
    }

    pub fn next(&mut self, noise: f32) -> f32 {
        self.state = self.turn.rotate(self.state);
        self.state.x += noise * self.excitation;
        self.state.y
    }
}

/// Bounded random level variations. The variance stays roughly constant at
/// different control rates. An extra pole takes the edge off fast changes.
#[derive(Default)]
pub(super) struct Drift {
    target: f32,
    value: f32,
}

impl Drift {
    pub fn next(&mut self, rng: &mut Noise, dt: f32, hz: f32) -> f32 {
        let a = (dt * hz * TAU).min(0.35);
        self.target += rng.bipolar() * (6. * a).sqrt() - a * self.target;
        self.value += (self.target - self.value) * a;
        self.value.clamp(-2.0, 2.0)
    }
}
