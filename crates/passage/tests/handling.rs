//! Playable drills on the real seeded sea. Every intervention is a bridge
//! order, with the normal crew, helm and weather running between orders.
use glam::Vec3Swizzles;
use passage::{HZ, HullClass, Launch, Order, Outfit, Scenario, Simulation};

fn order(sim: &mut Simulation, command: Order) {
    sim.issue(0, command).unwrap();
}

fn steer(sim: &mut Simulation, degrees: f32) {
    order(sim, Order::Course(degrees.to_radians()));
}

fn advance(sim: &mut Simulation, seconds: u64) {
    for _ in 0..seconds * HZ {
        sim.step();
    }
}

// Average through-water speed and absolute heel over a stretch of waves.
fn leg(sim: &mut Simulation, seconds: u64) -> (f32, f32) {
    let n = seconds * HZ;
    let mut speed = 0.;
    let mut heel = 0.;
    for _ in 0..n {
        sim.step();
        speed += sim.player().log_speed();
        heel += sim.player().roll().abs().to_degrees();
    }
    (speed / n as f32, heel / n as f32)
}

#[test]
fn shortening_sail_in_the_squall_reduces_heel_while_making_way() {
    let trial = |reef| {
        let mut sim = Simulation::new(Launch::new(Scenario::Squall));
        order(&mut sim, Order::Canvas(1.));
        advance(&mut sim, 28);
        if reef {
            order(&mut sim, Order::Canvas(0.35));
            assert!(sim.player().canvas() > 0.98);
            advance(&mut sim, 3);
            assert!((sim.player().canvas() - 0.35).abs() < 0.01);
            advance(&mut sim, 11);
        } else {
            advance(&mut sim, 14);
        }
        leg(&mut sim, 28)
    };
    let (speed, heel) = trial(false);
    let (reefed_speed, reefed_heel) = trial(true);
    eprintln!(
        "Squall 42–70 s, speed {speed:.2} vs {reefed_speed:.2} m/s, mean absolute heel {heel:.2}° vs {reefed_heel:.2}°"
    );
    assert!(
        heel > 20. && reefed_heel < 0.72 * heel,
        "{heel}° vs {reefed_heel}°"
    );
    assert!(reefed_speed > speed * 0.72 && reefed_speed > 7.);
}

#[test]
fn compass_orders_can_tack_the_brig_to_windward() {
    let mut sim = Simulation::new(Launch::new(Scenario::Chop));
    advance(&mut sim, 14);
    let windward = -sim.launch.scenario.water().wind.normalize();
    // Sail on both sides of the prevailing wind, which comes from 248°.
    for (course, seconds) in [(305., 42), (191., 45)] {
        steer(&mut sim, course);
        let start = sim.player().position.xz();
        advance(&mut sim, seconds);
        let delta = sim.player().position.xz() - start;
        assert!(delta.dot(windward) > 1.5 * seconds as f32, "{delta:?}");
        assert!((sim.player().heading().to_degrees() - course).abs() < 6.);
    }
}

#[test]
fn a_brig_caught_in_irons_can_use_sternway_to_recover() {
    let mut sim = Simulation::new(Launch::new(Scenario::Chop));
    advance(&mut sim, 14);
    steer(&mut sim, 248.);
    advance(&mut sim, 36);
    let (astern, _) = leg(&mut sim, 5);
    assert!(astern < -0.5, "expected sternway, got {astern} m/s");
    steer(&mut sim, 315.);
    advance(&mut sim, 26);
    let (ahead, _) = leg(&mut sim, 4);
    assert!(ahead > 4., "recovered to only {ahead} m/s");
    assert!((sim.player().heading().to_degrees() - 315.).abs() < 6.);
}

#[test]
fn different_loadouts_carry_momentum_under_bare_poles_then_accelerate() {
    for (hull, outfit) in [
        (HullClass::Cutter, Outfit::Trader),
        (HullClass::Brig, Outfit::Ballast),
        (HullClass::Frigate, Outfit::Storm),
    ] {
        let mut sim = Simulation::new(Launch {
            hull,
            outfit,
            ..Launch::new(Scenario::Chop)
        });
        steer(&mut sim, 0.);
        advance(&mut sim, 11);
        let (initial, _) = leg(&mut sim, 3);
        order(&mut sim, Order::Canvas(0.));
        advance(&mut sim, 4);
        assert!(sim.player().canvas() < 0.001);
        let (coasting, _) = leg(&mut sim, 3);
        assert!(coasting > 0.55 * initial);
        advance(&mut sim, 48);
        let (slowing, _) = leg(&mut sim, 5);
        order(&mut sim, Order::Canvas(1.));
        advance(&mut sim, 12);
        let (underway, _) = leg(&mut sim, 4);
        assert!(
            slowing < 0.78 * initial && underway > 1.3 * slowing,
            "{hull:?} {outfit:?}: {initial} → {slowing} → {underway} m/s"
        );
    }
}
