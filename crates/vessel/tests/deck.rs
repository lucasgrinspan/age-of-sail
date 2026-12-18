use glam::{Quat, Vec2, Vec3, Vec3Swizzles};
use ocean::{Ocean, SeaState};
use vessel::{DeckWater, HullClass, Ship, ShipSpec, WaterSample};

const DT: f32 = 1. / 60.;

fn ship(class: HullClass) -> Ship {
    Ship::new(ShipSpec::new(class).into(), Vec3::ZERO, 0.)
}

fn flat(_: Vec2) -> WaterSample {
    WaterSample::default()
}

fn check_grid(deck: &DeckWater) {
    let [nx, nz] = deck.size();
    assert_eq!(deck.cells().len(), nx * nz);
    let mut depth = 0_f64;
    for (i, cell) in deck.cells().iter().enumerate() {
        assert!(cell.depth >= 0. && cell.depth.is_finite());
        assert!(cell.velocity.is_finite() && (0.0..=1.).contains(&cell.foam));
        if cell.depth == 0. || deck.bed(i).is_none() {
            assert_eq!(cell.depth, 0.);
            assert_eq!(cell.velocity, Vec2::ZERO);
            assert_eq!(cell.foam, 0.);
        }
        depth += f64::from(cell.depth);
    }
    assert_eq!(
        depth as f32 * deck.cell_size().x * deck.cell_size().y,
        deck.volume()
    );
    assert_eq!(deck.bed(nx * nz), None);
}

#[test]
fn dry_deck_preserves_body_and_crew_exactly_across_probe_changes() {
    for class in HullClass::ALL {
        let wind = Vec2::new(6., -2.);
        let mut off = ship(class);
        off.set_canvas(0.75);
        off.prepare(wind);
        off.trace_forces(true);
        assert!(off.deck_water().is_none());
        let mut on = off.clone();
        on.set_deck_water(true);
        for tick in 0..600 {
            for s in [&mut off, &mut on] {
                s.orders.helm = s.steer_to(0.2);
                let offsets = [Vec2::new(0., 0.5)];
                if tick < 300 {
                    s.step_with_wind(DT, wind, &offsets, flat);
                } else {
                    s.step_with_wind_coarse(DT, wind, &offsets, flat);
                }
            }
            assert_eq!(on.position, off.position);
            assert_eq!(on.velocity, off.velocity);
            assert_eq!(on.orientation, off.orientation);
            assert_eq!(on.angular_velocity, off.angular_velocity);
            assert_eq!(on.trace().unwrap().net, off.trace().unwrap().net);
            assert_eq!(on.trace().unwrap().moment, off.trace().unwrap().moment);
            assert_eq!(on.sails[0].force, off.sails[0].force);
            assert_eq!(on.deck_water().unwrap().volume(), 0.);
        }
        let deck = on.deck_water().unwrap();
        check_grid(deck);
        assert_eq!(deck.edges().count(), 0);
        assert_eq!(deck.inflow(), 0.);
        assert_eq!(deck.outflow(), 0.);
        on.set_deck_water(false);
        assert!(on.deck_water().is_none());
    }
}

#[test]
fn a_fast_run_alone_cannot_throw_water_over_the_bow() {
    for class in HullClass::ALL {
        let mut s = ship(class);
        s.set_deck_water(true);
        s.velocity = Vec3::new(0., 0., -20.);
        s.step(DT, Vec2::ZERO, flat);
        assert_eq!(s.deck_water().unwrap().inflow(), 0.);
    }
}

#[test]
fn ordinary_seas_do_not_ship_water_under_reduced_sail() {
    for sea in [SeaState::calm(), SeaState::chop(), SeaState::swell()] {
        let mut ocean = Ocean::new(sea, 42);
        let mut ships = HullClass::ALL.map(ship);
        for s in &mut ships {
            s.set_deck_water(true);
            s.set_canvas(0.45);
            s.position.y = ocean.sample(Vec2::ZERO).height;
            s.prepare(ocean.weather(Vec2::ZERO).wind);
        }
        for _ in 0..720 {
            ocean.advance(DT);
            for s in &mut ships {
                let wind = ocean.weather(s.position.xz()).wind;
                s.orders.helm = s.steer_to(0.);
                s.step(DT, wind, |p| {
                    let w = ocean.sample(p);
                    WaterSample {
                        height: w.height,
                        normal: w.normal,
                        velocity: w.velocity,
                    }
                });
                assert_eq!(s.deck_water().unwrap().inflow(), 0., "{:?}", s.spec.class);
            }
        }
    }
}

fn drop_bow(class: HullClass, current: Vec3, enabled: bool, coarse: bool) -> Ship {
    let mut s = ship(class);
    s.set_deck_water(enabled);
    s.trace_forces(true);
    s.velocity = current + Vec3::new(0., -9., -14.);
    let water = |_| WaterSample {
        velocity: current,
        ..WaterSample::default()
    };
    if coarse {
        s.step_coarse(DT, current.xz(), water);
    } else {
        s.step(DT, current.xz(), water);
    }
    s
}

#[test]
fn impact_crosses_the_real_rail_and_changes_trace_even_with_coarse_hydro() {
    for class in HullClass::ALL {
        for coarse in [false, true] {
            let dry = drop_bow(class, Vec3::ZERO, false, coarse);
            let mut s = drop_bow(class, Vec3::ZERO, true, coarse);
            let advected = drop_bow(class, Vec3::new(4., 0., -2.), true, coarse);
            let deck = s.deck_water().unwrap();
            check_grid(deck);
            let volume = deck.volume();
            assert!(volume > 0.);
            assert_eq!(volume, advected.deck_water().unwrap().volume());
            assert!((volume - DT * (deck.inflow() - deck.outflow())).abs() < 1e-5);
            let mut inflow = 0.;
            let mut previous = None;
            for edge in deck.edges() {
                assert!(previous.is_none_or(|id| id < edge.id));
                previous = Some(edge.id);
                assert!(edge.width > 0.);
                assert!(edge.outward.is_normalized());
                let station = 0.5 + edge.lip.z / s.spec.length;
                let plank = s.spec.deck_point(station, edge.lip.x);
                assert!((edge.lip.y - plank.y - s.spec.bulwark_height(station)).abs() < 1e-5);
                assert!(edge.velocity.dot(edge.outward) < 0.);
                inflow += edge.inflow;
            }
            assert!((inflow - deck.inflow()).abs() < 1e-4);
            let dry = dry.trace().unwrap();
            let wet = s.trace().unwrap();
            assert_eq!(wet.waterplane().len(), dry.waterplane().len());
            assert!(wet.net.y < dry.net.y);
            assert!(wet.moment.x < dry.moment.x);
            s.set_deck_water(true);
            assert_eq!(s.deck_water().unwrap().volume(), volume);
        }
    }
}

#[test]
fn overtopping_impulse_drains_around_the_actual_deck_fittings() {
    for class in HullClass::ALL {
        let mut s = drop_bow(class, Vec3::ZERO, true, false);
        let mut shipped = 0_f64;
        let mut losses = 0_f64;
        let mut scuppers = 0_f64;
        for tick in 1..=150 * 60 {
            let deck = s.deck_water().unwrap();
            let mut edges = 0.;
            for e in deck.edges() {
                assert!(e.scupper >= 0. && e.scupper <= e.outflow + 1e-6);
                scuppers += f64::from(DT * e.scupper);
                edges += e.outflow;
            }
            assert!(edges <= deck.outflow() + 1e-5);
            shipped += f64::from(DT * deck.inflow());
            losses += f64::from(DT * deck.outflow());
            assert!((shipped - losses - f64::from(deck.volume())).abs() < 1e-5);
            if tick == 30 * 60 {
                assert!(f64::from(deck.volume()) < 0.15 * shipped);
            }
            if tick >= 30 * 60 && deck.volume() == 0. {
                break;
            }
            s.step(DT, Vec2::ZERO, flat);
        }
        assert!(shipped > 0.25);
        assert!(scuppers > 0.75 * shipped);
        let deck = s.deck_water().unwrap();
        assert_eq!(deck.volume(), 0.);
        check_grid(deck);
    }
}

#[test]
fn knockdown_recovers_without_carrying_the_exterior_water_column() {
    let mut s = ship(HullClass::Frigate);
    s.set_deck_water(true);
    s.position.y = -1.5 * s.spec.freeboard;
    s.orientation = Quat::from_rotation_z(85_f32.to_radians());
    s.velocity = Vec3::new(-18., -4., -10.);
    s.angular_velocity = -2. * Vec3::Z;
    let wind = Vec2::new(8., 2.);
    s.set_canvas(0.2);
    s.prepare(wind);
    let mut expected = 0_f64;
    let mut peak = 0_f32;
    for i in 0..900 {
        s.step(DT, wind, flat);
        assert!(s.position.is_finite() && s.velocity.is_finite() && s.orientation.is_normalized());
        let deck = s.deck_water().unwrap();
        expected += f64::from(DT) * (f64::from(deck.inflow()) - f64::from(deck.outflow()));
        assert!((expected - f64::from(deck.volume())).abs() < 0.001);
        peak = peak.max(deck.volume());
        if i % 6 == 0 {
            check_grid(deck);
            assert!(
                deck.cells()
                    .iter()
                    .all(|cell| cell.depth < s.spec.freeboard)
            );
        }
    }
    assert!(peak > 1.);
    assert!(s.roll().abs() < 0.3);
    assert!(s.position.y.abs() < 0.5);
}
