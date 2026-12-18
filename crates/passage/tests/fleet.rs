use glam::{Vec2, Vec3Swizzles};
use passage::{HZ, Launch, Order, Scenario, Ship, Simulation};
use rayon::ThreadPoolBuilder;

fn fleet(ships: usize) -> Simulation {
    Simulation::new(Launch {
        ships,
        ..Launch::new(Scenario::Fleet)
    })
}

// Project conservative waterline footprints onto each edge normal.
fn gap(a: &Ship, b: &Ship) -> f32 {
    let r = b.position.xz() - a.position.xz();
    let bow = |s: &Ship| s.forward().xz().normalize_or(Vec2::NEG_Y);
    let span = |s: &Ship, axis: Vec2| {
        0.5 * (bow(s).dot(axis).abs() * s.spec.length + bow(s).perp_dot(axis).abs() * s.spec.beam)
    };
    [bow(a), bow(b), bow(a).perp(), bow(b).perp()]
        .into_iter()
        .map(|u| r.dot(u).abs() - span(a, u) - span(b, u))
        .fold(f32::NEG_INFINITY, f32::max)
}

#[test]
fn escort_clears_the_faster_flagship_under_sail() {
    let mut sim = fleet(9);
    let start = sim.ships()[3].position.x;
    let mut abeam = 0.0_f32;
    let mut closest = f32::INFINITY;
    for _ in 0..HZ * 65 {
        sim.step();
        let escort = &sim.ships()[3];
        abeam = abeam.max((escort.position.x - start).abs());
        closest = closest.min(gap(sim.player(), escort));
    }
    assert!(sim.player().position.z < sim.ships()[3].position.z);
    assert!(abeam > 22.);
    // Keep enough space to demonstrate piloting alone cleared the other
    // ship. Physical contact response only acts inside one metre.
    assert!(closest > 4.0, "passed with {closest} m of clearance");
}

#[test]
fn direct_orders_override_station_keeping_even_on_contact() {
    let mut sim = fleet(4);
    // The first ship in the centre column strikes sail and holds course.
    sim.issue(2, Order::Canvas(0.)).unwrap();
    sim.issue(2, Order::Course(0.)).unwrap();
    let mut closest = f32::INFINITY;
    for _ in 0..HZ * 45 {
        sim.step();
        let other = &sim.ships()[2];
        assert_eq!(other.target_canvas(), 0.);
        closest = closest.min(gap(sim.player(), other));
    }
    assert!((0.0..0.5).contains(&closest), "closest gap {closest}");
    assert_eq!(sim.heading_order(), Some(0.));
}

#[test]
fn thread_count_does_not_change_the_watch_or_physics() {
    let trial = |workers| {
        let pool = ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .unwrap();
        pool.install(|| {
            let mut sim = fleet(64);
            for _ in 0..(3 * HZ) {
                sim.step();
            }
            sim
        })
    };
    let one = trial(1);
    let four = trial(4);
    for (a, b) in one.ships().iter().zip(four.ships()) {
        assert_eq!(a.position, b.position);
        assert_eq!(a.velocity, b.velocity);
        assert_eq!(a.orientation, b.orientation);
        assert_eq!(a.angular_velocity, b.angular_velocity);
        assert_eq!(a.orders.helm, b.orders.helm);
        assert_eq!(a.target_canvas(), b.target_canvas());
    }
}

#[test]
#[ignore = "multi-minute passage, use --release -- --ignored"]
fn mixed_fleet_survives_a_passing_squall() {
    let mut sim = Simulation::new(Launch {
        ships: 128,
        ..Launch::new(Scenario::Squall)
    });
    let mut min = f32::INFINITY;
    for _ in 0..180 * HZ {
        sim.step();
        for (i, a) in sim.ships().iter().enumerate() {
            assert!(a.position.is_finite() && a.orientation.is_normalized());
            assert!(a.velocity.length() < 35. && a.angular_velocity.length() < 4.);
            assert!(
                a.roll().abs() < std::f32::consts::FRAC_PI_2
                    && a.pitch().abs() < std::f32::consts::FRAC_PI_3,
                "ship {i} exceeded the reference squall envelope at tick {}",
                sim.tick
            );
            for b in &sim.ships()[i + 1..] {
                if a.position.xz().distance_squared(b.position.xz()) < 50. * 50. {
                    min = min.min(gap(a, b));
                }
            }
        }
    }
    assert!(min > 0., "minimum waterline clearance {min} m");
}
