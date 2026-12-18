use super::dsp::{Band, Drift, Mode, Noise, pan, release};
use super::foley::Foley;
use super::{Cue, Scene};
use glam::Vec2;

#[derive(Default)]
struct Mix {
    wind: Vec2,
    rig: Vec2,
    swell: f32,
    lap: Vec2,
    wash: Vec2,
    foam: Vec2,
    spray: f32,
    breakers: Vec2,
    hiss: Vec2,
    sluice: Vec2,
    spill: Vec2,
    scupper: Vec2,
    rain: f32,
    thump: Vec2,
    cloth: f32,
    rope: f32,
    hull: f32,
    thunder: Vec2,
    crack: Vec2,
}

fn ease(value: &mut f32, target: f32, speed: f32, dt: f32) {
    if target.is_finite() {
        *value += (target - *value) * (dt * speed);
    }
    if value.abs() < 1e-10 {
        *value = 0.;
    }
}

fn smooth_scene(s: &mut Scene, t: &Scene, dt: f32) {
    let fade = |x: &mut f32, v, speed| ease(x, v, speed, dt);
    fade(&mut s.wind, t.wind.clamp(0., 41.), 6.);
    fade(&mut s.wind_pan, t.wind_pan.clamp(-1., 1.), 14.);
    fade(&mut s.bow_pan, t.bow_pan.clamp(-1., 1.), 16.);
    fade(&mut s.speed, t.speed.clamp(0., 19.), 8.);
    fade(&mut s.heave, t.heave.clamp(0., 5.), 9.);
    fade(&mut s.deck_rush, t.deck_rush.clamp(0., 1.), 15.);
    fade(&mut s.deck_pan, t.deck_pan.clamp(-1., 1.), 19.);
    fade(&mut s.intake, t.intake.clamp(0., 40.), 17.);
    fade(&mut s.drainage, t.drainage.clamp(0., 40.), 10.);
    let approach = if t.shore > s.shore { 11. } else { 2.6 };
    fade(&mut s.shore, t.shore.clamp(0., 800.), approach);
    if t.shore > 0. {
        fade(&mut s.shore_pan, t.shore_pan.clamp(-1., 1.), 9.);
    }
    fade(&mut s.strain, t.strain.clamp(0., 1.), 15.);
    fade(&mut s.rain, t.rain.clamp(0., 1.), 3.);
    fade(&mut s.storm, t.storm.clamp(0., 1.), 3.);
    fade(&mut s.hauling, t.hauling.clamp(0., 1.), 16.);
    fade(&mut s.luffing, t.luffing.clamp(0., 1.), 23.);
    fade(&mut s.distance, t.distance.clamp(0., 10_000.), 10.);
    fade(&mut s.length, t.length.clamp(6., 74.), 6.);
}

/// Rolling reflections of a single strike. The initial crack dies away
/// quickly, while successive returns feed a darker, much longer rumble.
#[derive(Default)]
struct Thunder {
    pan: f32,
    front: f32,
    tail: f32,
    delay: f32,
    echoes: u32,
}

impl Thunder {
    fn strike(&mut self, rng: &mut Noise) {
        self.pan = 0.68 * rng.bipolar();
        self.front = 1.;
        self.tail = 0.86;
        self.delay = 0.1 + rng.unit() * 0.26;
        self.echoes = 5;
    }

    fn advance(&mut self, dt: f32, rng: &mut Noise) {
        release(&mut self.front, 10. * dt);
        release(&mut self.tail, 0.98 * dt);
        if self.echoes > 0 {
            self.delay -= dt;
            if self.delay <= 0. {
                let strength = 0.2 * self.echoes as f32 * (0.55 + 0.45 * rng.unit());
                self.front = 0.29 * strength;
                self.tail = (self.tail + strength * 0.54).min(1.);
                self.delay = 0.16 + rng.unit() * 0.53;
                self.echoes -= 1;
            }
        }
    }
}

/// Reproducible stereo renderer. Give it the same sequence of inputs and
/// frame counts for replay. Splitting or joining output buffers is harmless.
pub struct Synth {
    rate: f32,
    stride: u32,
    left: u32,
    noise_scale: f32,
    volume_rate: f32,
    volume: f32,
    gain: f32,
    rng: Noise,
    target: Scene,
    scene: Scene,
    mix: Mix,
    gust: Drift,
    swell: Drift,
    foam: Drift,
    flutter: Drift,
    wind: Band,
    air: Band,
    rig_low: Mode,
    rig_high: Mode,
    water: Band,
    lap: Mode,
    wash: Band,
    spray: Band,
    beach_noise: Noise,
    breakers: Band,
    hiss: Band,
    sluice: Band,
    splash: Band,
    scupper: Mode,
    spray_level: f32,
    rain: Band,
    impact: Mode,
    thump: f32,
    thunder: Thunder,
    rumble: Mode,
    crack: Band,
    foley: Foley,
    cloth: Band,
    rope: Band,
    dc: Vec2,
    dc_rate: f32,
}

impl Synth {
    /// Sample rate in frames per second. Supports 8 kHz through 384 kHz.
    pub fn new(sample_rate: u32, seed: u64) -> Self {
        assert!((8_000..=384_000).contains(&sample_rate));
        let rate = sample_rate as f32;
        let mut rumble = Mode::default();
        rumble.tune(rate, 60., 49.);
        Self {
            rate,
            stride: (rate * 0.001).round() as u32,
            left: 0,
            noise_scale: (rate / 48_000.).sqrt(),
            volume_rate: 1. - (-105. / rate).exp(),
            volume: 1.,
            gain: 0.,
            rng: Noise::new(seed),
            scene: Scene::default(),
            target: Scene::default(),
            mix: Mix::default(),
            gust: Drift::default(),
            swell: Drift::default(),
            foam: Drift::default(),
            flutter: Drift::default(),
            wind: Band::new(rate, 43., 260.),
            air: Band::new(rate, 357., 1820.),
            rig_low: Mode::default(),
            rig_high: Mode::default(),
            water: Band::new(rate, 65., 440.),
            lap: Mode::default(),
            wash: Band::new(rate, 240., 1460.),
            spray: Band::new(rate, 1260., 5590.),
            beach_noise: Noise::new(seed ^ 0x6bda_f05e_475d_e33a),
            breakers: Band::new(rate, 36., 349.),
            hiss: Band::new(rate, 468., 3630.),
            sluice: Band::new(rate, 122., 925.),
            splash: Band::new(rate, 892., 4240.),
            scupper: Mode::default(),
            spray_level: 0.,
            rain: Band::new(rate, 1550., 8860.),
            impact: Mode::default(),
            thump: 0.,
            thunder: Thunder::default(),
            rumble,
            crack: Band::new(rate, 62., 824.),
            foley: Foley::new(rate),
            cloth: Band::new(rate, 97., 895.),
            rope: Band::new(rate, 540., 3400.),
            dc: Vec2::ZERO,
            dc_rate: 1. - (-130. / rate).exp(),
        }
    }

    /// Publish a snapshot. Preserve even a single physics tick of bow entry.
    pub fn update(&mut self, scene: Scene) {
        let entry = (scene.impact - 0.21).max(0.);
        let entry = entry / (3.65 + entry);
        self.thump = self.thump.max(entry);
        self.spray_level = self.spray_level.max(entry);
        self.target = scene;
    }

    pub fn cue(&mut self, cue: Cue) {
        match cue {
            Cue::Thunder => self.thunder.strike(&mut self.rng),
            _ => self.foley.cue(cue, self.target.bow_pan, &mut self.rng),
        }
    }

    /// Set the master gain between zero and one, with a short fade.
    pub fn volume(&mut self, gain: f32) {
        self.volume = if gain.is_finite() {
            gain.clamp(0., 1.)
        } else {
            0.
        };
    }

    /// Write interleaved left and right f32 samples. The slice must contain
    /// whole stereo frames. No allocations are made while rendering.
    pub fn render(&mut self, output: &mut [f32]) {
        assert!(output.len().is_multiple_of(2));
        for stereo in output.as_chunks_mut::<2>().0 {
            stereo.copy_from_slice(&self.frame());
        }
    }

    // Refresh coefficients at ~1 kHz, independent of the game and device
    // buffers. Weather fades much more slowly than individual impacts.
    fn control(&mut self) {
        let dt = self.stride as f32 / self.rate;
        let s = &mut self.scene;
        smooth_scene(s, &self.target, dt);
        let fade = |x: &mut f32, v, speed| ease(x, v, speed, dt);

        let gust = self.gust.next(&mut self.rng, dt, 0.39);
        let wave = self.swell.next(&mut self.rng, dt, 0.30);
        let fizz = self.foam.next(&mut self.rng, dt, 2.1);
        let flutter = self.flutter.next(&mut self.rng, dt, 9.);
        let wind = (s.wind * 0.05).min(1.7) * (1. + 0.33 * gust);
        // Vortex shedding around a stay. Thinner lines sing above the
        // shrouds. A wider band keeps a whole rig from whistling in unison.
        let pitch = 75. + 9.2 * s.wind * (1. + gust * 0.064);
        self.rig_low.tune(self.rate, pitch, pitch * 0.080);
        self.rig_high
            .tune(self.rate, pitch * (2.98 + 0.04 * fizz), pitch * 0.16);
        self.impact
            .tune(self.rate, 92. * (29. / s.length).sqrt(), 63.);
        // A mass of bubbles against the planking has a much broader
        // resonance than the isolated bubbles in the spray.
        let lap_pitch = 446. + 96. * fizz + 46. * flutter;
        self.lap.tune(self.rate, lap_pitch, 0.62 * lap_pitch);
        self.foley.control(dt, s, self.spray_level, &mut self.rng);
        self.thunder.advance(dt, &mut self.rng);

        let m = &mut self.mix;
        m.hull = 1.52 / (1. + 0.0104 * s.distance);
        let bow = pan(s.bow_pan * 0.68) * m.hull;
        let air = pan(s.wind_pan * 0.38);
        m.wind = air * (0.24 * wind);
        m.rig = air * (0.0058 * wind * m.hull * (1. + 0.23 * fizz));
        m.swell = (0.034 + 0.032 * s.heave + 0.033 * s.storm) * (1. + 0.36 * wave);
        let rush = (0.50 + 0.43 * wave + 0.48 * fizz + 0.17 * flutter).clamp(0., 1.65);
        m.lap = pan(0.3 * s.bow_pan + 0.33 * gust)
            * m.hull
            * (0.005 + 0.00048 * s.speed + 0.003 * s.heave)
            * rush;
        let wake = (0.006 + 0.0067 * s.speed + 0.008 * s.heave) * (0.51 + 0.70 * rush);
        let foam = (0.001 + 0.002 * s.speed + 0.003 * s.storm) * (1. + 0.41 * fizz);
        m.wash = (Vec2::splat(0.60 * m.hull) + 0.40 * bow) * wake;
        m.foam = (Vec2::splat(0.55 * m.hull) + 0.45 * bow) * foam;
        m.rain = s.rain * 0.037 * (1. + 0.17 * gust);
        fade(&mut m.cloth, self.foley.flap * 0.22, 160.);
        fade(
            &mut m.rope,
            (self.foley.rope * 0.067 + s.hauling * 0.035) * (1. + flutter * 0.39),
            93.,
        );
        let slam = bow * (self.thump * 0.051);
        m.thump += (slam - m.thump) * (dt * 132.);
        fade(&mut m.spray, self.spray_level, 29.);
        m.wash += bow * (0.11 * m.spray);
        m.foam += bow * (0.05 * m.spray * (1. + 0.17 * flutter));
        // A breaker has a long low wash. The brightest hiss belongs
        // to rapidly rising impact power, as a bore runs up the rocks.
        let surf = (s.shore / (s.shore + 13.)).sqrt();
        let coast = pan(0.92 * s.shore_pan) * surf;
        m.breakers = coast * (0.225 * (1. + 0.14 * wave));
        m.hiss = coast * ((0.031 + 0.034 * surf) * (1. + 0.16 * fizz));
        // The sheet has a broad low rush, a hiss where it pours in
        // and a resonant, changing pitch at the freeing ports.
        let near = 1. / (1. + (s.distance / s.length.max(1.)).powi(2));
        let position = pan(0.86 * s.deck_pan) * near;
        let flood = (s.intake / (s.intake + 1.6)).sqrt();
        let empty = (s.drainage / (s.drainage + 0.45)).sqrt();
        m.sluice = position * (0.17 * s.deck_rush * (1. + 0.19 * fizz) + 0.064 * flood);
        m.spill = position * (0.071 * flood + 0.029 * s.deck_rush) * (1. + 0.21 * flutter);
        m.scupper = position * (0.011 * empty * (1. + 0.28 * flutter));
        self.scupper.tune(
            self.rate,
            562. - 161. * empty + 134. * flutter + 65. * fizz,
            152.,
        );
        release(&mut self.thump, dt * 13.);
        release(&mut self.spray_level, dt * 1.97);

        let crack = pan(self.thunder.pan) * (0.32 * self.thunder.front);
        let rumble = pan(self.thunder.pan * 0.43) * (0.065 * self.thunder.tail);
        m.crack += (crack - m.crack) * (dt * 96.);
        m.thunder += (rumble - m.thunder) * (dt * 21.);
        for tail in [&mut m.thump, &mut m.crack, &mut m.thunder] {
            if tail.max_element() < 1e-10 {
                *tail = Vec2::ZERO;
            }
        }
    }

    #[inline]
    pub(super) fn frame(&mut self) -> [f32; 2] {
        if self.left == 0 {
            self.control();
            self.left = self.stride;
        }
        self.left -= 1;
        let m = &self.mix;
        let wind = self.rng.stereo();
        let air = (wind * 0.62 + self.rng.bipolar() * 0.78) * self.noise_scale;
        let mut signal = m.wind * (self.wind.next(air) + self.air.next(air) * 0.1);
        signal += m.rig * (self.rig_low.next(wind.x) + 0.65 * self.rig_high.next(wind.y));

        let water = self.rng.stereo();
        let wake = self.rng.stereo() * self.noise_scale;
        let waves = (water * 0.77 + self.rng.bipolar() * 0.64) * self.noise_scale;
        signal += self.water.next(waves) * m.swell;
        signal += self.lap.next(water.y) * m.lap;
        signal += self.wash.next(wake) * m.wash;
        signal += self.spray.next(wake) * m.foam;
        signal += self.impact.next(water.x) * m.thump;
        if self.scene.shore > 0. {
            let beach = (self.beach_noise.stereo() * 0.73 + self.beach_noise.bipolar() * 0.68)
                * self.noise_scale;
            signal += self.breakers.next(beach) * m.breakers;
            signal += self.hiss.next(beach) * m.hiss;
        }

        let deck = self.rng.stereo() * self.noise_scale;
        let fabric =
            self.cloth.next(deck) * m.cloth + self.rope.next(deck) * (m.rope + self.foley.tap);
        signal += (fabric + self.foley.next()) * m.hull;
        signal += self.sluice.next(deck) * m.sluice + self.splash.next(deck) * m.spill;
        signal += self.scupper.next(water.x) * m.scupper;
        signal += self.rain.next(self.rng.stereo() * self.noise_scale) * m.rain;
        let sky = self.rng.bipolar();
        signal += self.rumble.next(sky) * m.thunder;
        let crack = (self.rng.stereo() * 0.55 + sky * 0.84) * self.noise_scale;
        signal += self.crack.next(crack) * m.crack;

        self.dc += (signal - self.dc) * self.dc_rate;
        self.gain += (self.volume - self.gain) * self.volume_rate;
        if self.gain < 1e-10 {
            self.gain = 0.;
        }
        let x = (signal - self.dc) * 1.15;
        // Soft ceiling at half scale, with plenty of headroom for other buses.
        let limit = |v: f32| self.gain * v / (1. + 4. * v * v).sqrt();
        [limit(x.x), limit(x.y)]
    }
}
