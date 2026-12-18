//! Compare the same fleet with and without mutual waves. Includes all CPU
//! steps, waterline stamps, probe queries, pilot orders and rigid bodies.
//!
//! cargo run --release -p passage --example wakes
//! cargo run --release -p passage --example wakes -- 512 120 fleet 42
use glam::Vec3Swizzles;
use passage::{HZ, Launch, Scenario, Simulation};
use std::time::Instant;

fn trial(launch: Launch, ticks: u64, enabled: bool) {
    let mut sim = Simulation::new(launch);
    let setup = Instant::now();
    sim.set_wakes(enabled);
    let setup_time = setup.elapsed().as_secs_f64() * 1000.;
    let mut timings = Vec::with_capacity(ticks as usize);
    let mut max_heel = 0_f32;
    let mut max_pitch = 0_f32;
    let mut max_heave = 0_f32;
    let mut peak_wake = 0_f32;
    let mut max_rate = 0_f32;
    let mut min_center = f32::INFINITY;
    let mut sorted = Vec::with_capacity(launch.ships);
    let mut peak_time = 0.;
    let mut surge = 0_f64;
    for _ in 0..ticks {
        let start = Instant::now();
        sim.step();
        timings.push(start.elapsed().as_secs_f64() * 1000.);
        let tide = sim.weather().tide;
        for ship in sim.ships() {
            assert!(
                ship.position.is_finite()
                    && ship.orientation.is_normalized()
                    && ship.angular_velocity.is_finite()
                    && ship.velocity.is_finite()
                    && ship.water_velocity.is_finite()
            );
            max_heel = max_heel.max(ship.roll().abs().to_degrees());
            max_pitch = max_pitch.max(ship.pitch().abs().to_degrees());
            max_rate = max_rate.max(ship.velocity.y.abs());
            surge += f64::from(ship.speed());
        }
        let p = sim.player().position;
        if (p.y - tide).abs() > max_heave {
            max_heave = (p.y - tide).abs();
            peak_time = sim.ocean.time();
        }
        let wake = sim.wake_sample(0, p.xz());
        assert!(
            wake.height.is_finite() && wake.velocity.is_finite() && wake.normal.is_normalized()
        );
        peak_wake = peak_wake.max(wake.height.abs());
        if sim.tick.is_multiple_of(6) {
            sorted.clear();
            sorted.extend(sim.ships().iter().map(|s| s.position.xz()));
            sorted.sort_unstable_by(|a, b| a.y.total_cmp(&b.y));
            for (i, a) in sorted.iter().enumerate() {
                for b in &sorted[i + 1..] {
                    if b.y - a.y >= min_center {
                        break;
                    }
                    min_center = min_center.min(a.distance(*b));
                }
            }
        }
    }
    let n = timings.len();
    timings.sort_by(f64::total_cmp);
    let avg = timings.iter().sum::<f64>() / n as f64;
    println!(
        "{}  setup {:.2} ms  tick mean {:.3}  p50 {:.3}  p95 {:.3}  p99 {:.3} ms",
        if enabled { "coupled" } else { "ambient" },
        setup_time,
        avg,
        timings[n / 2],
        timings[n * 95 / 100],
        timings[n * 99 / 100]
    );
    println!(
        "  Player peak heave {:.3} m at {:.2} s, incident wake {:.3} m",
        max_heave, peak_time, peak_wake
    );
    println!(
        "  Fleet mean speed {:.2} m/s, peak heave speed {:.2} m/s, roll {:.2}°, pitch {:.2}°, closest centres {:.2} m",
        surge / (n * launch.ships) as f64,
        max_rate,
        max_heel,
        max_pitch,
        min_center
    );
}

fn main() {
    let mut args = std::env::args().skip(1);
    let ships = args
        .next()
        .map_or(2, |s| s.parse::<usize>().expect("ship count"));
    let seconds = args
        .next()
        .map_or(24, |s| s.parse::<u64>().expect("seconds"));
    let scenario = args.next().map_or(Scenario::Crossing, |s| {
        s.parse::<Scenario>().expect("scenario")
    });
    let seed = args.next().map_or(42, |s| s.parse::<u64>().expect("seed"));
    assert!(ships > 0 && seconds > 0);
    let launch = Launch {
        ships,
        seed,
        ..Launch::new(scenario)
    };
    println!(
        "{} ships in {}, {} s, seed {}",
        ships,
        scenario.name(),
        seconds,
        seed
    );
    for enabled in [false, true] {
        trial(launch, seconds * HZ, enabled);
    }
}
