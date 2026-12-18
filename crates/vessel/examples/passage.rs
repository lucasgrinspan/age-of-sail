//! Reproduce seakeeping trials with the same spectral ocean used for rendering.
//!
//! cargo run --release -p vessel --example passage -- 120 42
//! cargo run --release -p vessel --example passage -- 180 --stress

use glam::{Vec2, Vec3, Vec3Swizzles};
use ocean::{Ocean, SeaState};
use std::sync::Arc;
use vessel::{HullClass, Ship, ShipSpec, WaterSample};

const DT: f32 = 1. / 60.;
const SEEDS: [u64; 4] = [7, 42, 99, 2169];
const HEADINGS: [f32; 6] = [0., 45., 100., 180., 220., 310.];

#[derive(Clone, Copy, Default)]
struct Metric {
    sum: f64,
    square_sum: f64,
    peak: f32,
}

impl Metric {
    fn record(&mut self, value: f32) {
        assert!(value.is_finite());
        self.sum += f64::from(value);
        self.square_sum += f64::from(value).powi(2);
        self.peak = self.peak.max(value.abs());
    }

    fn stats(self, count: f64) -> String {
        let mean = self.sum / count;
        let sd = (self.square_sum / count - mean * mean).max(0.).sqrt();
        format!("{mean:5.1}±{sd:<4.1}")
    }
}

struct Passage {
    ship: Ship,
    course: f32,
    surge: Metric,
    sway: Metric,
    heave: Metric,
    roll: Metric,
    pitch: Metric,
    yaw_rate: Metric,
    slam: Metric,
    gap: Metric,
    air: Metric,
}

impl Passage {
    fn new(spec: Arc<ShipSpec>, heading: f32, canvas: f32, sea: &Ocean) -> Self {
        let course = heading.to_radians();
        let mut ship = Ship::new(spec, Vec3::Y * sea.sample(Vec2::ZERO).height, course);
        ship.set_canvas(canvas);
        ship.velocity = ship.forward() * 4.;
        ship.prepare(sea.weather(Vec2::ZERO).wind);
        Self {
            ship,
            course,
            surge: Metric::default(),
            sway: Metric::default(),
            heave: Metric::default(),
            roll: Metric::default(),
            pitch: Metric::default(),
            yaw_rate: Metric::default(),
            slam: Metric::default(),
            gap: Metric::default(),
            air: Metric::default(),
        }
    }

    fn step(&mut self, sea: &Ocean, coarse: bool) {
        let s = &mut self.ship;
        s.orders.helm = s.steer_to(self.course);
        let wind = sea.weather(s.position.xz()).wind;
        let sample = |point| {
            let w = sea.sample(point);
            WaterSample {
                height: w.height,
                velocity: w.velocity,
                normal: w.normal,
            }
        };
        if coarse {
            s.step_coarse(DT, wind, sample);
        } else {
            s.step(DT, wind, sample);
        }
        self.surge.record(s.speed());
        self.sway.record(
            s.velocity
                .dot(s.forward().cross(Vec3::Y).normalize_or_zero()),
        );
        self.heave.record(s.position.y);
        self.roll.record(s.roll().to_degrees());
        self.pitch.record(s.pitch().to_degrees());
        self.yaw_rate.record(s.heading_rate().to_degrees());
        self.slam.record(s.bow_impact);
        let gap = |p: Vec3| p.y - sea.sample(p.xz()).height;
        let center = gap(s.position);
        let end = s.forward() * (s.spec.length * 0.5);
        self.gap.record(center);
        // A conservative launch diagnostic, not a wet-surface calculation.
        // Compare the keel amidships and one metre below the waterline at
        // both ends. All three points must simultaneously clear the water.
        let minimum = (center - s.spec.draft)
            .min(gap(s.position + end) - 1.)
            .min(gap(s.position - end) - 1.);
        self.air.record(minimum.max(0.));
    }

    fn summarize(&self, ticks: usize) {
        let n = ticks as f64;
        println!(
            "{:<7} {:6.1}° {:4.0}%  {} {} {} {} {} {}  {:5.1} {:5.1} {:5.1} {:5.1}",
            self.ship.spec.class.name(),
            self.course.to_degrees(),
            self.ship.target_canvas() * 100.,
            self.surge.stats(n),
            self.sway.stats(n),
            self.heave.stats(n),
            self.roll.stats(n),
            self.pitch.stats(n),
            self.yaw_rate.stats(n),
            self.roll.peak,
            self.slam.peak,
            self.gap.peak,
            self.air.peak,
        );
    }
}

fn run(
    state: SeaState,
    seed: u64,
    canvas: f32,
    ticks: usize,
    stress: bool,
    coarse: bool,
) -> Vec<Passage> {
    let mut sea = Ocean::new(state, seed);
    let mut ships = Vec::new();
    for hull in HullClass::ALL {
        let spec = Arc::new(ShipSpec::new(hull));
        for heading in HEADINGS {
            if !stress && heading != 0. {
                continue;
            }
            ships.push(Passage::new(spec.clone(), heading, canvas, &sea));
            if stress {
                ships.push(Passage::new(spec.clone(), heading, 1., &sea));
            }
        }
    }
    for _ in 0..ticks {
        sea.advance(DT);
        for ship in &mut ships {
            ship.step(&sea, coarse);
        }
    }
    ships
}

fn main() {
    let mut args = std::env::args().skip(1);
    let seconds: usize = args
        .next()
        .map(|v| v.parse().expect("duration in whole seconds"))
        .unwrap_or(120);
    assert!(seconds > 0);
    let ticks = seconds * 60;
    let mode = args.next().unwrap_or_else(|| "42".to_owned());
    let coarse = args.any(|arg| arg == "--coarse");
    if coarse {
        println!("Coarse six-probe dynamics");
    }
    println!("Means ± standard deviation in m, s, °. Last four columns give absolute peaks.");
    println!(
        "Hull     course sail  Surge      Sway       Heave      Roll       Pitch      Yaw rate    Roll°  Slam   Gap   Air"
    );
    if mode == "--stress" {
        let jobs = SEEDS.map(|seed| {
            std::thread::spawn(move || run(SeaState::storm(), seed, 0.35, ticks, true, coarse))
        });
        for (seed, job) in SEEDS.into_iter().zip(jobs) {
            let ships = job.join().expect("seakeeping trial failed");
            println!(
                "\nStorm   {seconds}s   seed {seed}   {} passages",
                ships.len()
            );
            for ship in ships {
                ship.summarize(ticks);
            }
        }
    } else {
        let seed = mode.parse().expect("numeric seed or --stress");
        for (name, state, canvas) in [
            ("Calm", SeaState::calm(), 1.),
            ("Chop", SeaState::chop(), 1.),
            ("Swell", SeaState::swell(), 0.85),
            ("Storm", SeaState::storm(), 0.35),
        ] {
            println!("\n{name}   {seconds}s   seed {seed}");
            for ship in run(state, seed, canvas, ticks, false, coarse) {
                ship.summarize(ticks);
            }
        }
    }
}
