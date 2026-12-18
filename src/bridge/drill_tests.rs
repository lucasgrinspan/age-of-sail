use super::*;
use clap::CommandFactory;

fn command(args: &[&str]) -> Options {
    Options::from_cli(&Options::command().try_get_matches_from(args).unwrap())
}

fn tap(c: &mut Bridge, key: KeyCode) {
    c.key(key, true);
    c.key(key, false);
}

fn run_to(c: &mut Bridge, seconds: u64) {
    while c.sim.tick < seconds * HZ {
        c.step();
    }
}

#[test]
fn drills_are_also_accessible_from_the_command_line() {
    for (name, drill) in [("shore", Drill::Shore), ("knockdown", Drill::Knockdown)] {
        let defaults = command(&["test", "--drill", name]);
        assert_eq!(defaults.drill, Some(drill));
        assert_eq!(defaults.time, drill.start());
        assert!(defaults.forces);
        assert_eq!(defaults.rig_list, drill == Drill::Knockdown);
        let chosen = command(&[
            "test",
            "--drill",
            name,
            "--camera",
            "beam",
            "--orbit",
            "-19",
            "--zoom",
            "1.7",
            "--elevation",
            "-14",
            "--time",
            "0",
            "--pan",
            "1.8",
            "--no-flash",
            "--deck-water",
            "false",
        ]);
        assert_eq!(chosen.launch(), defaults.launch());
        assert_eq!(chosen.time, 0.);
        assert_eq!(chosen.camera, age_of_sail::camera::CameraMode::Beam);
        assert_eq!(
            (chosen.orbit, chosen.zoom, chosen.elevation, chosen.pan),
            (-19., 1.7, -14., 1.8)
        );
        assert!(chosen.no_flash && !chosen.deck_water);
        assert!(
            Options::command()
                .try_get_matches_from(["test", "--drill", name, "--demo"])
                .is_err()
        );
    }
}

#[test]
fn both_hotkeys_work_in_the_picker_and_leave_normal_trials_alone() {
    let mut c = Bridge::new(command(&[
        "test",
        "--guide",
        "--seed",
        "951",
        "--no-flash",
        "--silent",
        "--pixel",
    ]));
    for (key, drill, seed) in [(F7, Drill::Shore, 42), (F8, Drill::Knockdown, 7)] {
        assert!(c.help);
        tap(&mut c, key);
        assert_eq!(c.options.drill, Some(drill));
        assert_eq!(c.sim.launch.seed, seed);
        assert!(!c.stopped() && c.options.forces && c.hud);
        assert!(c.look.no_flash && c.muted && c.look.pixel);
        assert_eq!(crate::record::start_tick(&c), drill.start() as u64 * HZ);
        tap(&mut c, F1);
    }
    tap(&mut c, Digit3);
    assert_eq!(c.options.drill, None);
    assert!(!c.options.forces && !c.show_sails());
    assert_eq!(c.sim.launch.seed, 951);
    assert_eq!(c.sim.launch.scenario, Scenario::Swell);
    assert_eq!(c.options.time, 0.);
}

#[test]
fn retry_rebuilds_the_same_sea_and_a_recorded_reef_preserves_the_result() {
    let mut c = Bridge::new(command(&["test", "--drill", "knockdown"]));
    run_to(&mut c, 58);
    let first = c.sim.player().clone();
    tap(&mut c, KeyR);
    run_to(&mut c, 70);
    assert_eq!(c.reef_at, Some(58 * HZ));
    assert!(c.peak_tilt < 50.);
    let folder = tempfile::tempdir().unwrap();
    let file = logbook::save(folder.path(), &c.options, c.sim.tick, &c.log).unwrap();
    assert_eq!(file.file_name().unwrap(), "knockdown-001.json");
    let mut opt = command(&["test"]);
    logbook::restore(&file, &mut opt).unwrap();
    let mut play = Bridge::new(opt);
    run_to(&mut play, 70);
    assert_eq!(play.sim.player().orientation, c.sim.player().orientation);
    assert_eq!(play.peak_tilt, c.peak_tilt);
    assert_eq!(play.reef_at, c.reef_at);

    tap(&mut c, Backspace);
    assert_eq!(c.reef_at, None);
    assert!(c.playback.active());
    run_to(&mut c, 58);
    let second = c.sim.player();
    assert_eq!(first.position, second.position);
    assert_eq!(first.orientation, second.orientation);
    assert_eq!(first.velocity, second.velocity);
    assert_eq!(
        first.deck_water().unwrap().volume(),
        second.deck_water().unwrap().volume()
    );
    run_to(&mut c, 70);
    assert!(c.peak_tilt > 90.);
}

#[test]
fn one_degree_separates_a_clear_run_from_actual_contact() {
    let mut c = Bridge::new(command(&["test", "--drill", "shore"]));
    for (course, key) in [(334., Enter), (333., Backspace), (333., Enter)] {
        assert_eq!(c.options.course, Some(course));
        assert!(c.first_contact.is_none());
        run_to(&mut c, 52);
        let least = c.least_clearance.unwrap();
        let touch = c.first_contact.map_or_else(
            || "clear".to_owned(),
            |t| format!("contact at {:.2} s", t as f64 / HZ as f64),
        );
        eprintln!("Start {course}°, least chart clearance {least:.4} m, {touch}");
        if course == 334. {
            assert!(c.first_contact.is_none());
            assert!((0.79..0.85).contains(&least));
        } else {
            assert!((40 * HZ..48 * HZ).contains(&c.first_contact.unwrap()));
        }
        tap(&mut c, key);
    }
    assert_eq!(c.options.course, Some(334.));
}
