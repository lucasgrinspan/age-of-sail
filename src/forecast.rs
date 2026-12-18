//! A forecast is edited off the simulation clock. Committing the whole
//! forecast is one weather event, independent of pointer sampling rate.
use glam::Vec2;
use passage::{KNOTS, Scenario, SeaState};
use winit::keyboard::KeyCode::{self, *};

#[derive(Clone, Copy, PartialEq)]
enum Scale {
    Linear,
    Bearing,
    Fetch,
    Period,
}

pub struct Rule {
    pub name: &'static str,
    pub hint: &'static str,
    unit: &'static str,
    min: f32,
    max: f32,
    step: f32,
    scale: Scale,
}

impl Rule {
    const fn new(
        name: &'static str,
        unit: &'static str,
        max: f32,
        step: f32,
        hint: &'static str,
    ) -> Self {
        Self {
            name,
            unit,
            min: 0.,
            max,
            step,
            scale: Scale::Linear,
            hint,
        }
    }
    const fn bearing(name: &'static str, hint: &'static str) -> Self {
        Self {
            scale: Scale::Bearing,
            ..Self::new(name, "°", 360., 1., hint)
        }
    }
    fn amount(&self, x: f32) -> f32 {
        let t = ((x - self.min) / (self.max - self.min)).clamp(0., 1.);
        match self.scale {
            Scale::Linear | Scale::Bearing => t,
            Scale::Fetch => t.sqrt(),
            Scale::Period => (x / self.min).ln() / (self.max / self.min).ln(),
        }
    }
    fn value(&self, t: f32) -> f32 {
        let a = t.clamp(0., 1.);
        match self.scale {
            Scale::Linear | Scale::Bearing => self.min + (self.max - self.min) * a,
            Scale::Fetch => self.max * a * a,
            Scale::Period => self.min * (self.max / self.min).powf(a),
        }
    }
}

pub const ROWS: usize = 8;
const COUNT: usize = 3 * ROWS;
const MAX_H: f32 = 0.065 * 9.81 / std::f32::consts::TAU;
const LINK: &str = "Height and period move together if the waves get too steep.";
pub const RULES: [Rule; COUNT] = [
    Rule::new(
        "Wind at 10 m",
        " kn",
        54.,
        0.5,
        "Wind at mast height is stronger. The crew trims to apparent wind.",
    ),
    Rule::bearing("Wind from", "A westerly comes from 270° and blows east."),
    Rule::new(
        "Gusts",
        "%",
        45.,
        1.,
        "Stronger gusts also shift the wind direction across the water.",
    ),
    Rule {
        scale: Scale::Fetch,
        ..Rule::new(
            "Fetch",
            " km",
            300.,
            0.1,
            "Upwind distance over open water. Set zero for no local wind waves.",
        )
    },
    Rule::new(
        "Exposure",
        "%",
        110.,
        1.,
        "Lower the local wind waves while keeping a good sailing breeze.",
    ),
    Rule::new(
        "Cloud",
        "%",
        100.,
        1.,
        "The cloud layer moves with the wind and casts shadows on the water.",
    ),
    Rule::new(
        "Rain",
        "%",
        100.,
        1.,
        "Rain bands follow gusts. Watch rain rings from the bow.",
    ),
    Rule::new(
        "Storm",
        "%",
        100.,
        1.,
        "Darkens the sky and drives spray and lightning. N turns lightning off.",
    ),
    Rule::new("Swell height", " m", 11., 0.1, LINK),
    Rule {
        min: 4.,
        ..Rule::new("Peak period", " s", 16., 0.1, LINK)
    },
    Rule::bearing(
        "Swell from",
        "Point the bow into the swell or let it run up under the stern.",
    ),
    Rule::new(
        "Cross sea",
        " m",
        6.,
        0.1,
        "A second wave train arrives independently of the wind and first swell.",
    ),
    Rule {
        min: 4.,
        ..Rule::new("Peak period", " s", 14., 0.1, LINK)
    },
    Rule::bearing("Cross sea from", "Opposing bearings make a confused sea."),
    Rule::new(
        "Sharpness",
        "%",
        170.,
        1.,
        "Choppier horizontal orbits pinch the crests and widen the troughs.",
    ),
    Rule::new(
        "Whitecaps",
        "%",
        145.,
        1.,
        "Foam builds on compressed waves and lingers after they pass.",
    ),
    Rule::new(
        "Current",
        " kn",
        6.,
        0.1,
        "Background drift. A following current carries you over the ground.",
    ),
    Rule::bearing(
        "Current to",
        "Set the direction the current flows towards, before the tidal stream.",
    ),
    Rule::new(
        "Tide amplitude",
        " m",
        2.5,
        0.1,
        "Half the tidal range. Watch the shore and mind your draft in the bay.",
    ),
    Rule {
        min: 2.,
        scale: Scale::Period,
        ..Rule::new(
            "Tidal cycle",
            " min",
            750.,
            1.,
            "Short cycles speed up the tide for coastal trials. Glasswater uses 7 min.",
        )
    },
    Rule::bearing(
        "Phase now",
        "0° is mid flood, 90° high water, 180° mid ebb, 270° low water.",
    ),
    Rule::new(
        "Flood stream",
        " kn",
        3.5,
        0.1,
        "Maximum extra current at mid flood. The ebb runs in reverse.",
    ),
    Rule::bearing(
        "Flood to",
        "Direction of the incoming tide. The stream stops at high and low water.",
    ),
    Rule {
        min: 5.,
        ..Rule::new(
            "Change over",
            " s",
            90.,
            1.,
            "Wind changes first. Long waves retain energy from the previous sea.",
        )
    },
];

pub struct Forecast {
    base: SeaState,
    values: [f32; COUNT],
    pub selected: usize,
    pub dragging: bool,
    now: f64,
}

fn bearing(v: Vec2) -> f32 {
    if v.length_squared() < 1e-9 {
        0.
    } else {
        v.x.atan2(-v.y).to_degrees().rem_euclid(360.)
    }
}

fn vector(bearing: f32) -> Vec2 {
    let (x, z) = bearing.to_radians().sin_cos();
    Vec2::new(x, -z)
}

impl Forecast {
    pub fn new(s: SeaState, now: f64, seconds: f32) -> Self {
        let [a, b] = s.swell;
        let tide = s.tide;
        let phase = (f64::from(tide.phase).to_degrees() + now * 360. / f64::from(tide.period))
            .rem_euclid(360.) as f32;
        Self {
            base: s,
            selected: 0,
            dragging: false,
            now,
            values: [
                s.wind.length() * KNOTS,
                bearing(-s.wind),
                s.gustiness * 100.,
                s.fetch * 0.001,
                s.exposure * 100.,
                s.cloud * 100.,
                s.rain * 100.,
                s.storm * 100.,
                a.height,
                a.period,
                bearing(-a.direction),
                b.height,
                b.period,
                bearing(-b.direction),
                s.sharpness * 100.,
                s.whitecaps * 100.,
                s.current.length() * KNOTS,
                bearing(s.current),
                tide.amplitude,
                tide.period / 60.,
                phase,
                tide.flood.length() * KNOTS,
                bearing(tide.flood),
                seconds,
            ],
        }
    }
    /// Imported fronts must be possible editor settings. Allow roundoff
    /// from the stored vector components and unit conversions.
    pub fn valid(target: SeaState, seconds: f32) -> bool {
        let proposal = Self::new(target, 0., seconds);
        proposal
            .values
            .iter()
            .zip(&RULES)
            .all(|(&v, rule)| v.is_finite() && (rule.min - 0.001..=rule.max + 0.001).contains(&v))
            && target.swell.iter().all(|w| {
                w.height <= MAX_H * w.period.powi(2) + 0.001
                    && (0.99..=1.01).contains(&w.direction.length())
                    && (0.01..=1.).contains(&w.spread)
                    && (0.01..=1.).contains(&w.bandwidth)
            })
    }

    pub fn finish(self) -> (SeaState, f32) {
        let [
            speed,
            from,
            gusts,
            fetch,
            exposure,
            cloud,
            rain,
            storm,
            main,
            period,
            source,
            cross,
            second,
            other,
            shape,
            foam,
            drift,
            set,
            amplitude,
            cycle,
            phase,
            flood,
            flood_to,
            seconds,
        ] = self.values;
        let mut sea = self.base;
        sea.wind = -vector(from) * (speed / KNOTS);
        sea.gustiness = gusts / 100.;
        sea.fetch = fetch * 1000.;
        sea.exposure = exposure / 100.;
        sea.cloud = cloud / 100.;
        sea.rain = rain / 100.;
        sea.storm = storm / 100.;
        for (wave, (h, t, from)) in sea
            .swell
            .iter_mut()
            .zip([(main, period, source), (cross, second, other)])
        {
            wave.height = h;
            wave.period = t;
            wave.direction = -vector(from);
        }
        sea.sharpness = shape / 100.;
        sea.whitecaps = foam / 100.;
        sea.current = vector(set) * (drift / KNOTS);
        sea.tide.amplitude = amplitude;
        sea.tide.period = cycle * 60.;
        sea.tide.phase = (f64::from(phase) - self.now * 360. / f64::from(sea.tide.period))
            .rem_euclid(360.)
            .to_radians() as f32;
        sea.tide.flood = vector(flood_to) * (flood / KNOTS);
        (sea, seconds)
    }
    /// Advisory only. Combine the two independent peak steepnesses in
    /// quadrature. A short, sharp cross-sea can be well within the limit
    /// on each slider individually, yet still knock a cutter on its side.
    pub fn steep_cross_sea(&self) -> bool {
        let steepness = |i| {
            let h: f32 = self.values[i];
            let t: f32 = self.values[i + 1];
            h * std::f32::consts::TAU / (9.81 * t * t)
        };
        let both = steepness(ROWS).hypot(steepness(ROWS + 3));
        both > 0.074 || (both > 0.063 && self.values[14] > 160. && self.values[0] > 38.)
    }
    pub fn preset(&mut self, i: usize) {
        *self = Self::new(Scenario::ALL[i].water(), self.now, self.values[COUNT - 1]);
    }
    pub fn amount(&self, i: usize) -> f32 {
        RULES[i].amount(self.values[i])
    }
    pub fn display(&self, i: usize) -> String {
        let rule = &RULES[i];
        let x = self.values[i];
        if rule.scale == Scale::Bearing {
            return format!("{:03}°", x.round().rem_euclid(360.) as u32);
        }
        if rule.scale == Scale::Fetch && x < 1. {
            return format!("{:.0} m", x * 1000.);
        }
        let places = if x < 1. && rule.unit == " m" {
            2
        } else {
            usize::from(rule.step < 1.)
        };
        format!("{x:.places$}{}", rule.unit)
    }
    pub fn scrub(&mut self, t: f32) {
        let rule = &RULES[self.selected];
        let x = rule.value(t);
        self.set(if rule.scale == Scale::Bearing {
            x.min(359.)
        } else {
            x
        });
    }
    fn set(&mut self, x: f32) {
        let i = self.selected;
        let rule = &RULES[i];
        let value = (x / rule.step).round() * rule.step;
        self.values[i] = if rule.scale == Scale::Bearing {
            value.rem_euclid(360.)
        } else {
            value.clamp(rule.min, rule.max)
        };
        // Hs / deep-water peak wavelength <= 0.065. Preserve the field
        // under the pointer, fitting its companion to the new limit.
        for height in [ROWS, ROWS + 3] {
            let period = height + 1;
            if i == height {
                let minimum = (self.values[height] / MAX_H).sqrt();
                self.values[period] = self.values[period].max((minimum * 10.).ceil() * 0.1);
            } else if i == period {
                let maximum = MAX_H * self.values[period].powi(2);
                self.values[height] = self.values[height].min((maximum * 10.).floor() * 0.1);
            }
        }
    }
    pub fn key(&mut self, k: KeyCode) {
        match k {
            Digit1 => self.preset(0),
            Digit2 => self.preset(1),
            Digit3 => self.preset(2),
            Digit4 => self.preset(3),
            Tab => self.selected = (self.selected + ROWS) % COUNT,
            ArrowUp => self.selected = (self.selected + COUNT - 1) % COUNT,
            ArrowDown => self.selected = (self.selected + 1) % COUNT,
            ArrowLeft | ArrowRight | PageDown | PageUp => {
                let n = match k {
                    ArrowLeft => -1.,
                    ArrowRight => 1.,
                    PageDown => -10.,
                    _ => 10.,
                };
                self.set(self.values[self.selected] + RULES[self.selected].step * n);
            }
            Home => self.scrub(0.),
            End => self.scrub(1.),
            _ => {}
        }
    }
}

#[cfg(test)]
mod stress;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steep_head_seas_do_not_snap_the_camera() {
        use age_of_sail::camera::{Camera, CameraMode};
        use passage::{HZ, HullClass, Launch, Order, STEP, Simulation};

        let sea = stress::Front::Head.edit(10.);
        assert!(sea.steep_cross_sea());
        let (front, duration) = sea.finish();
        let mut sim = Simulation::new(Launch {
            seed: 7,
            hull: HullClass::Cutter,
            ..Launch::new(Scenario::Chop)
        });
        sim.issue(0, Order::Course(0.));
        let mut chase = Camera::new(&sim, CameraMode::Chase);
        let mut deck = Camera::new(&sim, CameraMode::Deck);
        let direction = |camera: &Camera, sim: &Simulation| {
            let view = camera.view(sim);
            (view.target - view.eye).normalize()
        };
        let mut a = direction(&chase, &sim);
        let mut b = direction(&deck, &sim);
        let mut peak = [0f32; 3];
        for tick in 0..75 * HZ {
            if tick == 10 * HZ {
                sim.set_weather(front, duration);
                sim.issue(0, Order::Course(60f32.to_radians()));
                sim.issue(0, Order::Canvas(1.));
            }
            sim.step();
            chase.step(&sim, STEP);
            deck.step(&sim, STEP);
            let na = direction(&chase, &sim);
            let nb = direction(&deck, &sim);
            assert!(na.is_finite() && nb.is_finite());
            peak[0] = peak[0].max(sim.player().pitch().abs().to_degrees());
            peak[1] = peak[1].max(na.angle_between(a).to_degrees());
            peak[2] = peak[2].max(nb.angle_between(b).to_degrees());
            a = na;
            b = nb;
        }
        eprintln!(
            "Steep head sea, max pitch {:.2}°, view change over one tick chase {:.2}° deck {:.2}°",
            peak[0], peak[1], peak[2]
        );
        assert!(peak[1] < 4. && peak[2] < 4.);
    }

    #[test]
    fn knockdown_advisory_considers_both_wave_trains() {
        for scenario in Scenario::ALL {
            assert!(!Forecast::new(scenario.water(), 0., 18.).steep_cross_sea());
        }
        let mut editor = Forecast::new(Scenario::Storm.water(), 0., 5.);
        for i in [ROWS, ROWS + 3] {
            editor.selected = i;
            editor.key(End);
        }
        assert!(editor.steep_cross_sea());
        editor.selected = ROWS + 1;
        editor.key(End);
        assert!(!editor.steep_cross_sea());
    }

    #[test]
    fn editing_is_reversible() {
        for scenario in Scenario::ALL {
            let s = scenario.water();
            let forecast = Forecast::new(s, 5711.731, 18.);
            for (i, rule) in RULES.iter().enumerate() {
                let raw = forecast.values[i];
                assert!(
                    (rule.value(forecast.amount(i)) - raw).abs() < 0.001,
                    "{}",
                    rule.name
                );
            }
            let (edited, duration) = forecast.finish();
            assert_eq!(duration, 18.);
            assert!(s.wind.distance(edited.wind) < 1e-5);
            assert!(s.current.distance(edited.current) < 1e-6);
            assert!(s.tide.flood.distance(edited.tide.flood) < 1e-6);
            assert!((s.tide.phase - edited.tide.phase).sin().abs() < 2e-6);
            for (a, b) in edited.swell.iter().zip(s.swell) {
                assert_eq!(a.period, b.period);
                assert_eq!(a.height, b.height);
                assert!(a.direction.distance(b.direction) < 1e-6);
            }
        }
    }
    #[test]
    fn headings_use_the_right_convention() {
        let mut edit = Forecast::new(SeaState::calm(), 0., 15.);
        for i in [1, 10, 13, 17, 22] {
            edit.selected = i;
            edit.scrub(1.);
            assert_eq!(edit.display(i), "359°");
            edit.key(ArrowRight);
            assert_eq!(edit.display(i), "000°");
            edit.scrub(0.75);
        }
        let (s, _) = edit.finish();
        assert!(s.wind.x > 3. && s.current.x < 0. && s.tide.flood.x < 0.);
        assert!(s.swell.iter().all(|w| w.direction.x > 0.99));
    }
    #[test]
    fn steepness_bound_works_in_both_directions() {
        for height in [ROWS, ROWS + 3] {
            let mut edit = Forecast::new(SeaState::calm(), 0., 15.);
            edit.selected = height;
            edit.scrub(1.);
            assert_eq!(edit.values[height], RULES[height].max);
            assert!(edit.values[height + 1] > 7.5);
            edit.key(ArrowDown);
            edit.scrub(0.);
            assert!(edit.values[height] < 1.7);
        }
    }
}
