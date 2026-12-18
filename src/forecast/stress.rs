//! Endurance coverage for the actual F3 controls. In each batch the
//! voyages share the same clock and weather but do not contact one another.
//! This is much cheaper than regenerating identical seas for every course.
use super::Forecast;
use passage::{HZ, HullClass, Launch, Outfit, STEP, Scenario, Ship, Simulation};
use rayon::prelude::*;

const SEEDS: [u64; 8] = [7, 42, 83, 99, 123, 456, 789, 2169];

#[derive(Clone, Copy, Debug)]
pub(super) enum Front {
    Gale,
    Maximum,
    Head,
    HeadLong,
    HeadSoft,
    Beam,
    Opposed,
    Veer,
    Glass,
    Tide,
    Wind,
    Drift,
    Long,
}

impl Front {
    pub(super) fn edit(self, time: f64) -> Forecast {
        use Front::*;
        let mut f = Forecast::new(Scenario::Storm.water(), time, 5.);
        let mut enter = |edits: &[(usize, f32)]| {
            for &(i, x) in edits {
                f.selected = i;
                f.set(x);
            }
        };
        match self {
            Gale => return f,
            Glass | Drift | Wind => {
                enter(&[
                    (0, 0.),
                    (3, 0.),
                    (4, 0.),
                    (8, 0.),
                    (11, 0.),
                    (16, 0.),
                    (18, 0.),
                    (21, 0.),
                ]);
                if matches!(self, Wind) {
                    enter(&[(0, 54.), (2, 45.)]);
                }
            }
            _ => {
                // Wind, gust, fetch, exposure, sharpness and whitecaps.
                enter(&[
                    (0, 54.),
                    (2, 45.),
                    (3, 300.),
                    (4, 110.),
                    (14, 170.),
                    (15, 145.),
                ]);
                match self {
                    // Each period is adjusted before its height. This
                    // exercises the editor's automatic steepness limits.
                    Beam | Opposed => enter(&[
                        (1, 270.),
                        (9, 4.),
                        (10, 270.),
                        (12, 4.),
                        (13, if matches!(self, Opposed) { 90. } else { 270. }),
                    ]),
                    Head | HeadLong | HeadSoft => {
                        let (a, b) = if matches!(self, HeadLong) {
                            (12., 9.)
                        } else {
                            (4., 4.)
                        };
                        enter(&[(1, 285.), (9, a), (10, 0.), (12, b), (13, 0.)]);
                        if matches!(self, HeadSoft) {
                            enter(&[(14, 100.)]);
                        }
                    }
                    Veer => enter(&[(1, 80.)]),
                    Long => enter(&[(9, 16.), (12, 14.)]),
                    _ => {}
                }
                enter(&[(8, 11.), (11, 6.)]);
            }
        }
        if matches!(self, Tide | Drift | Wind) {
            let set = if matches!(self, Drift) { 90. } else { 270. };
            enter(&[
                (16, 6.),
                (17, set),
                (18, 2.5),
                (19, 2.),
                (20, 0.),
                (21, 3.5),
                (22, set),
            ]);
        }
        f
    }
}

struct Voyage {
    ship: Ship,
    air: passage::RigWind,
    course: f32,
    area: f32,
    peak: f32,
    tilt: f32,
}

fn trials(seed: u64, front: Front, repeat: Option<u64>) -> Vec<Voyage> {
    let launch = Launch {
        seed,
        ..Launch::new(Scenario::Chop)
    };
    let changing = repeat.is_some();
    let mut clock = Simulation::new(launch);
    let mut voyages = Vec::new();
    let outfits: &[_] = if changing {
        &Outfit::ALL
    } else {
        &[Outfit::Standard]
    };
    let courses: &[f32] = if changing {
        &[0., 60., -60., 120., -120., 180.]
    } else {
        &[0., 30., -30., 60., -60.]
    };
    let areas: &[_] = if changing {
        &[0.22, 0.60]
    } else {
        &[0.12, 0.22, 0.36, 0.60, 1.]
    };
    for hull in HullClass::ALL {
        for &outfit in outfits {
            let spawn = Simulation::new(Launch {
                hull,
                outfit,
                ..launch
            });
            for &bearing in courses {
                for &area in areas {
                    voyages.push(Voyage {
                        ship: spawn.player().clone(),
                        air: passage::RigWind::default(),
                        course: bearing.to_radians(),
                        area,
                        peak: 0.,
                        tilt: -1.,
                    });
                }
            }
        }
    }

    use Front::*;
    let mut changes = [
        Head, Glass, Maximum, Veer, Tide, Wind, Opposed, Beam, Drift, Long,
    ]
    .into_iter()
    .cycle();
    let mut next = 10 * HZ;
    let end = if changing { 130 } else { 100 };
    for tick in 0..end * HZ {
        if tick == next {
            let menu = if changing {
                changes.next().unwrap()
            } else {
                front
            };
            let (weather, seconds) = menu.edit(clock.ocean.time()).finish();
            clock.set_weather(weather, seconds);
            next += repeat.unwrap_or(end) * HZ;
        }
        let origin = clock.ocean.origin();
        clock.step();
        let shift = (origin - clock.ocean.origin()).as_vec2();
        for v in &mut voyages {
            let s = &mut v.ship;
            s.position.x += shift.x;
            s.position.z += shift.y;
            if tick == 10 * HZ {
                s.set_canvas(v.area);
            }
            s.orders.helm = s.steer_to(if tick < 10 * HZ { 0. } else { v.course });
            v.air.sample(&clock.ocean, s);
            s.step_with_wind(STEP, v.air.midships, &v.air.offsets, |point| {
                clock.sample_water(0, point)
            });
            assert!(
                s.orientation.is_normalized()
                    && s.position.is_finite()
                    && s.velocity.is_finite()
                    && s.angular_velocity.is_finite()
                    && s.water_velocity.is_finite()
            );
            v.peak = v.peak.max(s.roll().abs());
            // Attitude relative to world up is well-defined at vertical pitch.
            v.tilt = v
                .tilt
                .max(1. - 2. * s.orientation.w.powi(2) - 2. * s.orientation.y.powi(2));
        }
    }
    voyages
}

fn check(name: &str, runs: Vec<Voyage>, count: usize) {
    assert_eq!(runs.len(), count);
    let over = runs.iter().filter(|v| v.peak.to_degrees() > 90.).count();
    let peak = runs.iter().map(|v| v.peak.to_degrees()).fold(0., f32::max);
    let tilt = runs
        .iter()
        .map(|v| (-v.tilt).clamp(-1., 1.).acos().to_degrees())
        .fold(0., f32::max);
    let end = runs
        .iter()
        .map(|v| v.ship.roll().abs().to_degrees())
        .fold(0., f32::max);
    eprintln!(
        "{name}: {count} voyages, {over} >90°, peak heel {peak:.2}°, maximum tilt {tilt:.2}°, final heel at most {end:.2}°"
    );
    assert!(tilt < 150. && end < 90.);
}

#[test]
#[ignore = "4,800 separate 100-second custom forecasts"]
fn heavy_weather_envelope() {
    use Front::*;
    let cases = [Gale, Maximum, Head, HeadLong, HeadSoft, Beam, Opposed, Veer];
    let runs: Vec<_> = (0..cases.len() * SEEDS.len())
        .into_par_iter()
        .flat_map_iter(|i| trials(SEEDS[i % SEEDS.len()], cases[i / SEEDS.len()], None))
        .collect();
    check("F3", runs, 4800);
}

#[test]
#[ignore = "3,456 separate 130-second voyages under interrupted fronts"]
fn interrupted_fronts() {
    let periods = [4, 11, 23];
    let runs: Vec<_> = (0..periods.len() * SEEDS.len())
        .into_par_iter()
        .flat_map_iter(|i| {
            trials(
                SEEDS[i % SEEDS.len()],
                Front::Head,
                Some(periods[i / SEEDS.len()]),
            )
        })
        .collect();
    check("Interrupted F3", runs, 3456);
}

#[derive(Default, Debug)]
struct Knockdown {
    tilt: f32,
    when: f32,
    wet: f32,
    load: f32,
    deck: f32,
    final_tilt: f32,
}

fn replay_crest(deck: bool, change: Option<(u64, winit::keyboard::KeyCode)>) -> Knockdown {
    use crate::{Options, bridge::Bridge, logbook};
    use clap::Parser;
    use std::path::Path;
    let mut options = Options::parse_from(["test", "--forces"]);
    logbook::restore(Path::new("trials/knockdown.json"), &mut options).unwrap();
    options.deck_water = deck;
    let mut b = Bridge::new(options);
    let mut peak = Knockdown::default();
    for tick in 0..100 * HZ {
        if let Some((at, key)) = change
            && tick == at * HZ
        {
            b.key(key, true);
            b.key(key, false);
            assert!(!b.playback.active());
        }
        b.step();
        if tick == 10 * HZ {
            let expected = Front::HeadSoft.edit(10.).finish().0;
            assert_eq!(b.sim.ocean.target(), expected);
        }
        let s = b.sim.player();
        let trace = s.trace().unwrap();
        assert!(
            s.position.is_finite()
                && s.orientation.is_normalized()
                && s.angular_velocity.is_finite()
                && trace.net.is_finite()
                && trace.canvas_water_moment.is_finite()
        );
        let tilt = (s.orientation * glam::Vec3::Y)
            .y
            .clamp(-1., 1.)
            .acos()
            .to_degrees();
        let area = s.submerged_sail_area();
        let load = trace.canvas_water.length() * 0.001;
        if tilt > peak.tilt {
            peak.tilt = tilt;
            peak.when = (tick + 1) as f32 * STEP;
        }
        peak.wet = peak.wet.max(area);
        peak.load = peak.load.max(load);
        peak.deck = peak.deck.max(s.deck_water().map_or(0., |d| d.volume()));
        peak.final_tilt = tilt;
    }
    eprintln!("Knockdown deck={deck} change={change:?} {peak:?}");
    peak
}

/// The same short head sea intercepts a cutter under full canvas. Compare
/// taking the way off early, a late reef and the crew continuing as ordered.
/// All courses, fronts and the timing of crew input go through the player API.
#[test]
fn a_late_reef_changes_the_crest_encounter() {
    use winit::keyboard::KeyCode::KeyR;
    let full = replay_crest(true, None);
    let early = replay_crest(true, Some((58, KeyR)));
    let late = replay_crest(true, Some((60, KeyR)));
    assert!((90. ..108.).contains(&full.tilt) && (62. ..70.).contains(&full.when));
    assert!(full.wet > 100. && full.load > 200. && full.deck > 5.);
    assert!(full.final_tilt < 85.);
    assert!(early.tilt < 50. && early.wet == 0. && early.load == 0.);
    assert!(late.tilt > early.tilt + 10. && late.tilt < full.tilt - 20.);
    assert!(late.wet > 2. && late.wet < full.wet / 2.);
}

#[test]
fn a_crest_can_carry_the_mast_below_horizontal_without_deck_water() {
    let hull = replay_crest(false, None);
    assert_eq!(hull.deck, 0.);
    assert!((98. ..130.).contains(&hull.tilt) && (60. ..69.).contains(&hull.when));
    assert!(hull.wet > 95. && hull.load > 220.);
    assert!(hull.final_tilt < 55.);
}
