use glam::{DVec2, Vec2, Vec3, Vec3Swizzles};
use passage::{HZ, Launch, Scenario, Simulation, wakes::Footprint};

fn slope(normal: Vec3) -> Vec2 {
    -normal.xz() / normal.y
}

#[test]
fn opt_in_does_not_change_solo_dynamics() {
    let launch = Launch::new(Scenario::Swell);
    let mut a = Simulation::new(launch);
    let mut b = Simulation::new(launch);
    assert!(!a.wakes_enabled());
    b.set_wakes(true);
    assert!(b.wakes_enabled());
    for _ in 0..HZ {
        a.step();
        b.step();
        assert_eq!(a.player().position, b.player().position);
        assert_eq!(a.player().orientation, b.player().orientation);
        let p = b.player().position.xz();
        let q = b.wake_sample(0, p);
        assert_eq!(q.height, 0.);
        assert_eq!(q.velocity, Vec3::ZERO);
        assert_eq!(q.normal, Vec3::Y);
        let water = b.sample_water(0, p);
        assert_eq!(water.velocity, b.ocean.sample(p).velocity);
        assert_eq!(water.height, b.ocean.sample(p).height);
    }
}

#[test]
fn each_hull_excludes_only_its_own_wave() {
    let mut sim = Simulation::new(Launch::new(Scenario::Crossing));
    sim.set_wakes(true);
    for _ in 0..14 * HZ {
        sim.step();
    }
    let p = sim.player().position.xz();
    let cutter = sim.wake_sample(1, p);
    let brig = sim.wake_sample(0, p);
    let both = sim.wake_sample(usize::MAX, p);
    assert!(cutter.height.abs() > 0.03);
    assert!(brig.height.abs() > 0.005);
    assert!((both.height - cutter.height - brig.height).abs() < 1e-6);
    assert!(both.velocity.distance(cutter.velocity + brig.velocity) < 1e-6);
    assert!(slope(both.normal).distance(slope(cutter.normal) + slope(brig.normal)) < 1e-6);
    let ambient = sim.ocean.sample(p);
    let combined = sim.sample_water(0, p);
    assert!((combined.height - ambient.height - brig.height).abs() < 1e-6);
    assert!(combined.velocity.distance(ambient.velocity + brig.velocity) < 1e-6);
    assert!(slope(combined.normal).distance(slope(ambient.normal) + slope(brig.normal)) < 1e-6);
    sim.set_wakes(true);
    assert_eq!(sim.wake_sample(0, p).height, brig.height);
    sim.set_wakes(false);
    assert_eq!(sim.wake_sample(0, p).height, 0.);
    assert_eq!(sim.sample_water(0, p).velocity, ambient.velocity);
    sim.set_wakes(true);
    assert_eq!(sim.wake_sample(0, p).height, 0.);
}

#[test]
fn cutter_responds_to_the_brig_without_a_scripted_impulse() {
    let launch = Launch::new(Scenario::Crossing);
    let mut coupled = Simulation::new(launch);
    let mut control = Simulation::new(launch);
    coupled.set_wakes(true);
    let mut peak = Vec3::ZERO;
    let mut early = 0_f32;
    let mut largest_step = 0_f32;
    let mut prev = 0.;
    for _ in 0..20 * HZ {
        coupled.step();
        control.step();
        let a = coupled.player();
        let b = control.player();
        let delta = Vec3::new(
            a.position.y - b.position.y,
            (a.roll() - b.roll()).to_degrees(),
            (a.pitch() - b.pitch()).to_degrees(),
        )
        .abs();
        if coupled.tick < 6 * HZ {
            early = early.max(delta.x);
        }
        peak = peak.max(delta);
        let incident = coupled.wake_sample(0, a.position.xz());
        largest_step = largest_step.max((incident.height - prev).abs());
        prev = incident.height;
    }
    println!(
        "Crossing max Δheave/roll/pitch {peak:?}, early Δheave {early:.5}, largest wake step {largest_step:.5}"
    );
    assert!(early < 0.01 && largest_step < 0.05);
    assert!((0.09..0.4).contains(&peak.x));
    assert!(peak.y > 0.4 && peak.z > 0.5);
}

#[test]
fn chart_shifts_preserve_the_water_frame_during_the_crossing() {
    let anchor = DVec2::new(17_236_473.375, -31_904_223.125);
    let mut worst = Vec3::ZERO;
    for seed in [7, 42, 138] {
        let launch = Launch {
            seed,
            ..Launch::new(Scenario::Crossing)
        };
        let mut fixed = Simulation::new_at(launch, anchor);
        let mut moving = Simulation::new_at(launch, anchor);
        fixed.set_wakes(true);
        moving.set_wakes(true);
        for tick in 0..20 * HZ {
            fixed.step();
            moving.step();
            let p = moving.player().position.xz();
            let wave = moving.wake_sample(0, p);
            if tick % 173 == 117 {
                let next =
                    anchor + DVec2::new((tick % 211) as f64 - 93.125, (tick % 157) as f64 - 81.625);
                let delta = moving.rebase(next);
                let check = moving.wake_sample(0, p + delta);
                assert!((wave.height - check.height).abs() < 0.0001);
                assert!(wave.velocity.distance(check.velocity) < 0.0001);
                assert!(wave.normal.distance(check.normal) < 0.0001);
            }
            let reference = fixed.wake_sample(0, fixed.player().position.xz());
            let diff = Vec3::new(
                (wave.height - reference.height).abs(),
                wave.velocity.distance(reference.velocity),
                moving
                    .absolute_xz(0)
                    .unwrap()
                    .distance(fixed.absolute_xz(0).unwrap()) as f32,
            );
            worst = worst.max(diff);
        }
    }
    println!("Worst rebase difference (height/velocity/ship position) {worst:?}");
    assert!(worst.x < 0.003 && worst.y < 0.012 && worst.z < 0.005);
}

#[test]
fn waterline_lifts_clear_and_wets_unevenly() {
    let sim = Simulation::new(Launch::new(Scenario::Crossing));
    let s = &sim.ships()[1];
    let raised = Footprint::new(s, s.position + Vec3::Y * 12., s.orientation, &sim.ocean);
    assert_eq!(raised.pressure_at(raised.center), 0.);
    let mut wet = Footprint::uniform(s, s.position, s.orientation);
    let offset = wet.forward.perp() * wet.beam * 0.4;
    let start = wet.pressure_at(wet.center + offset);
    assert!(start > 0.);
    wet.wet.w = 0.;
    assert_eq!(wet.pressure_at(wet.center + offset), 0.);
    assert!((start - wet.pressure_at(wet.center - offset)).abs() < 1e-5);
}

#[test]
fn worker_count_does_not_change_superposition_or_trajectories() {
    let run = |workers| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .unwrap()
            .install(|| {
                let mut sim = Simulation::new(Launch {
                    ships: 48,
                    ..Launch::new(Scenario::Fleet)
                });
                sim.set_wakes(true);
                for _ in 0..90 {
                    sim.step();
                }
                sim
            })
    };
    let serial = run(1);
    let parallel = run(4);
    for (id, (a, b)) in serial.ships().iter().zip(parallel.ships()).enumerate() {
        assert_eq!(a.position, b.position);
        assert_eq!(a.orientation, b.orientation);
        assert_eq!(a.water_velocity, b.water_velocity);
        let p = a.position.xz();
        assert_eq!(
            serial.wake_sample(id, p).height,
            parallel.wake_sample(id, p).height
        );
    }
}
