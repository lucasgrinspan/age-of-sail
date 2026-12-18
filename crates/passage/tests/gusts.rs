//! Travelling gusts supply different inputs across a working rig. Compare
//! forces on identical poses to keep route divergence out of the comparison.
use glam::{DVec2, Vec2, Vec3, Vec3Swizzles};
use passage::{HZ, Launch, RigWind, STEP, Scenario, Ship, Simulation};

fn wind_load(ship: &Ship) -> (Vec3, f32) {
    let mut force = Vec3::ZERO;
    let mut yaw = 0.;
    for i in 0..ship.sails.len() {
        let load = ship.sail_load(i).unwrap();
        force += load.force;
        yaw += load.arm.cross(load.force).y;
    }
    (force, yaw)
}

#[test]
fn gusts_and_inter_ship_shadow_add_at_the_moving_sail_centres() {
    let anchor = DVec2::new(-18_220_400.75, 17_503_122.5);
    let mut sim = Simulation::new_at(Launch::new(Scenario::Lee), anchor);
    sim.set_wind_shadows(true);
    let mut peak = Vec2::ZERO;
    let mut largest = 0f32;
    assert!(sim.rig_wind(2).is_none());
    for tick in 0..20 * HZ {
        if tick == 11 * HZ {
            sim.rebase(anchor + DVec2::new(511.25, -618.875));
        }
        let poses: Vec<_> = sim
            .ships()
            .iter()
            .map(|ship| {
                (0..ship.sails.len())
                    .map(|i| ship.sail_center(i).unwrap().xz())
                    .collect::<Vec<_>>()
            })
            .collect();
        sim.step();
        for (id, centres) in poses.iter().enumerate() {
            let wind = sim.rig_wind(id).unwrap();
            assert!(wind.at(centres.len()).is_none());
            for (i, &p) in centres.iter().enumerate() {
                let ambient = sim.ocean.weather(p).wind;
                let shadow = sim.sail_wind_delta(id, i).unwrap();
                let gust = ambient - (wind.midships - sim.wind_delta(id));
                peak = peak.max(Vec2::new(gust.length(), shadow.length()));
                largest = largest.max(wind.at(i).unwrap().distance(ambient + shadow));
            }
        }
    }
    eprintln!("Maximum 10 m wind error {largest:.8} m/s, gust and shadow amplitudes {peak:?}");
    assert!(largest < 1e-5 && peak.x > 0.03 && peak.y > 1.);
}

#[test]
fn a_uniform_breeze_has_no_spatial_correction() {
    let mut plan = Launch::new(Scenario::Chop).plan();
    plan.weather.gustiness = 0.;
    let mut sim = Simulation::from_plan(plan);
    for _ in 0..HZ {
        let mut uniform = sim.player().clone();
        sim.step();
        let wind = sim.rig_wind(0).unwrap();
        assert!(wind.offsets.iter().all(|&v| v == Vec2::ZERO));
        uniform.orders = sim.player().orders;
        uniform.step(STEP, wind.midships, |p| sim.sample_water(0, p));
        assert_eq!(uniform.velocity, sim.player().velocity);
        assert_eq!(uniform.orientation, sim.player().orientation);
    }
}

#[test]
fn gusts_act_on_rig_balance_at_the_same_helm_and_attitude() {
    for scene in [
        Scenario::Chop,
        Scenario::Swell,
        Scenario::Squall,
        Scenario::Storm,
    ] {
        let mut sim = Simulation::new(Launch::new(scene));
        let mut air = RigWind::default();
        let mut peak = 0f32;
        let mut f = Vec2::ZERO;
        let mut m = Vec2::ZERO;
        for _ in 0..90 * HZ {
            let mut uniform = sim.player().clone();
            let origin = sim.ocean.origin();
            sim.step();
            let shift = (origin - sim.ocean.origin()).as_vec2();
            uniform.position += Vec3::new(shift.x, 0., shift.y);
            uniform.orders = sim.player().orders;
            air.sample(&sim.ocean, &uniform);
            let actual = sim.rig_wind(0).unwrap();
            for (i, offset) in air.offsets.iter().enumerate() {
                peak = peak.max(offset.length());
                assert!(actual.offsets[i].distance(*offset) < 0.0001);
            }
            uniform.step(STEP, air.midships, |p| sim.sample_water(0, p));
            let (a, ma) = wind_load(sim.player());
            let (b, mb) = wind_load(&uniform);
            f += Vec2::new(a.distance_squared(b), b.length_squared());
            m += Vec2::new((ma - mb).powi(2), mb * mb);
        }
        let force = (f.x / f.y).sqrt();
        let yaw = (m.x / m.y).sqrt();
        eprintln!(
            "{scene:?} peak difference from midships {peak:.3} m/s, relative RMS change in total sail force {:.2}% and yaw moment {:.2}%",
            force * 100.,
            yaw * 100.
        );
        assert!((0.002..0.12).contains(&force));
        assert!((0.015..0.3).contains(&yaw));
        if scene == Scenario::Storm {
            assert!(peak > 2.);
        }
    }
}
