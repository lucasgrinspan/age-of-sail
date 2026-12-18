//! Endurance and trim tests for the two most energetic playable seas.
//! Run with cargo test --release -p passage --test extremes -- --ignored --nocapture
use glam::{Vec2, Vec3};
use passage::{HZ, HullClass, Launch, Order, Outfit, Scenario, Simulation};
use rayon::prelude::*;

const SEEDS: [u64; 4] = [42, 7, 99, 2169];

#[test]
fn trial_seas_have_distinct_energy() {
    for (trial, low, high) in [
        (Scenario::Calm, 0.02, 0.1),
        (Scenario::Chop, 0.9, 2.),
        (Scenario::Swell, 7., 12.),
        (Scenario::Storm, 9., 15.),
    ] {
        let mut ocean = passage::Ocean::new(trial.water(), 42);
        ocean.advance(21.47);
        let mut sum = 0.;
        let mut squares = 0.;
        let count = 16_384;
        for i in 0..count {
            let p = Vec2::new((i % 128) as f32 * 12.43, (i / 128) as f32 * 11.73);
            let height = f64::from(ocean.sample(p).height);
            sum += height;
            squares += height * height;
        }
        let n = f64::from(count);
        let h = 4. * (squares / n - (sum / n).powi(2)).sqrt();
        eprintln!("{trial:?}: Hs={h:.3} m");
        assert!((low..high).contains(&h), "{trial:?} measured Hs={h:.2}");
    }
}

#[test]
#[ignore = "96 independent five-minute trials of extreme manoeuvres and rig changes"]
fn gale_and_ocean_swell_under_helm() {
    const SECONDS: u64 = 300;
    for scenario in [Scenario::Swell, Scenario::Storm] {
        for hull in HullClass::ALL {
            let results = (0..SEEDS.len() * Outfit::ALL.len())
                .into_par_iter()
                .map(|i| {
                    let launch = Launch {
                        hull,
                        scenario,
                        seed: SEEDS[i % SEEDS.len()],
                        outfit: Outfit::ALL[i / SEEDS.len()],
                        ships: 1,
                    };
                    let mut sim = Simulation::new(launch);
                    let mut extremes = [0f32; 6];
                    for t in 0..HZ * SECONDS {
                        if t.is_multiple_of(HZ) {
                            // Every minute, heavy helm and sail changes at different angles.
                            let sign = if ((t / (60 * HZ)) + i as u64).is_multiple_of(2) {
                                1.
                            } else {
                                -1.
                            };
                            let o = match (t / HZ) % 60 {
                                0 => Some(Order::Canvas(1.)),
                                7 => Some(Order::Helm(sign)),
                                15 => Some(Order::Trim(0, Some(-sign))),
                                20 => Some(Order::Helm(-sign)),
                                31 => Some(Order::Canvas(0.)),
                                34 => Some(Order::Course(0.)),
                                39 => Some(Order::AutoTrim),
                                42 => Some(Order::Canvas(0.35)),
                                _ => None,
                            };
                            if let Some(order) = o {
                                sim.issue(0, order).unwrap();
                            }
                        }
                        sim.step();
                        let s = sim.player();
                        assert!(
                            s.position.is_finite()
                                && s.orientation.is_normalized()
                                && s.angular_velocity.is_finite()
                                && s.velocity.is_finite(),
                            "{launch:?} at {t}"
                        );
                        assert!(
                            (s.orientation * Vec3::Y).y > 0.,
                            "inverted {launch:?} at {t}"
                        );
                        let horizontal = s.forward().with_y(0.).normalize_or_zero();
                        let measures = [
                            s.velocity.dot(horizontal),
                            s.velocity.dot(horizontal.cross(Vec3::Y)),
                            s.velocity.y,
                            s.roll().to_degrees(),
                            s.pitch().to_degrees(),
                            s.heading_rate().to_degrees(),
                        ];
                        for (max, v) in extremes.iter_mut().zip(measures) {
                            *max = max.max(v.abs());
                        }
                    }
                    extremes
                })
                .collect::<Vec<_>>();
            let mut max = [0f32; 6];
            for passage in results {
                for (high, x) in max.iter_mut().zip(passage) {
                    *high = high.max(x);
                }
            }
            eprintln!(
                "{scenario:?} {hull:?} | peaks surge/sway/heave (m/s), roll/pitch (deg), yaw (deg/s) {max:.2?}"
            );
            assert!(max.iter().all(|x| x.is_finite() && *x > 0.1));
        }
    }
}
