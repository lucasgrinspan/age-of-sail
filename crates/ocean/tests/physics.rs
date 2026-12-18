use glam::{DVec2, Vec2, Vec3, Vec3Swizzles};
use ocean::{Ocean, SeaState, Swell, Tide};

fn still() -> SeaState {
    SeaState {
        wind: Vec2::ZERO,
        swell: [Swell::NONE; 2],
        current: Vec2::ZERO,
        tide: Tide::NONE,
        ..SeaState::calm()
    }
}

fn points() -> impl Iterator<Item = Vec2> {
    (0..4096).map(|i| Vec2::new((i % 64) as f32 - 32.0, (i / 64) as f32 - 32.0) * 19.37)
}

fn significant_height(ocean: &Ocean) -> f32 {
    let tide = ocean.weather(Vec2::ZERO).tide;
    let variance = points()
        .map(|p| (ocean.sample(p).height - tide).powi(2))
        .sum::<f32>()
        / 4096.0;
    4.0 * variance.sqrt()
}

#[test]
fn preset_energy_and_positive_normals() {
    for (state, bounds) in [
        (SeaState::calm(), 0.03..0.062),
        (SeaState::chop(), 1.1..1.7),
        (SeaState::swell(), 5.4..7.9),
        (SeaState::storm(), 9.5..14.0),
    ] {
        let mut ocean = Ocean::new(state, 42);
        ocean.advance(21.47);
        let hs = significant_height(&ocean);
        println!("Wind {:.1} m/s, Hs {hs:.3} m", state.wind.length());
        assert!(bounds.contains(&hs), "Hs {hs:.2} outside {bounds:?}");
        for p in points() {
            let s = ocean.sample(p);
            assert!(s.normal.y > 0.0 && s.normal.is_normalized());
            assert!(s.velocity.is_finite() && s.height.is_finite());
        }
    }
}

#[test]
fn local_wind_waves_respond_to_fetch_speed_and_shelter() {
    let height = |wind, fetch, exposure| {
        let state = SeaState {
            wind: Vec2::new(wind, 0.0),
            fetch,
            exposure,
            ..still()
        };
        significant_height(&Ocean::new(state, 42))
    };
    assert_eq!(height(11.0, 0.0, 1.0), 0.0);
    assert_eq!(height(11.0, 15_000.0, 0.0), 0.0);
    let open = height(11.0, 15_000.0, 1.0);
    assert!(open > 1.5 * height(11.0, 2_500.0, 1.0));
    assert!(open > 1.5 * height(6.0, 15_000.0, 1.0));
    assert!((height(11.0, 15_000.0, 0.5) / open - 0.5).abs() < 0.02);
}

#[test]
fn gusts_are_local_advected_and_seeded() {
    let state = SeaState::storm();
    let mut ocean = Ocean::new(state, 42);
    let origin = Vec2::new(-30.0, -10.0);
    let air = ocean.weather(origin);
    assert_eq!(air.wind, ocean.weather(origin).wind);
    assert!(
        air.wind
            .distance(ocean.weather(origin + Vec2::X * 0.1).wind)
            < 0.05
    );
    assert_ne!(air.wind, Ocean::new(state, 19).weather(origin).wind);
    ocean.advance(2.0);
    let moved = origin + ocean.wind_drift().as_vec2();
    // Rain follows the larger advected field. The finer wind eddies
    // advance at a different speed.
    assert!((air.rain - ocean.weather(moved).rain).abs() < 1.0e-5);
    assert!(air.wind.distance(ocean.weather(origin).wind) > 0.2);
    assert!(air.wind.distance(ocean.weather(moved).wind) < 1.5);
}

#[test]
fn harmonic_tide_reverses_and_integrates_to_zero() {
    let state = SeaState {
        tide: Tide {
            amplitude: 1.5,
            period: 40.0,
            phase: 0.0,
            flood: Vec2::new(-1.0, 0.2),
        },
        ..still()
    };
    let mut ocean = Ocean::new(state, 42);
    let s = ocean.sample(Vec2::ZERO);
    assert_eq!(s.height, 0.0);
    assert_eq!(s.normal, Vec3::Y);
    assert!(s.velocity.y > 0.0);
    assert_eq!(s.velocity.xz(), state.tide.flood);
    ocean.advance(10.0);
    let high = ocean.sample(Vec2::new(-5.0, -0.3));
    assert_eq!(high.height, 1.5);
    assert!(high.velocity.length() < 1.0e-5);
    ocean.advance(10.0);
    let ebb = ocean.weather(Vec2::ZERO);
    assert_eq!(ebb.current, -state.tide.flood);
    ocean.advance(20.0 + 40.0 * 1000.0);
    assert!(ocean.drift().distance(DVec2::ZERO) < 1.0e-9);
}

#[test]
fn uniform_current_transports_crests_and_particles_together() {
    let current = Vec2::new(-2.8, 0.92);
    let mut state = SeaState::swell();
    state.current = Vec2::ZERO;
    let mut a = Ocean::new(state, 1);
    state.current = current;
    let mut b = Ocean::new(state, 1);
    let elapsed = 33.875;
    a.advance(elapsed);
    b.advance(elapsed);
    let added = Vec3::new(current.x, 0.0, current.y);
    for p in points().step_by(13) {
        let s = a.sample(p);
        let t = b.sample(p + current * elapsed);
        assert!((s.height - t.height).abs() < 1.0e-4);
        assert!(s.normal.distance(t.normal) < 1.0e-4);
        assert!((s.velocity + added).distance(t.velocity) < 1.0e-4);
    }
}

#[test]
fn travelling_swell_has_downwave_surface_orbits_without_wind() {
    let state = SeaState {
        swell: [
            Swell::new(2.0, 7.5, std::f32::consts::FRAC_PI_2),
            Swell::NONE,
        ],
        ..still()
    };
    let ocean = Ocean::new(state, 17);
    let covariance = points()
        .map(|p| {
            let s = ocean.sample(p);
            s.height * s.velocity.xz()
        })
        .sum::<Vec2>()
        / 4096.0;
    assert!(covariance.x > 0.10);
    assert!(covariance.y.abs() < 0.20 * covariance.x);
    assert_eq!(ocean.weather(Vec2::ZERO).wind, Vec2::ZERO);
}

#[test]
fn velocities_and_normals_are_derivatives_of_the_same_surface() {
    let mut ocean = Ocean::new(SeaState::chop(), 9001);
    ocean.advance(3.91);
    let samples = points()
        .step_by(7)
        .map(|p| {
            let s = ocean.sample(p);
            let slope = -s.normal.xz() / s.normal.y;
            let numerical = |axis: Vec2| {
                (ocean.sample(p + 0.02 * axis).height - ocean.sample(p - 0.02 * axis).height) / 0.04
            };
            let error = slope.distance(Vec2::new(numerical(Vec2::X), numerical(Vec2::Y)));
            (p, s, error)
        })
        .collect::<Vec<_>>();
    let dt = 0.01;
    ocean.advance(dt);
    let mut slope_error = 0.0;
    let mut velocity_error = 0.0;
    for (p, s, e) in &samples {
        let next_height = ocean.sample(*p + dt * s.velocity.xz()).height;
        velocity_error += ((next_height - s.height) / dt - s.velocity.y).powi(2);
        slope_error += e * e;
    }
    let rms = |sum: f32| (sum / samples.len() as f32).sqrt();
    assert!(rms(slope_error) < 0.01, "slope RMSE {}", rms(slope_error));
    assert!(
        rms(velocity_error) < 0.025,
        "particle RMSE {}",
        rms(velocity_error)
    );
}

#[test]
fn changing_weather_preserves_wave_memory_and_phase() {
    let mut ocean = Ocean::new(SeaState::storm(), 36);
    ocean.advance(9.74);
    let p = Vec2::new(12.44, -13.5);
    let before = ocean.sample(p);
    let wind = ocean.weather(p).wind;
    ocean.transition(still(), 10.0);
    assert!((before.height - ocean.sample(p).height).abs() < 0.001);
    assert_eq!(wind, ocean.weather(p).wind);
    ocean.advance(10.0);
    assert_eq!(ocean.weather(p).wind, Vec2::ZERO);
    assert!(significant_height(&ocean) > 2.7);
    ocean.advance(8.0);
    assert!(significant_height(&ocean) < 1.0e-4);

    ocean.transition(SeaState::chop(), 15.0);
    ocean.advance(8.2);
    let before = ocean.sample(p);
    let wind = ocean.weather(p).wind;
    ocean.transition(SeaState::swell(), 6.0);
    assert!((before.height - ocean.sample(p).height).abs() < 0.001);
    assert!(wind.distance(ocean.weather(p).wind) < 1.0e-5);
}

#[test]
fn large_origins_retain_sub_metre_wave_and_gust_structure() {
    let mut ocean = Ocean::new(SeaState::storm(), 42);
    assert_eq!(ocean.origin(), DVec2::ZERO);
    ocean.advance(86_412.375);
    let p = Vec2::new(0.25, -0.375);
    let reference = ocean.sample(p);
    let local_air = ocean.weather(p);
    // An exact common period of the two hull bands. Gusts have a separate,
    // non-periodic spatial hash and must still be evaluated in world space.
    let period = f64::from(ocean::LENGTHS[0]) * f64::from(ocean::LENGTHS[1]);
    let origin = DVec2::new(173.0, -129.0) * period + p.as_dvec2();
    ocean.set_origin(origin);
    let remote = ocean.sample(Vec2::ZERO);
    let air = ocean.weather(Vec2::ZERO);
    assert!((reference.height - remote.height).abs() < 0.0001);
    assert!(reference.normal.distance(remote.normal) < 0.0001);
    assert!(reference.velocity.distance(remote.velocity) < 0.0001);
    assert!(air.wind.distance(local_air.wind) > 0.2);
    assert!(air.wind.distance(ocean.weather(p).wind) > 0.001);
    assert!((remote.height - ocean.sample(p).height).abs() > 0.001);
    ocean.set_origin(origin - p.as_dvec2());
    assert_eq!(air.wind, ocean.weather(p).wind);
    assert_eq!(air.rain, ocean.weather(p).rain);
}

#[test]
fn rebasing_mid_front_preserves_hull_weather_and_residual_swell() {
    let mut fixed = Ocean::new(SeaState::storm(), 36);
    let mut moving = Ocean::new(SeaState::storm(), 36);
    let anchor = DVec2::new(-19_731_886.031_25, 34_891_973.875);
    fixed.set_origin(anchor);
    moving.set_origin(anchor);
    fixed.advance(86_911.75);
    moving.advance(86_911.75);
    let mut worst = Vec3::ZERO;
    let mut count = 0;
    for (target, duration, ticks) in [
        (SeaState::calm(), 3.0, 27),
        (SeaState::swell(), 1.5, 36),
        (still(), 4.0, 128),
    ] {
        fixed.transition(target, duration);
        moving.transition(target, duration);
        for i in 0..ticks {
            let shift = Vec2::new(19.625 * i as f32 - 731.5, 521.25 - i as f32 * 16.125);
            let origin = anchor + shift.as_dvec2();
            // Exercise both an immediate query and a change held until the
            // next tick, including a 512 s GPU epoch boundary.
            if i % 2 == 0 {
                moving.set_origin(origin);
            }
            fixed.advance(1.0 / 32.0);
            moving.advance(1.0 / 32.0);
            if i % 2 == 1 {
                moving.set_origin(origin);
            }
            assert_eq!(moving.origin(), origin);
            assert_eq!(fixed.time(), moving.time());
            assert_eq!(fixed.drift(), moving.drift());
            assert_eq!(fixed.wind_drift(), moving.wind_drift());
            for j in 0..96 {
                let p = Vec2::new((j % 12) as f32 - 6., (j / 12) as f32 - 4.) * 23.875;
                let a = fixed.sample(p);
                let b = moving.sample(p - shift);
                worst = worst.max(Vec3::new(
                    (a.height - b.height).abs(),
                    a.normal.distance(b.normal),
                    a.velocity.distance(b.velocity),
                ));
                let c = fixed.weather(p);
                let d = moving.weather(p - shift);
                assert_eq!(c.wind, d.wind);
                assert_eq!(c.rain, d.rain);
                assert_eq!(c.tide, d.tide);
                assert_eq!(c.current, d.current);
                count += 1;
            }
        }
    }
    println!("{count} rebased probes, max height / normal / velocity error {worst:?}");
    assert!(worst.max_element() < 0.001);
    assert_eq!(moving.weather(Vec2::ZERO).wind, Vec2::ZERO);
    assert!(significant_height(&moving) > 1.0);
    // No cumulative loss after arbitrary changes of frame.
    moving.set_origin(fixed.origin());
    for p in points().step_by(53) {
        assert_eq!(fixed.sample(p).height, moving.sample(p).height);
        assert_eq!(fixed.sample(p).velocity, moving.sample(p).velocity);
    }
}

#[test]
fn skipped_ticks_and_negative_grid_boundaries() {
    let mut a = Ocean::new(SeaState::swell(), 13);
    let mut b = Ocean::new(SeaState::swell(), 13);
    for _ in 0..128 {
        a.advance(0.03125);
    }
    b.advance(4.0);
    for p in [Vec2::ZERO, Vec2::splat(-1.0), Vec2::new(-0.25, 2.2)] {
        let sa = a.sample(p);
        let sb = b.sample(p);
        assert_eq!(sa.height, sb.height);
        assert_eq!(sa.velocity, sb.velocity);
        assert_eq!(a.weather(p).wind, b.weather(p).wind);
    }
}

#[test]
#[ignore = "timing test, use --release -- --ignored --nocapture"]
fn time_fleet_probes() {
    use std::hint::black_box;
    use std::time::Instant;
    let mut ocean = Ocean::new(SeaState::storm(), 42);
    let mut updates = Vec::new();
    let mut probes = Vec::new();
    for _ in 0..360 {
        let begin = Instant::now();
        ocean.advance(1.0 / 60.0);
        let start = Instant::now();
        for p in points() {
            black_box(ocean.sample(p));
        }
        updates.push((start - begin).as_secs_f64());
        probes.push(start.elapsed().as_secs_f64());
    }
    for (label, mut measurements) in [("update", updates), ("4096 probes", probes)] {
        measurements.sort_by(f64::total_cmp);
        let n = measurements.len();
        let mean = measurements.iter().sum::<f64>() * 1000.0 / n as f64;
        let p50 = measurements[n / 2] * 1000.0;
        let p99 = measurements[n * 99 / 100] * 1000.0;
        println!("{label}: mean {mean:.4}ms, p50 {p50:.4}ms, p99 {p99:.4}ms");
    }
}

#[test]
fn short_and_interrupted_fronts_do_not_anticipate_future_energy() {
    let mut ocean = Ocean::new(still(), 77);
    ocean.advance(0.113);
    let p = Vec2::new(-2.0, 3.1);
    for duration in [0.013, 0.025, 0.083, 0.19, 0.8, 5.0] {
        let s = ocean.sample(p);
        ocean.transition(SeaState::storm(), duration);
        let at_start = ocean.sample(p);
        assert!(
            (s.height - at_start.height).abs() < 0.002,
            "before {duration}s front: height changed from {} to {}",
            s.height,
            at_start.height
        );
        ocean.advance(duration * 0.63);
        let middle = ocean.sample(p);
        ocean.transition(still(), duration);
        assert!((ocean.sample(p).height - middle.height).abs() < 0.002);
        ocean.advance(duration * 1.76);
        assert!(ocean.sample(p).height.abs() < 0.001);
    }
}

#[test]
fn interrupted_tidal_transitions_integrate_like_fixed_ticks() {
    let tide = |period, phase, flood| SeaState {
        tide: Tide {
            period,
            phase,
            flood,
            amplitude: 1.4,
        },
        ..still()
    };
    let initial = tide(40.0, 0.23, Vec2::new(1.2, -0.5));
    let mut a = Ocean::new(initial, 11);
    let mut b = Ocean::new(initial, 11);
    for (target, duration, ticks) in [
        (tide(12.0, 0.79, Vec2::new(-1.1, 0.3)), 9.0, 85),
        (SeaState::chop(), 11.25, 112),
        (SeaState::storm(), 0.42, 50),
        (SeaState::calm(), 13.8, 459),
    ] {
        a.transition(target, duration);
        b.transition(target, duration);
        a.advance(ticks as f32 / 32.0);
        for _ in 0..ticks {
            b.advance(1.0 / 32.0);
        }
        assert!(
            a.drift().distance(b.drift()) < 0.000_01,
            "water drift differs by {:.5} metres",
            a.drift().distance(b.drift())
        );
        assert!(
            a.wind_drift().distance(b.wind_drift()) < 0.000_01,
            "air drift differs by {:.5} metres",
            a.wind_drift().distance(b.wind_drift())
        );
        let p = Vec2::new(21.0, -46.0);
        assert!(a.weather(p).wind.distance(b.weather(p).wind) < 0.000_1);
        assert!((a.sample(p).height - b.sample(p).height).abs() < 0.000_1);
    }
}

#[test]
#[ignore = "timing test, use --release -- --ignored --nocapture"]
fn time_weather_changes() {
    use std::hint::black_box;
    use std::time::Instant;
    let start = Instant::now();
    for seed in 0..32 {
        black_box(Ocean::new(SeaState::storm(), seed));
    }
    println!(
        "Ocean::new average {:.3}ms",
        start.elapsed().as_secs_f64() * 1000.0 / 32.0
    );
    let mut ocean = Ocean::new(SeaState::chop(), 17);
    let start = Instant::now();
    for i in 0..32 {
        let target = if i % 2 == 0 {
            SeaState::storm()
        } else {
            SeaState::swell()
        };
        ocean.transition(target, 15.0);
        ocean.advance(1.0 / 60.0);
    }
    println!(
        "Ocean::transition average {:.3}ms",
        start.elapsed().as_secs_f64() * 1000.0 / 32.0
    );
}
