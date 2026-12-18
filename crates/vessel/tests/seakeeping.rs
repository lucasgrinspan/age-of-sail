use glam::{Quat, Vec2, Vec3, Vec3Swizzles};
use ocean::{Ocean, SeaState};
use std::sync::Arc;
use vessel::{HullClass, SailKind, SailStatus, Ship, ShipSpec, WaterSample};

const DT: f32 = 1. / 60.;

fn launch(spec: ShipSpec) -> Ship {
    Ship::new(Arc::new(spec), Vec3::ZERO, 0.)
}
fn flat(_: Vec2) -> WaterSample {
    WaterSample::default()
}
fn sample(ocean: &Ocean, point: Vec2) -> WaterSample {
    let water = ocean.sample(point);
    WaterSample {
        height: water.height,
        velocity: water.velocity,
        normal: water.normal,
    }
}

#[test]
fn displaced_hulls_return_to_the_design_waterline() {
    for class in HullClass::ALL {
        let mut s = launch(ShipSpec::new(class));
        s.position.y = 0.5;
        s.orientation = Quat::from_rotation_z(0.35) * Quat::from_rotation_x(-0.1);
        s.set_canvas(0.);
        s.prepare(Vec2::ZERO);
        for _ in 0..1200 {
            s.step(DT, Vec2::ZERO, flat)
        }
        assert!(s.position.y.abs() < 0.001);
        assert!(s.pitch().abs() < 0.001 && s.roll().abs() < 0.001);
        assert!((s.orientation.length() - 1.).abs() < 1e-6);
    }
}

#[test]
fn tide_lifts_the_hull_and_current_carries_it() {
    let mut ship = launch(ShipSpec::new(HullClass::Brig));
    let current = Vec3::X * 1.2;
    ship.set_canvas(0.);
    ship.prepare(Vec2::ZERO);
    for i in 0..3600 {
        let height = i as f32 * DT * 0.02;
        ship.step(DT, Vec2::ZERO, |_| WaterSample {
            height,
            velocity: current + Vec3::Y * 0.02,
            normal: Vec3::Y,
        });
    }
    assert!((ship.position.y - 1.2).abs() < 0.03);
    assert!(ship.position.x > 38.);
    assert!(ship.velocity.x > 0.9 && ship.velocity.x < 1.3);
}

#[test]
fn point_weights_change_sinkage_and_trim_without_pose_offsets() {
    let base = ShipSpec::new(HullClass::Brig);
    let load = 40_000.;
    let loaded = base.clone().with_load(load, Vec3::new(0., -2., 0.));
    let predicted = loaded.loaded_draft() - base.draft;
    assert!(predicted > 0.2 && predicted < 0.25);
    let mut even = launch(loaded);
    let mut bow = launch(base.clone().with_load(load, Vec3::new(0., -1., -9.)));
    let mut rail = launch(base.with_load(load, Vec3::new(2., 0., 0.)));
    for ship in [&mut even, &mut bow, &mut rail] {
        for _ in 0..1500 {
            ship.step(DT, Vec2::ZERO, flat)
        }
    }
    assert!((even.position.y + predicted).abs() < 0.001);
    assert!(even.pitch().abs() < 0.001 && even.roll().abs() < 0.001);
    assert!(bow.pitch().to_degrees() < -1.);
    assert!(rail.roll().to_degrees() > 3.);
}

#[test]
fn low_ballast_resists_heel_better_than_equal_topweight() {
    let breeze = Vec2::X * 12.;
    let settle = |height| {
        let spec = ShipSpec::new(HullClass::Brig).with_load(48_000., Vec3::new(0., height, 0.));
        let mut ship = launch(spec);
        ship.prepare(breeze);
        for _ in 0..2100 {
            ship.orders.helm = ship.steer_to(0.);
            ship.step(DT, breeze, flat);
        }
        ship.roll()
    };
    assert!(settle(3.2) > 1.2 * settle(-2.8));
}

#[test]
fn beam_swell_moves_all_six_axes_without_wind_or_orders() {
    let mut ship = launch(ShipSpec::new(HullClass::Brig));
    ship.set_canvas(0.);
    ship.prepare(Vec2::ZERO);
    let mut maximum = Vec3::ZERO;
    let mut rates = Vec3::ZERO;
    for tick in 0..1800 {
        let time = tick as f32 * DT;
        ship.step(DT, Vec2::ZERO, |p| {
            let k = Vec2::new(0.071, 0.054);
            let omega = (k.length() * 9.81).sqrt();
            let (s, c) = (k.dot(p) - time * omega).sin_cos();
            let amp = 1.9;
            let horizontal = k.normalize() * (amp * omega * c);
            WaterSample {
                height: amp * c,
                normal: Vec3::new(amp * s * k.x, 1., amp * s * k.y).normalize(),
                velocity: Vec3::new(horizontal.x, amp * omega * s, horizontal.y),
            }
        });
        maximum = maximum.max(ship.velocity.abs());
        rates = rates.max(ship.angular_velocity.abs());
    }
    assert!(maximum.min_element() > 0.2, "{maximum:?}");
    assert!(rates.min_element() > 0.003, "{rates:?}");
}

#[test]
fn switching_quadrature_does_not_reset_a_ship() {
    let mut fine = launch(ShipSpec::new(HullClass::Frigate));
    let w = Vec2::new(9., -2.);
    fine.prepare(w);
    let mut other = fine.clone();
    for tick in 0..1800 {
        fine.orders.helm = fine.steer_to(0.);
        other.orders.helm = other.steer_to(0.);
        let count = &mut 0;
        let mut water = |_: Vec2| {
            *count += 1;
            WaterSample::default()
        };
        fine.step(DT, w, flat);
        if tick % 100 < 95 {
            other.step_coarse(DT, w, &mut water);
            assert_eq!(*count, 6);
        } else {
            other.step(DT, w, &mut water);
            assert_eq!(*count, 14);
        }
    }
    assert!(fine.position.distance(other.position) < 2.);
    assert!((fine.roll() - other.roll()).abs() < 0.02);
    assert!((fine.speed() - other.speed()).abs() < 0.05);
}

#[test]
fn cloned_ships_replay_identical_inputs_in_the_same_build() {
    let mut a = launch(ShipSpec::new(HullClass::Frigate));
    let water = |p: Vec2| WaterSample {
        height: (p.x * 0.1 + p.y * 0.032).sin(),
        ..Default::default()
    };
    let wind = Vec2::new(-11., -8.);
    for _ in 0..140 {
        a.step(DT, wind, water)
    }
    let mut b = a.clone();
    for tick in 0..300 {
        for ship in [&mut a, &mut b] {
            if tick == 90 {
                ship.set_canvas(0.6);
            }
            if tick == 180 {
                ship.trim(0, Some(0.15));
            }
            ship.orders.helm = (tick as f32 * 0.026).sin();
            ship.step(DT, wind, water);
        }
        assert_eq!(a.position, b.position);
        assert_eq!(a.velocity, b.velocity);
        assert_eq!(a.orientation, b.orientation);
        assert_eq!(a.angular_velocity, b.angular_velocity);
    }
}

#[test]
fn real_spectral_seas_move_the_hull_across_a_squall() {
    let mut sea = Ocean::new(SeaState::calm(), 42);
    let mut ship = launch(ShipSpec::new(HullClass::Brig));
    ship.position.y = sea.sample(Vec2::ZERO).height;
    ship.velocity = ship.forward() * 4.;
    ship.prepare(sea.weather(Vec2::ZERO).wind);
    let mut range = |sea: &mut Ocean, ticks: usize| {
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        for _ in 0..ticks {
            sea.advance(DT);
            let wind = sea.weather(ship.position.xz()).wind;
            ship.orders.helm = ship.steer_to(0.);
            ship.step(DT, wind, |p| sample(sea, p));
            let pose = Vec3::new(ship.position.y, ship.roll(), ship.pitch());
            assert!(
                pose.is_finite() && ship.velocity.is_finite() && ship.angular_velocity.is_finite()
            );
            assert!(ship.orientation.is_normalized());
            assert!(ship.velocity.length() < 40.);
            let gap = ship.position.y - sea.sample(ship.position.xz()).height;
            assert!(gap.abs() < 9.);
            max = max.max(pose);
            min = min.min(pose);
        }
        max - min
    };
    let calm = range(&mut sea, 600);
    sea.transition(SeaState::chop(), 3.);
    let chop = range(&mut sea, 1080);
    sea.transition(SeaState::swell(), 3.);
    let swell = range(&mut sea, 1500);
    sea.transition(SeaState::storm(), 5.);
    let storm = range(&mut sea, 2100);
    assert!(calm.x < 0.5 && calm.z < 0.04, "{calm:?}");
    assert!(chop.x > 0.55 && chop.z > 0.035, "{chop:?}");
    assert!(swell.x > 2.5 && swell.z > 0.10, "{swell:?}");
    assert!(
        storm.x > 3.0 && storm.y > 0.25 && storm.z > 0.12,
        "{storm:?}"
    );
}

#[test]
fn immersed_bilge_dissipates_rotation_and_a_dry_hull_coasts() {
    for class in HullClass::ALL {
        for coarse in [false, true] {
            let mut s = launch(ShipSpec::new(class));
            s.set_canvas(0.);
            s.prepare(Vec2::ZERO);
            s.angular_velocity.z = 1.3;
            let mut airborne = s.clone();
            airborne.position.y = 25.;
            for ship in [&mut s, &mut airborne] {
                if coarse {
                    ship.step_coarse(DT, Vec2::ZERO, flat);
                } else {
                    ship.step(DT, Vec2::ZERO, flat);
                }
            }
            assert!(s.angular_velocity.z < 1.3 && s.angular_velocity.z > 1.);
            assert!((airborne.angular_velocity.z - 1.3).abs() < 1e-5);
            // A severe knockdown must still be able to right itself. No
            // flooding or loss of ballast is included in this solver.
            s.orientation = Quat::from_rotation_z(101_f32.to_radians());
            s.velocity = Vec3::ZERO;
            s.angular_velocity = Vec3::ZERO;
            for _ in 0..1800 {
                if coarse {
                    s.step_coarse(DT, Vec2::ZERO, flat);
                } else {
                    s.step(DT, Vec2::ZERO, flat);
                }
            }
            assert!(
                s.roll().abs() < 0.025,
                "{class:?} under coarse={coarse} settled at {:.1}°",
                s.roll().to_degrees()
            );
        }
    }
}

#[test]
fn a_wet_mast_reacts_to_local_water_even_while_the_hull_is_airborne() {
    let tilt = 110_f32.to_radians();
    let spin = Vec3::Z * 0.9;
    let mut initial = launch(ShipSpec::new(HullClass::Cutter));
    initial.orientation = Quat::from_rotation_z(tilt);
    initial.position.y = 4.;
    initial.angular_velocity = spin;
    initial.set_canvas(0.);
    initial.prepare(Vec2::ZERO);
    for coarse in [false, true] {
        let step = |s: &mut Ship, moving| {
            // A body point on the mast has x = -y_local * sin(tilt).
            // Match the water velocity to this point to isolate buoyancy.
            let water = |p: Vec2| WaterSample {
                velocity: if moving {
                    spin.cross(Vec3::new(p.x, -p.x / tilt.tan(), p.y))
                } else {
                    Vec3::ZERO
                },
                ..WaterSample::default()
            };
            if coarse {
                s.step_coarse(DT, Vec2::ZERO, water);
            } else {
                s.step(DT, Vec2::ZERO, water);
            }
        };
        let mut wet = initial.clone();
        let mut free = initial.clone();
        let mut matched = initial.clone();
        let mut unlogged = initial.clone();
        free.position.y = 40.;
        wet.trace_forces(true);
        step(&mut wet, false);
        step(&mut unlogged, false);
        step(&mut free, false);
        step(&mut matched, true);
        let loads = wet.trace().unwrap();
        assert_eq!(loads.waterplane().len(), if coarse { 6 } else { 14 });
        assert!(loads.waterplane().iter().all(|p| p.force == Vec3::ZERO));
        assert!(loads.moment.z < 0.);
        assert!((wet.velocity - loads.net * (DT / wet.spec.mass)).length() < 1e-5);
        assert_eq!(wet.velocity, unlogged.velocity);
        assert_eq!(wet.angular_velocity, unlogged.angular_velocity);
        assert!((free.angular_velocity.z - spin.z).abs() < 1e-5);
        assert!(matched.velocity.y > free.velocity.y);
        assert!((matched.angular_velocity.z - spin.z).abs() < 0.02);
        assert!(wet.angular_velocity.z > 0.);
        assert!(wet.angular_velocity.z + 0.05 < matched.angular_velocity.z);
    }
}

#[test]
fn a_yard_dipping_into_water_loses_wind_pressure_without_reefing() {
    for class in HullClass::ALL {
        let mut ship = launch(ShipSpec::new(class));
        let index = ship
            .spec
            .sails
            .iter()
            .position(|s| s.kind == SailKind::Square)
            .unwrap();
        ship.set_canvas(0.);
        ship.set_sail(index, 1.);
        let wind = Vec2::new(0., -14.);
        let trial = |tilt: f32, height: f32| {
            let mut s = ship.clone();
            s.orientation = Quat::from_rotation_z(tilt.to_radians());
            s.position.y = height;
            s.prepare(wind);
            s.step(DT, wind, flat);
            assert_eq!(s.sails[index].set, 1.);
            assert_eq!(s.sails[index].target, 1.);
            s
        };
        let dry = trial(90., 50.).sail_load(index).unwrap().force.length();
        let half = trial(90., 0.).sail_load(index).unwrap().force.length();
        assert!(dry > 100.);
        assert!((half / dry - 0.5).abs() < 0.01, "{class:?} {half} / {dry}");
        let drenched = trial(180., 0.);
        assert_eq!(drenched.sail_load(index).unwrap().force, Vec3::ZERO);
        assert_eq!(drenched.sail_status(index), SailStatus::Luffing);
    }
}

#[test]
fn large_crossing_crests_can_knock_down_a_ship_without_spinning_it_over() {
    // Rounded initial conditions from two actual fleet approaches. The helm
    // and canvas stay fixed so later steering changes cannot hide a regression.
    for (class, start, position, orientation, velocity, spin, canvas, helm) in [
        (
            HullClass::Brig,
            63.,
            Vec3::new(433.98, -3.39, -628.),
            Quat::from_xyzw(-0.186, 0.017, -0.139, 0.973),
            Vec3::new(-2.64, 1.32, -15.89),
            Vec3::new(-0.043, 0.037, -0.027),
            0.021,
            0.515,
        ),
        (
            HullClass::Cutter,
            143.,
            Vec3::new(-388.03, -6.29, -3463.27),
            Quat::from_xyzw(0.008, 0.011, -0.149, 0.989),
            Vec3::new(-4.01, 4.40, -9.19),
            Vec3::new(0.172, -0.049, 0.032),
            0.216,
            0.193,
        ),
    ] {
        let mut sea = Ocean::new(SeaState::storm(), 42);
        sea.advance(start);
        let mut ship = launch(ShipSpec::new(class));
        ship.position = position;
        ship.orientation = orientation.normalize();
        ship.velocity = velocity;
        ship.angular_velocity = spin;
        ship.set_canvas(canvas);
        ship.orders.helm = helm;
        ship.prepare(sea.weather(ship.position.xz()).wind);
        let mut pair = [ship.clone(), ship];
        let mut peak = [0_f32; 2];
        for _ in 0..720 {
            sea.advance(DT);
            for (i, ship) in pair.iter_mut().enumerate() {
                let wind = sea.weather(ship.position.xz()).wind;
                let water = |p| sample(&sea, p);
                if i == 0 {
                    ship.step(DT, wind, water);
                } else {
                    ship.step_coarse(DT, wind, water);
                }
                peak[i] = peak[i].max(ship.roll().abs().to_degrees());
                assert!(ship.position.is_finite() && ship.angular_velocity.is_finite());
            }
        }
        for angle in peak {
            assert!((32.0..90.0).contains(&angle), "{class:?} rolled {peak:?}°");
        }
    }
}

#[test]
fn wet_canvas_drags_against_the_relative_flow_in_both_directions() {
    for class in HullClass::ALL {
        let mut ship = launch(ShipSpec::new(class));
        let index = ship
            .spec
            .sails
            .iter()
            .position(|s| s.kind == SailKind::Square)
            .unwrap();
        ship.orientation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        ship.set_canvas(0.);
        ship.trace_forces(true);
        for coarse in [false, true] {
            let trial = |set: f32, motion: f32, current: f32| {
                let mut s = ship.clone();
                s.set_sail(index, set);
                s.velocity = Vec3::Z * motion;
                s.prepare(Vec2::ZERO);
                let wave = |_| WaterSample {
                    velocity: Vec3::Z * current,
                    ..WaterSample::default()
                };
                if coarse {
                    s.step_coarse(DT, Vec2::ZERO, wave);
                } else {
                    s.step(DT, Vec2::ZERO, wave);
                }
                s
            };
            let wet = trial(1., 3., 0.);
            let stationary = trial(1., 3., 3.);
            let following = trial(1., 3., 6.);
            let furled = trial(0., 3., 0.);
            let f = wet.trace().unwrap().canvas_water;
            let moment = wet.trace().unwrap().canvas_water_moment;
            assert!(f.z < -500. && moment.y < 0., "{class:?}: {f:?} {moment:?}");
            assert!((following.trace().unwrap().canvas_water + f).length() < 1e-5 * f.length());
            assert_eq!(stationary.trace().unwrap().canvas_water, Vec3::ZERO);
            assert_eq!(furled.trace().unwrap().canvas_water, Vec3::ZERO);
            assert_eq!(furled.submerged_sail_area(), 0.);
            assert!((wet.sail_immersion(index).unwrap() - 0.5).abs() < 0.01);
            assert_eq!(wet.sail_immersion(wet.sails.len()), None);
            let expected = 0.5 * wet.spec.sails[index].area;
            assert!((wet.submerged_sail_area() / expected - 1.).abs() < 0.02);
            let mut raised = wet;
            raised.orientation = Quat::IDENTITY;
            raised.step(DT, Vec2::ZERO, flat);
            assert_eq!(raised.submerged_sail_area(), 0.);
            assert_eq!(raised.trace().unwrap().canvas_water, Vec3::ZERO);
            assert_eq!(raised.trace().unwrap().canvas_water_moment, Vec3::ZERO);
        }
    }
}
