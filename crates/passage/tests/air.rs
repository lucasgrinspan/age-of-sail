//! Paired trials with identical open-loop orders. The helmsmen compensate
//! for weather helm separately. No force or pose is prescribed.
use glam::{DVec2, Vec2, Vec3, Vec3Swizzles};
use passage::{HZ, KNOTS, Launch, Order, Scenario, Simulation};

fn trial(enabled: bool) -> Simulation {
    let mut sim = Simulation::new(Launch::new(Scenario::Lee));
    sim.set_wakes(true);
    sim.set_wind_shadows(enabled);
    sim
}

fn drive(sim: &Simulation) -> f32 {
    let s = sim.player();
    s.sails
        .iter()
        .map(|v| v.force)
        .sum::<Vec3>()
        .dot(s.forward())
}

#[test]
fn weather_gauge_changes_air_and_drive_at_individual_panels() {
    let mut on = trial(true);
    let mut off = trial(false);
    let mut peak = Vec3::ZERO;
    let mut force = Vec2::ZERO;
    let mut gap = 0_f32;
    for t in 0..21 * HZ {
        on.step();
        off.step();
        // It takes time to blow across the gap.
        if t < HZ {
            assert_eq!(on.player().position, off.player().position);
            assert_eq!(on.wind_delta(0), Vec2::ZERO);
        }
        assert_eq!(off.wind_delta(0), Vec2::ZERO);
        assert_eq!(on.wind_delta(1), Vec2::ZERO);
        let ship = on.player();
        let delta = on.wind_delta(0);
        let wind = ship.apparent_wind.xz();
        let clear = wind - delta;
        let mut avg = Vec2::ZERO;
        let mut variation = 0_f32;
        for (i, sail) in ship.spec.sails.iter().enumerate() {
            let local = on.sail_wind_delta(0, i).unwrap();
            variation = variation.max(local.distance(delta));
            avg += sail.area * local;
        }
        assert!(delta.distance(avg / ship.spec.sail_area()) < 0.00001);
        let loss = 1. - wind.length() / clear.length();
        let shift = clear.angle_to(wind).to_degrees().abs();
        peak = peak.max(Vec3::new(loss, shift, variation));
        if t >= HZ * 10 {
            force += Vec2::new(drive(&on), drive(&off));
            gap = gap.max(off.player().velocity.xz().length() - ship.velocity.xz().length());
        }
    }
    println!(
        "Loss {:.1}% shift {:.2}° sail deviation {:.3} m/s, mean drive ratio {:.3}, peak SOG gap {:.2} kn",
        peak.x * 100.,
        peak.y,
        peak.z,
        force.x / force.y,
        gap * KNOTS
    );
    assert!((0.1..0.22).contains(&peak.x));
    assert!((6.0..15.).contains(&peak.y) && peak.z > 0.9);
    assert!((0.45..0.8).contains(&(force.x / force.y)));
    assert!(gap * KNOTS > 1.3);
}

#[test]
fn windward_furl_leaves_a_moving_wake() {
    let mut a = trial(true);
    let mut b = trial(true);
    let mut samples = Vec::new();
    for t in 0..=21 * HZ {
        if t == 9 * HZ {
            a.issue(1, Order::Canvas(0.)).unwrap();
        }
        a.step();
        b.step();
        if t >= 9 * HZ && t % HZ == 0 {
            samples.push((
                a.ships()[1].canvas(),
                a.wind_delta(0).length(),
                b.wind_delta(0).length(),
            ));
        }
    }
    // The mean disturbance must persist after the new order and then
    // disappear once the last parcel has passed the leeward ship.
    println!("(canvas, furl, stay under sail), 9 to 21 s {samples:?}");
    assert!(samples[2].0 < 0.75 && samples[2].1 > 1.4);
    assert!((samples[2].1 - samples[2].2).abs() < 0.08);
    assert!(samples[4].0 < 0.01 && samples[4].1 > 1.);
    assert!(samples[11].1 < 0.01 && samples[11].2 > 1.);
}

#[test]
fn port_turn_clears_the_shadow() {
    let mut sim = trial(true);
    for t in 0..=29 * HZ {
        if t == 13 * HZ {
            assert!(sim.wind_delta(0).length() > 1.5);
            sim.issue(0, Order::Course(336_f32.to_radians())).unwrap();
        }
        sim.step();
        let gap = sim
            .player()
            .position
            .xz()
            .distance(sim.ships()[1].position.xz());
        assert!(gap > 41.);
    }
    assert!(sim.wind_delta(0).length() < 0.001);
    assert!(sim.player().log_speed() * KNOTS > 16.);
}

#[test]
fn history_follows_the_wind_through_moving_origins_and_can_be_discarded() {
    let anchor = DVec2::new(17_004_510.125, -12_075_822.5);
    let launch = Launch::new(Scenario::Lee);
    let [mut fixed, mut moving] = [0, 1].map(|_| {
        let mut sim = Simulation::new_at(launch, anchor);
        assert!(!sim.wind_shadows_enabled());
        sim.set_wind_shadows(true);
        sim
    });
    let mut worst = 0_f32;
    let mut peak = 0_f32;
    for t in 0..20 * HZ {
        if t % 79 == 0 {
            let offset = DVec2::new((t % 127) as f64 - 58., (t % 173) as f64 - 92.);
            moving.rebase(anchor + offset);
            moving.set_wind_shadows(true);
        }
        fixed.step();
        moving.step();
        peak = peak.max(fixed.wind_delta(0).length());
        worst = worst.max(fixed.wind_delta(0).distance(moving.wind_delta(0)));
    }
    println!("Rebased air field peak {peak:.4}, max error {worst:.6} m/s");
    assert!(peak > 1. && worst < 0.005);
    moving.set_wind_shadows(false);
    assert_eq!(moving.sail_wind_delta(0, 0), Some(Vec2::ZERO));
    assert_eq!(moving.sail_wind_delta(0, 200), None);
    assert_eq!(moving.sail_wind_delta(3, 0), None);
    moving.set_wind_shadows(true);
    moving.step();
    assert_eq!(moving.wind_delta(0), Vec2::ZERO);
}

#[test]
fn fixed_reduction_order_across_worker_counts() {
    let run = |workers| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .unwrap()
            .install(|| {
                let mut sim = Simulation::new(Launch {
                    ships: 96,
                    ..Launch::new(Scenario::Fleet)
                });
                sim.set_wind_shadows(true);
                for _ in 0..11 * HZ {
                    sim.step();
                }
                sim
            })
    };
    let serial = run(1);
    let parallel = run(4);
    assert!((0..96).any(|i| serial.wind_delta(i).length() > 0.1));
    for (id, (s, p)) in serial.ships().iter().zip(parallel.ships()).enumerate() {
        assert_eq!(s.position, p.position);
        assert_eq!(s.orientation, p.orientation);
        assert_eq!(serial.wind_delta(id), parallel.wind_delta(id));
    }
}
