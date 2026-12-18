use glam::{DVec2, Vec3Swizzles};
use passage::{HZ, Launch, Scenario, Simulation};

#[test]
fn fleet_and_weather_stay_put_when_the_origin_moves() {
    let anchor = DVec2::new(17_331_743.25, -9_432_157.75);
    let start = Launch {
        ships: 9,
        ..Launch::new(Scenario::Fleet)
    };
    let mut reference = Simulation::new_at(start, anchor);
    let mut moved = Simulation::new_at(start, anchor);
    for i in 0..10 * HZ {
        if i == 2 * HZ {
            moved.rebase(anchor + DVec2::new(-256., 512.));
        }
        if i == 7 * HZ {
            moved.rebase(anchor);
        }
        reference.step();
        moved.step();
        for (id, (a, b)) in reference.ships().iter().zip(moved.ships()).enumerate() {
            let difference = reference
                .absolute_xz(id)
                .unwrap()
                .distance(moved.absolute_xz(id).unwrap());
            assert!(difference < 0.02, "t={i}, ship={id}, delta={difference}");
            assert!(a.velocity.distance(b.velocity) < 0.02);
            assert!((a.target_canvas() - b.target_canvas()).abs() < 0.02);
        }
    }
}

#[test]
fn passage_crosses_cells_without_a_position_or_motion_jump() {
    let anchor = DVec2::new(9_114_668.8, -11_128_803.3);
    let mut sim = Simulation::new_at(Launch::new(Scenario::Chop), anchor);
    let mut previous = sim.ocean.origin();
    let mut prior = sim.absolute_xz(0).unwrap();
    let mut crossings = 0;
    for _ in 0..300 * HZ {
        sim.step();
        let position = sim.absolute_xz(0).unwrap();
        let local = sim.player().position.xz();
        assert!(local.abs().max_element() <= 1024.);
        assert!(position.distance(prior) < 0.4);
        let from_start = (position - anchor).as_vec2();
        assert!(from_start.distance(local - sim.chart_offset()) < 0.001);
        if previous != sim.ocean.origin() {
            crossings += 1;
            previous = sim.ocean.origin();
        }
        prior = position;
    }
    assert!(crossings >= 2, "only {crossings} crossings");
}
