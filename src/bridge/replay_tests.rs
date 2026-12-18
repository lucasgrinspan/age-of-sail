use super::*;
use clap::Parser;
use glam::{Quat, Vec3};
use std::path::Path;

fn press(b: &mut Bridge, k: KeyCode) {
    b.key(k, true);
    b.key(k, false);
}

fn read(path: &Path) -> anyhow::Result<Bridge> {
    let mut options = Options::parse_from([
        "test",
        "--replay",
        path.to_str().unwrap(),
        "--camera",
        "bow",
        "--forces",
        "--size",
        "960x540",
    ]);
    let path = options.replay.take().unwrap();
    logbook::restore(&path, &mut options)?;
    Ok(Bridge::new(options))
}

#[derive(Debug, PartialEq)]
struct State {
    position: Vec3,
    rotation: Quat,
    velocity: Vec3,
    angular: Vec3,
    sails: Vec<(f32, f32, Vec3)>,
    deck: f32,
}

fn states(sim: &Simulation) -> Vec<State> {
    sim.ships()
        .iter()
        .map(|s| State {
            position: s.position,
            rotation: s.orientation,
            velocity: s.velocity,
            angular: s.angular_velocity,
            sails: s.sails.iter().map(|x| (x.set, x.angle, x.force)).collect(),
            deck: s.deck_water().map_or(0., |d| d.volume()),
        })
        .collect()
}

#[test]
fn log_round_trip_reproduces_every_tick_and_branches_at_the_helm() -> anyhow::Result<()> {
    let mut b = Bridge::new(Options::parse_from([
        "test", "-s", "lee", "--outfit", "trader", "--course", "2.75", "--canvas", "0.81347",
        "--seed", "211", "--no-hud",
    ]));
    let mut expected = Vec::new();
    for tick in 0..1220 {
        match tick {
            10 => press(&mut b, KeyZ),
            80 => {
                b.key(KeyD, true);
            }
            91 => {
                b.key(KeyD, false);
            }
            132 => press(&mut b, KeyG),
            145 => {
                press(&mut b, BracketRight);
                press(&mut b, ArrowDown);
                b.key(KeyE, true);
            }
            202 => {
                b.key(KeyE, false);
            }
            260 => {
                press(&mut b, F3);
                press(&mut b, Digit4);
                press(&mut b, ArrowDown);
                press(&mut b, PageDown);
                press(&mut b, Enter);
                b.issue(Order::Trim(2, Some(-0.373126)));
                b.issue(Order::Trim(2, Some(-0.39842)));
            }
            350 => press(&mut b, KeyK),
            420 => press(&mut b, KeyF),
            645 => b.course(332.613_f32.to_radians()),
            680 => press(&mut b, KeyR),
            _ => {}
        }
        b.step();
        expected.push(states(&b.sim));
    }
    let work = tempfile::tempdir()?;
    let save = || logbook::save(work.path(), &b.options, b.sim.tick, &b.log);
    let first = save()?;
    let second = save()?;
    assert_ne!(first, second);
    let log = b.log.clone();
    let mut from_file = read(&first)?;
    assert_eq!(b.sim.launch.seed, from_file.sim.launch.seed);
    assert!(from_file.options.forces);
    press(&mut b, F5);
    for _ in 0..330 {
        b.step();
    }
    press(&mut b, F5);
    for (i, tick) in expected.iter().enumerate() {
        for replay in [&mut b, &mut from_file] {
            assert!(replay.playback.recorded());
            replay.step();
            assert_eq!(states(&replay.sim), *tick, "at tick {i}");
        }
    }
    assert_eq!(log, from_file.log);
    assert_eq!(log, b.log);
    assert_eq!(b.sim.ocean.target(), from_file.sim.ocean.target());
    from_file.step();
    assert!(!from_file.playback.active());

    press(&mut b, F5);
    for _ in 0..245 {
        b.step();
    }
    b.course(0.62);
    assert!(!b.playback.active());
    for _ in 245..expected.len() {
        b.step();
    }
    assert_eq!(b.log.weather.len(), 1);
    assert_ne!(states(&b.sim), *expected.last().unwrap());
    let branch = states(&b.sim);
    press(&mut b, F5);
    for _ in 0..expected.len() {
        b.step();
    }
    assert_eq!(states(&b.sim), branch);
    Ok(())
}

#[test]
fn new_weather_takes_over_and_help_never_operates_the_helm() {
    let mut b = Bridge::new(Options::parse_from(["test", "--demo"]));
    press(&mut b, F1);
    press(&mut b, KeyD);
    press(&mut b, KeyX);
    press(&mut b, F1);
    assert!(b.playback.active() && b.log.orders.is_empty());
    for _ in 0..25 {
        b.step();
    }
    press(&mut b, KeyG);
    for _ in 0..15 {
        b.step();
    }
    press(&mut b, F5);
    press(&mut b, F3);
    press(&mut b, Escape);
    assert!(b.playback.recorded());
    press(&mut b, F3);
    press(&mut b, Digit1);
    press(&mut b, Enter);
    assert!(!b.playback.active());
    for _ in 0..50 {
        b.step();
    }
    assert_eq!(b.log.weather.len(), 1);
    assert!(b.sim.ocean.target().wind.length() < 4.);
}

#[test]
fn reject_edited_files_with_impossible_rigs_or_invalid_fronts() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut b = Bridge::new(Options::parse_from(["test"]));
    b.issue(Order::Sail(0, 0.85));
    for sea in Scenario::ALL {
        let target = sea.water();
        assert!(Forecast::valid(target, 24.), "{sea:?}");
        let mut editor = Forecast::new(target, 150., 6.);
        for i in 0..crate::forecast::RULES.len() {
            editor.selected = i;
            editor.scrub(1.);
        }
        let (s, t) = editor.finish();
        assert!(Forecast::valid(s, t), "{sea:?}");
    }
    let path = || logbook::save(dir.path(), &b.options, 0, &b.log);
    read(&path()?)?;
    b.log.orders[0].order = Order::Sail(usize::MAX, 0.5);
    let invalid = logbook::save(dir.path(), &b.options, 0, &b.log)?;
    assert!(read(&invalid).is_err());
    b.log.orders.clear();
    press(&mut b, KeyG);
    b.log.weather[0].target.tide.period = 0.;
    let invalid = logbook::save(dir.path(), &b.options, 0, &b.log)?;
    assert!(read(&invalid).is_err());
    Ok(())
}
