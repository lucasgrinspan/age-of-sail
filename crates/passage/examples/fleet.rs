//! Measure the real fixed-tick simulation with rendering disabled.
//!
//! cargo run --release -p passage --example fleet -- 256 180 fleet 42
//! cargo run --release -p passage --example fleet -- 128 180 squall 7
//! cargo run --release -p passage --example fleet -- 128 180 fleet 42 --crossing --wakes
use glam::{Vec2, Vec3Swizzles};
use passage::{HZ, Launch, Order, Scenario, Ship, Simulation};
use std::time::Instant;

#[derive(Clone, Copy)]
struct Hull {
    id: usize,
    p: Vec2,
    bow: Vec2,
    half: Vec2,
}

impl Hull {
    fn new(id: usize, ship: &Ship) -> Self {
        Self {
            id,
            p: ship.position.xz(),
            bow: ship.forward().xz().normalize_or(Vec2::NEG_Y),
            half: Vec2::new(ship.spec.length, ship.spec.beam) * 0.5,
        }
    }

    fn span(self, axis: Vec2) -> f32 {
        self.half.x * self.bow.dot(axis).abs() + self.half.y * self.bow.perp_dot(axis).abs()
    }

    // The largest separating projection is a conservative lower bound on
    // clearance between full-length, full-beam waterline rectangles.
    fn clearance(self, b: Self) -> f32 {
        let r = b.p - self.p;
        [
            self.bow,
            self.bow.perp(),
            b.bow,
            b.bow.perp(),
            r.normalize_or(Vec2::X),
        ]
        .into_iter()
        .map(|axis| r.dot(axis).abs() - self.span(axis) - b.span(axis))
        .fold(f32::NEG_INFINITY, f32::max)
    }
}

#[derive(Default)]
struct Motion {
    surge: f32,
    sway: f32,
    heave: f32,
    roll: f32,
    roll_ship: usize,
    roll_tick: u64,
    pitch: f32,
    yaw_rate: f32,
    bow_impact: f32,
    speed_sum: f64,
}

impl Motion {
    fn sample(&mut self, id: usize, ship: &Ship, tick: u64) {
        assert!(
            ship.position.is_finite()
                && ship.velocity.is_finite()
                && ship.angular_velocity.is_finite()
                && ship.orientation.is_normalized()
                && ship.water_velocity.is_finite()
                && ship.apparent_wind.is_finite()
                && ship.bow_impact.is_finite()
                && ship.rudder.is_finite()
                && ship.orders.helm.is_finite()
                && ship.sails.iter().all(|s| {
                    s.force.is_finite()
                        && s.angle.is_finite()
                        && s.billow.is_finite()
                        && s.incidence.is_finite()
                        && s.trim.is_none_or(f32::is_finite)
                        && (0.0..=1.0).contains(&s.set)
                        && (0.0..=1.0).contains(&s.target)
                }),
            "invalid state at tick {tick}, ship {id}"
        );
        let speed = ship.speed();
        let beam = ship.forward().xz().normalize_or(Vec2::NEG_Y).perp();
        self.speed_sum += f64::from(speed);
        self.surge = self.surge.max(speed.abs());
        self.sway = self.sway.max(ship.velocity.xz().dot(beam).abs());
        self.heave = self.heave.max(ship.position.y.abs());
        let heel = ship.roll().abs().to_degrees();
        if heel > self.roll {
            self.roll = heel;
            self.roll_ship = id;
            self.roll_tick = tick;
        }
        self.pitch = self.pitch.max(ship.pitch().abs().to_degrees());
        self.yaw_rate = self.yaw_rate.max(ship.heading_rate().abs().to_degrees());
        self.bow_impact = self.bow_impact.max(ship.bow_impact);
    }
}

struct Approach {
    hulls: Vec<Hull>,
    centre: f32,
    gap: f32,
    pair: [usize; 2],
    tick: u64,
    overlaps: u64,
}

impl Approach {
    fn new(ships: &[Ship]) -> Self {
        Self {
            hulls: ships
                .iter()
                .enumerate()
                .map(|(i, s)| Hull::new(i, s))
                .collect(),
            centre: f32::INFINITY,
            gap: f32::INFINITY,
            pair: [0, 0],
            tick: 0,
            overlaps: 0,
        }
    }

    fn observe(&mut self, ships: &[Ship], tick: u64) {
        // Independent sweep over the long axis of the fleet. Stop once even
        // the largest hull pair cannot improve either minimum or overlap.
        let mut extent = 0.0_f32;
        for hull in &mut self.hulls {
            *hull = Hull::new(hull.id, &ships[hull.id]);
            extent = extent.max(2.0 * hull.half.length());
        }
        self.hulls.sort_unstable_by(|a, b| a.p.y.total_cmp(&b.p.y));
        for (i, &a) in self.hulls.iter().enumerate() {
            for &b in &self.hulls[i + 1..] {
                let r = b.p - a.p;
                let limit = self.centre.max(extent + self.gap.max(0.));
                if r.y > limit {
                    break;
                }
                if r.length_squared() > limit * limit {
                    continue;
                }
                self.centre = self.centre.min(r.length());
                let gap = a.clearance(b);
                self.overlaps += u64::from(gap < 0.);
                if gap < self.gap {
                    self.gap = gap;
                    self.pair = [a.id, b.id];
                    self.tick = tick;
                }
            }
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let ships = args
        .next()
        .map(|v| v.parse().expect("ship count"))
        .unwrap_or(256);
    let seconds: u64 = args
        .next()
        .map(|v| v.parse().expect("seconds"))
        .unwrap_or(180);
    let scenario = args
        .next()
        .map(|v| v.parse().expect("scenario"))
        .unwrap_or(Scenario::Fleet);
    let seed = args.next().map(|v| v.parse().expect("seed")).unwrap_or(42);
    let mut crossing = false;
    let mut coupled = false;
    let mut shadows = false;
    let mut deck = false;
    for arg in args {
        match arg.as_str() {
            "--crossing" => crossing = true,
            "--wakes" => coupled = true,
            "--wind-shadows" => shadows = true,
            "--deck-water" => deck = true,
            _ => panic!(
                "usage: fleet [ships] [seconds] [scenario] [seed] [--crossing] [--wakes] [--wind-shadows] [--deck-water]"
            ),
        }
    }
    assert!(ships >= 2 && seconds > 0);
    let launch = Launch {
        ships,
        seed,
        ..Launch::new(scenario)
    };
    let mut sim = Simulation::new(launch);
    sim.set_wakes(coupled);
    sim.set_wind_shadows(shadows);
    sim.set_deck_water(0, deck);
    let ticks = HZ * seconds;
    let mut times = Vec::with_capacity(ticks as usize);
    let mut motion = Motion::default();
    let mut approach = Approach::new(sim.ships());
    let slots: Vec<_> = sim
        .ships()
        .iter()
        .skip(1)
        .map(|s| s.position.xz())
        .collect();
    approach.observe(sim.ships(), sim.tick);
    let threads = rayon::current_num_threads();
    println!(
        "{ships} ships for {seconds}s at {HZ} Hz in {}, seed {seed}, {threads} Rayon threads, wake coupling {coupled}, wind shadows {shadows}, flagship deck {deck}",
        scenario.id()
    );
    for _ in 0..ticks {
        if crossing && sim.tick == HZ * 38 {
            sim.issue(0, Order::Course(65.0_f32.to_radians())).unwrap();
        }
        let start = Instant::now();
        sim.step();
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        for (id, ship) in sim.ships().iter().enumerate() {
            motion.sample(id, ship, sim.tick);
        }
        approach.observe(sim.ships(), sim.tick);
    }
    let n = ticks as f64;
    times.sort_unstable_by(f64::total_cmp);
    let percentile = |pct: f64| times[((n - 1.) * pct).round() as usize];
    let mean = times.iter().sum::<f64>() / n;
    println!(
        "Simulation only  mean {mean:.3} ms  p50 {:.3}  p95 {:.3}  p99 {:.3}  max {:.3}  {:.1}x real time",
        percentile(0.5),
        percentile(0.95),
        percentile(0.99),
        percentile(1.),
        1000. / (HZ as f64 * mean)
    );
    println!(
        "Closest centres {:.2} m  minimum waterline box clearance {:.2} m  ships {:?} at {:.2}s  overlapping pair-ticks {}",
        approach.centre,
        approach.gap,
        approach.pair,
        approach.tick as f64 / HZ as f64,
        approach.overlaps
    );
    println!(
        "Mean forward speed {:.2} m/s  peak surge {:.2} m/s  sway {:.2} m/s  heave {:.2} m",
        motion.speed_sum / (n * ships as f64),
        motion.surge,
        motion.sway,
        motion.heave
    );
    println!(
        "Peak roll {:.1}° (ship {} at {:.2}s)  pitch {:.1}°  yaw rate {:.1}°/s  bow impact {:.2} m/s",
        motion.roll,
        motion.roll_ship,
        motion.roll_tick as f64 / HZ as f64,
        motion.pitch,
        motion.yaw_rate,
        motion.bow_impact
    );
    // Measure formation drift independently of the pilots' speed targets.
    // Translating by the median displacement is robust to stragglers.
    let mut travel: Vec<_> = sim
        .ships()
        .iter()
        .skip(1)
        .zip(slots)
        .map(|(ship, station)| ship.position.xz() - station)
        .collect();
    let mid = travel.len() / 2;
    travel.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
    let x = travel[mid].x;
    travel.sort_unstable_by(|a, b| a.y.total_cmp(&b.y));
    let median = Vec2::new(x, travel[mid].y);
    let mut offsets: Vec<_> = travel.iter().map(|p| p.distance(median)).collect();
    offsets.sort_unstable_by(f32::total_cmp);
    println!(
        "Final station offsets from median fleet motion  p50 {:.1} m  p95 {:.1} m  max {:.1} m",
        offsets[mid],
        offsets[offsets.len() * 95 / 100],
        offsets[offsets.len() - 1]
    );
    assert_eq!(approach.overlaps, 0, "waterline proxy overlap");
}
