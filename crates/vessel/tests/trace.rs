use glam::{Vec2, Vec3};
use vessel::{HullClass, Ship, ShipSpec, WaterSample};
#[test]
fn logged_loads_reproduce_the_motion_and_do_not_change_it() {
    let mut a = Ship::new(ShipSpec::new(HullClass::Brig).into(), Vec3::ZERO, 0.);
    let mut b = a.clone();
    let wind = Vec2::new(11., -4.);
    a.trace_forces(true);
    assert!(a.trace().unwrap().waterplane().is_empty());
    let v = |s: &Ship| {
        s.velocity
            + s.angular_velocity
                .cross(s.orientation * s.spec.center_of_mass())
    };
    for i in 0..600 {
        let dt = 1. / 60.;
        let velocity = v(&a);
        let water = |_: Vec2| WaterSample::default();
        for s in [&mut a, &mut b] {
            s.orders.helm = if i > 300 { 1. } else { 0. };
            s.step(dt, wind, water);
        }
        let trace = a.trace().unwrap();
        let predicted = velocity + trace.net * (dt / a.spec.displacement());
        assert!(predicted.distance(v(&a)) < 0.0001);
        assert_eq!(trace.waterplane().len(), 14);
        assert_eq!(a.position, b.position);
        assert_eq!(a.orientation, b.orientation);
        assert_eq!(a.velocity, b.velocity);
        assert!(b.trace().is_none());
    }
    assert!(a.trace().unwrap().rudder.force.length() > 100.);
    assert!(a.sail_load(0).unwrap().force.length() > 100.);
    a.step_coarse(1. / 60., wind, |_| WaterSample::default());
    assert_eq!(a.trace().unwrap().waterplane().len(), 6);
    a.trace_forces(false);
    assert!(a.trace().is_none());
}
