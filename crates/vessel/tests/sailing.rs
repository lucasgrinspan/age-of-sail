//! Exercise only public orders and physical outputs. No target-speed
//! assignment, scripted tacks, or assumptions about controller internals.

use glam::{Vec2, Vec3, Vec3Swizzles};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;
use vessel::{HullClass, SailKind, SailStatus, Ship, ShipSpec, WaterSample};

const DT: f32 = 1. / 60.;

fn flat(_: Vec2) -> WaterSample {
    WaterSample::default()
}

fn launch(spec: ShipSpec, wind: Vec2, canvas: f32) -> Ship {
    let mut ship = Ship::new(Arc::new(spec), Vec3::ZERO, 0.);
    ship.set_canvas(canvas);
    ship.prepare(wind);
    ship
}

fn hold(ship: &mut Ship, wind: Vec2, course: f32, ticks: usize) {
    for _ in 0..ticks {
        ship.orders.helm = ship.steer_to(course);
        ship.step(DT, wind, flat);
    }
}

fn signed(rad: f32) -> f32 {
    (rad + PI).rem_euclid(TAU) - PI
}

#[test]
fn wheel_needs_flow_and_reverses_in_sternway() {
    for class in HullClass::ALL {
        let mut calm = launch(ShipSpec::new(class), Vec2::ZERO, 0.);
        calm.orders.helm = 1.;
        for _ in 0..180 {
            calm.step(DT, Vec2::ZERO, flat)
        }
        assert!(calm.position.length() < 0.001);
        assert!(calm.angular_velocity.length() < 0.0001);
        for sign in [-1., 1.] {
            let mut underway = calm.clone();
            underway.velocity = Vec3::NEG_Z * 6. * sign;
            for _ in 0..90 {
                underway.step(DT, Vec2::ZERO, flat)
            }
            assert!(signed(underway.heading()) * sign > 0.05);
        }
    }
}

#[test]
fn direct_helm_is_quicker_but_does_not_instantly_pivot() {
    let mut crew = launch(ShipSpec::new(HullClass::Brig), Vec2::ZERO, 0.);
    crew.orders.helm = 1.;
    crew.velocity = Vec3::NEG_Z * 7.;
    let mut direct = crew.clone();
    direct.orders.direct = true;
    for _ in 0..10 {
        crew.step(DT, Vec2::ZERO, flat);
        direct.step(DT, Vec2::ZERO, flat);
    }
    assert!(direct.rudder > crew.rudder);
    assert!(direct.heading_rate() > crew.heading_rate());
    assert!(direct.heading().to_degrees() < 1.);
}

#[test]
fn every_reef_order_is_measured_in_area_and_takes_time() {
    for class in HullClass::ALL {
        let mut s = launch(ShipSpec::new(class), Vec2::ZERO, 1.);
        for target in [0.9, 0.62, 0.44, 0.15, 0., 0.99, 1.] {
            let old = s.canvas();
            s.set_canvas(target);
            assert!((s.target_canvas() - target).abs() < 1e-5);
            assert_eq!(old, s.canvas());
            for _ in 0..300 {
                s.step(DT, Vec2::ZERO, flat)
            }
            assert!((s.canvas() - target).abs() < 1e-5);
            assert!(s.sails.iter().all(|panel| (0.0..=1.).contains(&panel.set)));
        }
    }
}

#[test]
fn sail_pressure_reverses_when_braced_aback() {
    let w = Vec2::X * 10.;
    let mut s = launch(ShipSpec::new(HullClass::Brig), w, 0.);
    let i = s
        .spec
        .sails
        .iter()
        .position(|p| p.kind == SailKind::Square)
        .unwrap();
    assert_eq!(s.sail_status(i), SailStatus::Furled);
    s.set_sail(i, 1.);
    s.prepare(w);
    assert_eq!(s.sail_status(i), SailStatus::Drawing);
    assert!(s.sails[i].force.z < 0.);
    s.trim(i, Some(0.));
    s.prepare(w);
    assert_eq!(s.sail_status(i), SailStatus::Luffing);
    s.trim(i, Some(0.6));
    s.prepare(w);
    assert_eq!(s.sail_status(i), SailStatus::Aback);
    assert!(s.sails[i].force.z > 0.);
    for _ in 0..240 {
        s.step(DT, w, flat)
    }
    assert!(s.speed() < -0.1);
    s.auto_trim();
    assert!(s.sails.iter().all(|p| p.trim.is_none()));
}

#[test]
fn fore_and_aft_canvas_can_steer_without_a_rudder() {
    let wind = Vec2::new(12., 0.);
    let mut spec = ShipSpec::new(HullClass::Brig);
    spec.handling.rudder_area = 0.;
    let yaw = |mast: usize| {
        let mut s = launch(spec.clone(), wind, 0.);
        let course = spec
            .sails
            .iter()
            .position(|p| p.mast == mast && p.kind == SailKind::Square)
            .unwrap();
        s.set_sail(course, 1.);
        s.prepare(wind);
        for _ in 0..90 {
            s.step(DT, wind, flat)
        }
        signed(s.heading())
    };
    assert!(yaw(0) > 0.001);
    assert!(yaw(1) < -0.001);
}

#[test]
fn upstream_canvas_blankets_the_fore_course_on_a_run() {
    let wind = Vec2::NEG_Y * 10.;
    let mut s = launch(ShipSpec::new(HullClass::Brig), wind, 0.);
    let course = |mast| {
        s.spec
            .sails
            .iter()
            .position(|p| p.kind == SailKind::Square && p.mast == mast)
            .unwrap()
    };
    let fore = course(0);
    let main = course(1);
    s.set_sail(fore, 1.);
    s.prepare(wind);
    let clear = s.sails[fore].force.length();
    s.set_sail(main, 1.);
    s.prepare(wind);
    let shadow = s.sails[fore].force.length();
    assert!(shadow < 0.9 * clear && shadow > 0.2 * clear);
}

#[test]
fn a_veer_at_one_yard_changes_its_trim_without_moving_the_other_yards() {
    let wind = Vec2::new(9., -4.);
    let veered = Vec2::new(-9., -4.);
    let mut local = launch(ShipSpec::new(HullClass::Brig), wind, 1.);
    let fore = local
        .spec
        .sails
        .iter()
        .position(|p| p.kind == SailKind::Square)
        .unwrap();
    let mut offsets = vec![Vec2::ZERO; fore + 1];
    offsets[fore] = veered - wind;
    let mut uniform = local.clone();
    let mut reference = local.clone();
    local.step_with_wind(DT, wind, &offsets, flat);
    uniform.step(DT, veered, flat);
    reference.step(DT, wind, flat);
    assert_ne!(local.sails[fore].angle, reference.sails[fore].angle);
    assert_eq!(local.sails[fore].angle, uniform.sails[fore].angle);
    assert_eq!(local.sails[fore].incidence, uniform.sails[fore].incidence);
    for (i, sail) in local.sails.iter().enumerate() {
        if i != fore {
            assert_eq!(sail.angle, reference.sails[i].angle);
        }
    }
    assert_eq!(
        local.apparent_wind,
        Vec3::new(wind.x, 0., wind.y) - local.velocity
    );
}

#[test]
fn the_receiving_sails_wind_sets_the_direction_of_blanketing() {
    let beam = Vec2::X * 10.;
    let run = Vec2::NEG_Y * 10.;
    let mut ship = launch(ShipSpec::new(HullClass::Brig), beam, 0.);
    let course = |mast| {
        ship.spec
            .sails
            .iter()
            .position(|p| p.kind == SailKind::Square && p.mast == mast)
            .unwrap()
    };
    let fore = course(0);
    let main = course(1);
    for i in [fore, main] {
        ship.set_sail(i, 1.);
        ship.trim(i, Some(0.));
    }
    ship.prepare(beam);
    let mut run_only = ship.clone();
    let mut clear = ship.clone();
    clear.set_sail(main, 0.);
    clear.prepare(beam);
    let mut offsets = vec![Vec2::ZERO; ship.sails.len()];
    offsets[fore] = run - beam;
    ship.step_with_wind(DT, beam, &offsets, flat);
    clear.step_with_wind(DT, beam, &offsets, flat);
    run_only.step(DT, run, flat);
    assert_eq!(ship.sails[fore].force, run_only.sails[fore].force);
    assert!(ship.sails[fore].force.length() < 0.9 * clear.sails[fore].force.length());
    assert!(ship.sails[main].force.length() < run_only.sails[main].force.length());
    assert_eq!(ship.sails[fore].angle, 0.);
}

#[test]
fn no_disturbance_preserves_the_uniform_solution_in_both_probe_modes() {
    let wind = Vec2::new(10., -4.);
    for class in HullClass::ALL {
        let mut a = Ship::new(ShipSpec::new(class).into(), Vec3::new(3., 0., -8.), 0.13);
        assert!(a.sail_center(0).unwrap().y > 1.);
        assert!(a.sail_center(a.sails.len()).is_none());
        a.prepare(wind);
        let mut b = a.clone();
        let mut offsets = vec![Vec2::ZERO; a.sails.len() + 1];
        offsets[a.sails.len()] = Vec2::splat(20.);
        for tick in 0..480 {
            a.orders.helm = (tick as f32 * 0.021).sin();
            b.orders = a.orders;
            if tick % 120 < 60 {
                a.step(DT, wind, flat);
                b.step_with_wind(DT, wind, &offsets, flat);
            } else {
                a.step_coarse(DT, wind, flat);
                b.step_with_wind_coarse(DT, wind, &offsets, flat);
            }
            assert_eq!(a.orientation, b.orientation);
            assert_eq!(a.position, b.position);
            assert_eq!(a.velocity, b.velocity);
            assert_eq!(a.angular_velocity, b.angular_velocity);
            for (i, (sa, sb)) in a.sails.iter().zip(&b.sails).enumerate() {
                assert_eq!(sa.force, sb.force);
                assert_eq!(sa.billow, sb.billow);
                assert_eq!(
                    a.sail_center(i).unwrap(),
                    b.position + b.sail_load(i).unwrap().arm
                );
            }
        }
    }
}

#[test]
fn shared_mast_clears_the_boom_before_setting_the_course() {
    let wind = Vec2::X * 8.;
    let mut s = launch(ShipSpec::new(HullClass::Brig), wind, 0.);
    let gaff = s
        .spec
        .sails
        .iter()
        .position(|p| p.kind == SailKind::Gaff)
        .unwrap();
    let main = s
        .spec
        .sails
        .iter()
        .position(|p| p.kind == SailKind::Square && p.mast == 1)
        .unwrap();
    s.trim(gaff, Some(PI));
    s.trim(main, Some(-PI));
    s.set_sail(gaff, 1.);
    s.prepare(wind);
    s.set_sail(main, 1.);
    let mut previous = s.sails[gaff].angle;
    for _ in 0..300 {
        s.step(DT, wind, flat);
        let boom = s.sails[gaff].angle;
        assert!((boom - previous).abs() <= 0.04);
        if s.sails[main].set > 0. {
            assert!((s.sails[main].angle - boom).abs().to_degrees() < 77.01);
        }
        previous = boom;
    }
    assert_eq!(s.sails[main].set, 1.);
}

#[test]
fn polars_emerge_from_rig_geometry_and_apparent_wind() {
    let speed = |class, bearing: f32| {
        let (x, z) = bearing.to_radians().sin_cos();
        let w = Vec2::new(x, z) * 10.;
        let mut s = launch(ShipSpec::new(class), w, 1.);
        hold(&mut s, w, 0., 2400);
        s.speed()
    };
    for class in HullClass::ALL {
        let beam = speed(class, 90.);
        let broad = speed(class, 120.);
        assert!(speed(class, 0.) < 0.);
        assert!(beam > 7. && broad > 6.);
        assert!(beam > speed(class, 180.));
    }
    assert!(speed(HullClass::Cutter, 45.) > 1.6 * speed(HullClass::Brig, 45.));
    assert!(speed(HullClass::Frigate, 120.) > 1.2 * speed(HullClass::Cutter, 120.));
}

#[test]
fn reefing_reduces_heel_and_surge() {
    let w = Vec2::X * 14.;
    for class in HullClass::ALL {
        let spec = ShipSpec::new(class);
        let mut full = launch(spec.clone(), w, 1.);
        let mut short = launch(spec, w, 0.22);
        hold(&mut full, w, 0., 1800);
        hold(&mut short, w, 0., 1800);
        assert!(full.speed() > short.speed() + 0.8);
        assert!(full.roll() > short.roll() + 0.055);
    }
}

#[test]
fn port_and_starboard_give_mirrored_tacks() {
    for class in HullClass::ALL {
        let sail = |side: f32| {
            let w = Vec2::new(side * 10., 0.);
            let mut s = launch(ShipSpec::new(class), w, 1.);
            hold(&mut s, w, 0., 1800);
            s
        };
        let port = sail(1.);
        let starboard = sail(-1.);
        assert!((port.speed() - starboard.speed()).abs() < 0.002);
        assert!((port.roll() + starboard.roll()).abs() < 0.002);
        assert!(port.roll() > 0.08);
    }
}

#[test]
fn each_rig_makes_stays_under_wheel_alone_and_loses_more_speed_than_wearing() {
    let wind = Vec2::X * 10.;
    for (class, max_secs) in [
        (HullClass::Cutter, 12.),
        (HullClass::Brig, 19.),
        (HullClass::Frigate, 25.),
    ] {
        let mut start = launch(ShipSpec::new(class), wind, 1.);
        hold(&mut start, wind, 0., 300);
        assert!(start.speed() > 4.);
        hold(&mut start, wind, 0., 1500);
        let turn = |helm| {
            let mut s = start.clone();
            s.orders.helm = helm;
            let mut swept = 0.;
            let mut min_speed = s.speed();
            for tick in 1..=1800 {
                let old = s.heading();
                s.step(DT, wind, flat);
                swept += helm * signed(s.heading() - old);
                min_speed = min_speed.min(s.speed());
                if swept >= PI {
                    return (
                        tick as f32 * DT,
                        min_speed,
                        (s.position.x - start.position.x).abs(),
                    );
                }
            }
            panic!("{class:?} failed to turn with helm {helm}");
        };
        let (tack, low_tack, transfer) = turn(-1.);
        let (wear, low_wear, _) = turn(1.);
        assert!(tack < max_secs && tack > wear);
        assert!(low_tack > 1. && low_wear > low_tack + 0.5);
        assert!((1.0..2.5).contains(&(transfer / start.spec.length)));
    }
}

#[test]
fn controller_takes_the_short_arc_across_north() {
    let w = Vec2::X * 10.;
    for class in HullClass::ALL {
        let mut s = launch(ShipSpec::new(class), w, 1.);
        hold(&mut s, w, TAU - 0.17, 1200);
        assert!(s.steer_to(0.17) > 0.);
        hold(&mut s, w, 0.17, 360);
        assert!(signed(s.heading() - 0.17).abs() < 0.02);
    }
}

#[test]
fn inertia_assist_changes_acceleration_without_becoming_an_engine() {
    let w = Vec2::X * 10.;
    let normal = ShipSpec::new(HullClass::Brig);
    let mut unassisted = normal.clone();
    unassisted.handling.acceleration = 1.;
    let mut quick = launch(normal, w, 1.);
    let mut heavy = launch(unassisted, w, 1.);
    hold(&mut quick, w, 0., 300);
    hold(&mut heavy, w, 0., 300);
    assert!(quick.speed() > 5. * heavy.speed());
    let speed = quick.speed();
    quick.set_canvas(0.);
    quick.prepare(Vec2::ZERO);
    hold(&mut quick, Vec2::ZERO, 0., 900);
    assert!(quick.speed() > 0. && quick.speed() < speed);
}

#[test]
fn uniform_drift_does_not_change_the_apparent_forces() {
    let w = Vec2::new(9., -4.);
    let drift = Vec3::new(1.4, 0., 0.7);
    let mut base = launch(ShipSpec::new(HullClass::Brig), w, 1.);
    let mut moving = base.clone();
    moving.velocity += drift;
    moving.water_velocity = drift;
    for _ in 0..600 {
        base.step(DT, w, flat);
        moving.step(DT, w + drift.xz(), |_| WaterSample {
            velocity: drift,
            ..Default::default()
        });
    }
    assert!(base.velocity.distance(moving.velocity - drift) < 0.002);
    assert!(signed(base.heading() - moving.heading()).abs() < 0.001);
    assert!(base.position.distance(moving.position - 10. * drift) < 0.01);
    assert!((base.log_speed() - moving.log_speed()).abs() < 0.002);
}

#[test]
fn varying_wind_is_invariant_to_a_common_current_and_air_drift() {
    let wind = Vec2::new(11., -5.);
    let drift = Vec3::new(1.25, 0., -0.75);
    let mut a = launch(ShipSpec::new(HullClass::Frigate), wind, 1.);
    let mut b = a.clone();
    b.velocity += drift;
    b.water_velocity = drift;
    let offsets: Vec<_> = (0..a.sails.len())
        .map(|i| Vec2::new(-4. + 0.2 * i as f32, (i as f32).sin()))
        .collect();
    for _ in 0..600 {
        a.step_with_wind_coarse(DT, wind, &offsets, flat);
        b.step_with_wind_coarse(DT, wind + drift.xz(), &offsets, |_| WaterSample {
            velocity: drift,
            ..Default::default()
        });
    }
    assert!(a.velocity.distance(b.velocity - drift) < 0.002);
    assert!(a.position.distance(b.position - drift * 10.) < 0.01);
    assert!(a.apparent_wind.distance(b.apparent_wind) < 0.002);
    assert!((a.log_speed() - b.log_speed()).abs() < 0.002);
}

#[test]
fn rudder_force_falls_away_in_a_stall() {
    let mut spec = ShipSpec::new(HullClass::Brig);
    let wind = Vec2::ZERO;
    let yaw = |spec: ShipSpec, speed| {
        let mut s = launch(spec, wind, 0.);
        s.velocity = Vec3::NEG_Z * speed;
        s.orders.helm = 1.;
        for _ in 0..90 {
            s.step(DT, wind, flat)
        }
        signed(s.heading())
    };
    let underway = yaw(spec.clone(), 7.);
    assert!(underway > 0.1 && underway < FRAC_PI_2);
    assert!(yaw(spec.clone(), 0.5) < underway * 0.05);
    spec.handling.rudder_area = 0.;
    assert!(yaw(spec, 7.).abs() < 1e-5);
}
