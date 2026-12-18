//! A ship that takes green water must keep the mass budget and actually
//! feel it. Compare the same weather, orders and initial state side by side.
use passage::{HZ, HullClass, Launch, STEP, Scenario, Simulation};

#[test]
fn boarding_is_conservative_and_loads_the_hull() {
    for (hull, seed, event, min) in [
        (HullClass::Brig, 42, 30, 2.5),
        (HullClass::Frigate, 7, 37, 12.),
    ] {
        let mut launch = Launch::new(Scenario::Storm);
        launch.hull = hull;
        launch.seed = seed;
        let mut wet = Simulation::new(launch);
        let mut control = Simulation::new(launch);
        assert!(!wet.set_deck_water(1, true));
        assert!(wet.set_deck_water(0, true));
        let mut total = 0_f64;
        let mut boarded = false;
        let mut peak = 0_f32;
        let mut error = 0_f64;
        let mut angle = 0_f32;
        let mut velocity = 0_f32;
        let mut out = 0_f64;
        for _ in 0..(event + 4) * HZ {
            wet.step();
            control.step();
            let s = wet.player();
            let deck = s.deck_water().unwrap();
            total += f64::from((deck.inflow() - deck.outflow()) * STEP);
            out += f64::from(deck.outflow() * STEP);
            error = error.max((f64::from(deck.volume()) - total).abs());
            boarded |= deck.inflow() > 0.;
            if !boarded {
                assert_eq!(s.position, control.player().position);
                assert_eq!(s.orientation, control.player().orientation);
                assert_eq!(s.velocity, control.player().velocity);
            }
            if wet.tick >= (event - 1) * HZ {
                peak = peak.max(deck.volume());
                angle = angle.max(
                    s.angular_velocity
                        .distance(control.player().angular_velocity),
                );
                velocity = velocity.max(s.velocity.distance(control.player().velocity));
                assert!(deck.cells().iter().all(|c| {
                    c.depth >= 0.
                        && c.depth.is_finite()
                        && c.velocity.is_finite()
                        && c.foam.is_finite()
                }));
            }
        }
        eprintln!(
            "{hull:?}, seed {seed}: peak {peak:.3} m³, out {out:.3} m³, max balance error {error:.7} m³, Δv {velocity:.4} m/s, Δω {:.4}°/s",
            angle.to_degrees()
        );
        assert!(peak > min && peak < min * 4.);
        assert!(out > f64::from(peak) * 0.1);
        assert!(error < 0.003);
        assert!(angle > 0.0001 && velocity > 0.003);
        assert!(wet.set_deck_water(0, false));
        assert!(wet.player().deck_water().is_none());
    }
}
