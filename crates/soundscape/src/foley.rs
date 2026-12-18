//! A fixed pool of short decaying modes. Bubble chirps, individual rain
//! impacts, block knocks and stick-slip creaks all start at zero pressure.
use super::dsp::{Noise, pan, release};
use super::{Cue, Scene};
use glam::Vec2;
use std::f32::consts::TAU;

#[derive(Clone, Copy, Default)]
struct Ring {
    state: Vec2,
    turn: Vec2,
    glide: Vec2,
    gain: Vec2,
    remaining: u32,
}

struct Knock {
    delay: f32,
    pitch: f32,
    level: f32,
    side: f32,
}

pub(super) struct Foley {
    rate: f32,
    rings: [Ring; 48],
    count: usize,
    knocks: Option<Knock>,
    creak: f32,
    friction: f32,
    creak_side: f32,
    pitch: f32,
    pub rope: f32,
    pub flap: f32,
    pub tap: Vec2,
}

impl Foley {
    pub fn new(rate: f32) -> Self {
        Self {
            rate,
            rings: [Ring::default(); 48],
            count: 0,
            knocks: None,
            creak: 0.,
            friction: 0.,
            creak_side: 0.,
            pitch: 0.,
            rope: 0.,
            flap: 0.,
            tap: Vec2::ZERO,
        }
    }

    // Complex rotation, with a small linear glide in Hz per decay time.
    fn ring(&mut self, pitch: f32, glide: f32, decay: f32, level: f32, side: f32) {
        if level < 0.0001 || pitch > self.rate * 0.40 || self.count == self.rings.len() {
            return;
        }
        let radians = TAU / self.rate;
        let samples = decay * self.rate;
        self.rings[self.count] = Ring {
            state: Vec2::X,
            turn: Vec2::from_angle(pitch * radians) * (-1. / samples).exp(),
            glide: Vec2::from_angle(glide * radians / samples),
            gain: pan(side) * level,
            remaining: (5. * samples) as u32,
        };
        self.count += 1;
    }

    fn knock(&mut self, pitch: f32, level: f32, side: f32) {
        self.tap = pan(side) * (level * 4.8);
        for (ratio, decay, energy) in [
            (1., 0.021, 0.83),
            (2.34, 0.014, 0.69),
            (4.17, 0.009, 0.51),
            (7.83, 0.003, 0.48),
            (9.73, 0.006, 0.20),
        ] {
            self.ring(pitch * ratio, 0., decay, level * energy, side);
        }
    }

    pub fn cue(&mut self, cue: Cue, bow: f32, rng: &mut Noise) {
        let (pitch, delay, side, friction) = match cue {
            Cue::Helm => (163., 0.085, -bow * 0.54, 0.22),
            Cue::Canvas => (241., 0.32, bow * 0.32, 0.85),
            Cue::Brace => (327., 0.13, bow * 0.53, 0.48),
            Cue::Thunder => return,
        };
        let pitch = pitch * (1. + rng.bipolar() * 0.09);
        self.knock(pitch, 0.034, side);
        self.knocks = Some(Knock {
            delay: delay * (1. + rng.bipolar() * 0.12),
            pitch: pitch * (0.81 + rng.bipolar() * 0.13),
            level: 0.024,
            side,
        });
        self.rope = self.rope.max(friction);
        if matches!(cue, Cue::Canvas | Cue::Brace) {
            self.creak = delay + 0.08 + 0.14 * rng.unit();
            self.creak_side = side;
            self.pitch = pitch * 1.2;
            self.friction = 0.04;
        }
    }

    pub fn control(&mut self, dt: f32, scene: &Scene, spray: f32, rng: &mut Noise) {
        if let Some(hit) = &mut self.knocks {
            hit.delay -= dt;
            if hit.delay <= 0. {
                let hit = self.knocks.take().unwrap();
                self.knock(hit.pitch, hit.level, hit.side);
            }
        }
        release(&mut self.rope, 5. * dt);
        release(&mut self.flap, 19. * dt);
        self.tap *= 1. - 146. * dt;
        if self.tap.max_element() < 1e-10 {
            self.tap = Vec2::ZERO;
        }

        // Larger air pockets ring lower and for longer. Spray increases both
        // bubble density and the probability of high, short-lived grains.
        let wash = 0.07 * scene.speed + 0.11 * scene.heave + spray;
        if rng.unit() < (8. + 104. * wash) * dt {
            let size = rng.unit();
            let hz = 380. + (3000. + 1250. * spray) * size * size;
            let gain = (0.0078 + 0.0035 * wash) * (0.2 + rng.unit().powi(2));
            self.ring(
                hz,
                hz * (0.013 + 0.047 * rng.unit()),
                0.003 + 5.6 / hz,
                gain,
                0.73 * rng.bipolar() + 0.24 * scene.bow_pan,
            );
        }
        if rng.unit() < 175. * scene.rain * dt {
            let pitch = 1100. + 5200. * rng.unit().powi(2);
            self.ring(
                pitch,
                -0.02 * pitch,
                0.002 + 0.004 * rng.unit(),
                0.015 * rng.unit().powi(2),
                0.91 * rng.bipolar(),
            );
        }

        // Cloth losing pressure snaps in short bursts. Hoisting a furled sail
        // also displaces air before it begins to draw.
        let loose = (scene.luffing * scene.wind * 0.10 + scene.hauling * 0.7).min(1.);
        if rng.unit() < 5.7 * loose * dt {
            self.flap = (0.3 + 0.7 * rng.unit()) * loose.sqrt();
            self.ring(
                85. + rng.unit() * 66.,
                -4.,
                0.037,
                self.flap * 0.04,
                0.5 * rng.bipolar(),
            );
        }
        let stress = (scene.strain * 4. + 0.4 * spray + scene.hauling * 0.6 + self.rope).min(1.);
        if self.creak <= 0. && rng.unit() < (0.08 + 1.5 * stress) * dt {
            self.creak = 0.18 + rng.unit() * 0.46;
            self.creak_side = 0.61 * rng.bipolar();
            self.pitch = (150. + rng.unit() * 188.) * (29. / scene.length).sqrt();
            self.friction = 0.;
        }
        if self.creak > 0. {
            self.creak -= dt;
            self.friction -= dt;
            if self.friction <= 0. {
                // The intervals shorten and loosen as a timber slips.
                let pressure = (self.creak * 5.2).clamp(0., 1.);
                let pitch = self.pitch * (1. + 0.32 * self.creak + 0.063 * rng.bipolar());
                let level = pressure * (0.007 + 0.013 * stress) * (1. + 0.3 * rng.bipolar());
                self.ring(pitch, 0., 0.012, level, self.creak_side);
                self.tap = self.tap.max(pan(self.creak_side) * (level * 2.4));
                self.ring(pitch * 3.1, 0., 0.006, level * 0.75, self.creak_side);
                self.friction = (0.018 + 0.011 * rng.bipolar()) / (pressure + 0.25);
            }
        }
    }

    #[inline]
    pub fn next(&mut self) -> Vec2 {
        let mut sample = Vec2::ZERO;
        let mut i = 0;
        while i < self.count {
            let voice = &mut self.rings[i];
            voice.state = voice.turn.rotate(voice.state);
            voice.turn = voice.glide.rotate(voice.turn);
            sample += voice.gain * voice.state.y;
            voice.remaining -= 1;
            if voice.remaining == 0 {
                self.count -= 1;
                self.rings[i] = self.rings[self.count];
            } else {
                i += 1;
            }
        }
        sample
    }
}
