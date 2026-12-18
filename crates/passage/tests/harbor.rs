use glam::Vec3Swizzles;
use passage::{
    HZ, Launch, Order, Scenario, Simulation,
    bay::{CHANNEL, ground},
};
#[test]
fn soundings_follow_chart_tide_and_cargo() {
    let mut launch = Launch::new(Scenario::Calm);
    let mut cutter = Simulation::new(launch);
    launch.outfit = passage::Outfit::Trader;
    let trader = Simulation::new(launch);
    let clear = cutter.under_keel().unwrap();
    assert!(clear > trader.under_keel().unwrap());
    cutter.rebase(glam::DVec2::new(1024., -1024.));
    assert!((clear - cutter.under_keel().unwrap()).abs() < 0.0001);
    let mut water = Scenario::Calm.water();
    water.tide.phase = std::f32::consts::FRAC_PI_2;
    cutter.set_weather(water, 0.);
    assert!((clear + water.tide.amplitude - cutter.under_keel().unwrap()).abs() < 0.0001);
    assert!(
        Simulation::new(Launch::new(Scenario::Chop))
            .under_keel()
            .is_none()
    );
}

#[test]
fn the_cutter_can_sail_each_gate() {
    let mut sim = Simulation::new(Launch::new(Scenario::Calm));
    while sim.tick < 240 * HZ && sim.gates < CHANNEL.len() {
        let i = sim.gates;
        // Refresh a compass order every two seconds. Aim to windward to
        // allow for the current rather than modifying the actual helm.
        let pos = sim.player().position.xz();
        let next = CHANNEL[i].center;
        if sim.tick.is_multiple_of(HZ * 2) && next.distance(pos) > 8. {
            let delta = next - pos;
            sim.issue(0, Order::Course(delta.x.atan2(-delta.y) - 0.14));
        }
        sim.step();
        assert!(!sim.grounded);
        if i != sim.gates {
            eprintln!(
                "gate {} at t={:.1}s, x={:.1}m",
                sim.gates,
                sim.tick as f32 / HZ as f32,
                sim.player().position.x
            );
        }
    }
    assert_eq!(
        sim.gates,
        CHANNEL.len(),
        "stalled near {:?}",
        sim.player().position
    );
}
#[test]
fn glancing_contact_does_not_cross_the_headland() {
    let mut sim = Simulation::new(Launch::new(Scenario::Calm));
    sim.issue(0, Order::Course(116f32.to_radians()));
    let mut touched = false;
    for _ in 0..HZ * 135 {
        sim.step();
        assert!(ground(sim.player().position.xz()) < 0.);
        if sim.grounded {
            assert!(sim.under_keel().unwrap() < 0.1);
        }
        touched |= sim.grounded;
    }
    assert!(touched, "missed target, {:?}", sim.player().position);
}

#[test]
fn flow_and_coastal_waves_follow_the_chart_origin() {
    let anchor = glam::DVec2::new(17_123_987.125, -14_500_770.5);
    let mut sim = Simulation::new_at(Launch::new(Scenario::Race), anchor);
    let p = sim.player().position.xz();
    let offshore = sim.ocean.weather(p);
    let current = sim.weather().current;
    assert!(current.length() > offshore.current.length() * 1.7);
    assert!((sim.player().velocity.xz() - current - glam::Vec2::NEG_Y * 2.1).length() < 0.0001);
    for _ in 0..2 * HZ {
        sim.step();
    }
    let points = CHANNEL.map(|gate| {
        let at = gate.center + sim.chart_offset();
        (sim.weather_at(at).current, sim.sample_water(0, at))
    });
    let drift = sim.wake_drift_offset(0.);
    let shift = sim.rebase(anchor + glam::DVec2::new(1024., 1024.));
    assert_eq!(drift, sim.wake_drift_offset(0.));
    for (gate, (water, before)) in CHANNEL.iter().zip(points) {
        let at = gate.center + shift;
        assert!(sim.weather_at(at).current.distance(water) < 0.00001);
        let after = sim.sample_water(0, at);
        assert!((before.height - after.height).abs() < 0.0005);
        assert!(before.normal.distance(after.normal) < 0.002);
        assert!(before.velocity.distance(after.velocity) < 0.002);
    }
}

#[test]
fn tidal_grounding_and_refloating_on_the_sand_bank() {
    let mut launch = Launch::new(Scenario::Calm);
    launch.hull = passage::HullClass::Frigate;
    let mut plan = launch.plan();
    plan.flagship.canvas = 0.;
    plan.flagship.velocity = glam::Vec2::ZERO;
    let sea = &mut plan.weather;
    sea.tide.amplitude = 2.5;
    sea.tide.phase = 1.5 * std::f32::consts::PI;
    sea.tide.flood = glam::Vec2::ZERO;
    sea.current = glam::Vec2::ZERO;
    sea.wind = glam::Vec2::ZERO;
    sea.swell = [ocean::Swell::NONE; 2];
    let mut high = *sea;
    high.tide.phase = 0.5 * std::f32::consts::PI;
    let mut sim = Simulation::from_plan(plan);
    sim.step();
    assert!(sim.grounded && sim.under_keel().unwrap() < 0.);
    let mut carry = 0.;
    for i in 0..2 * HZ {
        sim.step();
        if i >= HZ {
            carry += sim.ground_reaction().unwrap().impulse.y;
        }
    }
    let fraction = carry / (sim.player().spec.displacement() * 9.81);
    eprintln!(
        "On the bank, the bed carries {:.1}% of loaded weight",
        fraction * 100.
    );
    assert!(fraction > 0.015 && fraction < 1.);
    sim.set_weather(high, 6.);
    for _ in 0..7 * HZ {
        sim.step();
    }
    assert!(!sim.grounded && sim.under_keel().unwrap() > 2.);
    assert_eq!(sim.ground_reaction().unwrap().count, 0);
    assert!(sim.player().position.xz().length() < 0.25);
}

#[test]
fn a_stranding_in_live_surf_and_an_ebb_tide_release() {
    use glam::Vec2;
    use passage::surf::{SIZE, STEP_M, WIDTH};
    let mut sim = Simulation::new(Launch::new(Scenario::Race));
    sim.issue(0, Order::Course(330f32.to_radians()));
    let mut stopped = false;
    let mut first = None;
    let mut high = 0_f32;
    let mut low = 0_f32;
    let mut aerated = 0_f32;
    let mut response = Vec2::ZERO;
    let mut peak_roll = 0_f32;
    let mut least = 0_f32;
    let mut before = 0_f32;
    let mut grounded_at = Vec2::ZERO;
    for tick in 1..=76 * HZ {
        sim.step();
        let ship = sim.player();
        peak_roll = peak_roll.max(ship.roll().abs());
        assert!(ship.velocity.length() < 13. && ship.angular_velocity.length() < 2.);
        if sim.grounded && first.is_none() {
            first = Some(tick);
            grounded_at = ship.position.xz();
        }
        if first.is_none() {
            before = before.max(ship.speed());
        } else {
            least = least.min(sim.under_keel().unwrap());
            stopped |= ship.velocity.xz().length() < 0.15;
        }
        if tick % 12 == 0 && (42 * HZ..=55 * HZ).contains(&tick) {
            let surf = sim.surf().unwrap();
            let tide = sim.weather().tide;
            let mut air = 0.;
            for (i, b) in surf.cells() {
                let level = b.weight * (b.height - tide);
                assert!((0. ..=1.).contains(&b.foam) && b.velocity.is_finite());
                air += b.weight * b.foam;
                if level > high {
                    high = level;
                    let p = (Vec2::new((i % SIZE) as f32, (i / SIZE) as f32) + 0.5) * STEP_M;
                    response = p + ((surf.center() - p) / WIDTH).round() * WIDTH;
                }
                low = low.min(level);
            }
            aerated = aerated.max(air * STEP_M * STEP_M);
        }
        if tick == 55 * HZ {
            let mark = sim.sample_water(0, response);
            let shift = sim.rebase(glam::DVec2::new(1024., -1024.));
            let moved = sim.sample_water(0, response + shift);
            assert!((mark.height - moved.height).abs() < 0.001);
            assert!(mark.velocity.distance(moved.velocity) < 0.002);
            sim.rebase(glam::DVec2::ZERO);
        }
    }
    let t = first.unwrap() as f32 / HZ as f32;
    let sailed = (sim.player().position.xz() - grounded_at).length();
    eprintln!(
        "Touch {t:.2} s from {before:.2} m/s, chart gap {least:.3} m, roll {:.2}°, at 76 s {sailed:.2} m clear, surf {low:.2}..{high:.2} m, {aerated:.2} m² white",
        peak_roll.to_degrees()
    );
    assert!(stopped && before > 6. && (40. ..45.).contains(&t));
    assert!(high > 1.5 && low < -0.7 && aerated > 160.);
    assert!(sailed > 10. && !sim.grounded);
}
