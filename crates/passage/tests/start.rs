use glam::{DVec2, Vec2, Vec3, Vec3Swizzles};
use passage::{
    HZ, HullClass, Launch, Order, Scenario, SeaState, ShipSpec, Simulation, VesselStart, Watch,
};
use std::sync::Arc;

#[test]
fn mixed_crews_and_custom_loads_share_one_chart() {
    let mut plan = Launch::new(Scenario::Chop).plan();
    let anchor = DVec2::new(19_400_117.125, -15_007_231.625);
    plan.anchor = anchor;
    let mut vessel = ShipSpec::new(HullClass::Cutter);
    let bare = vessel.mass;
    vessel.sails.retain(|s| s.tier < 2);
    vessel = vessel.with_load(7_000., Vec3::new(0., -1.2, -2.));
    let blueprint = Arc::new(vessel);
    let heading = 26_f32.to_radians();
    let mut trader = VesselStart::underway(blueprint.clone(), Vec2::new(-84., -3.), heading, 6.);
    trader.canvas = 0.66;
    plan.flagship = trader.clone();
    trader.position = Vec2::new(-232., -61.);
    trader.watch = Watch::Helm;
    plan.escorts.push(trader);
    plan.escorts.push(VesselStart::underway(
        Arc::new(ShipSpec::new(HullClass::Frigate)),
        Vec2::new(15., 110.),
        0.,
        2.,
    ));
    plan.weather = SeaState::swell();
    plan.weather.current = Vec2::new(0.6, -0.23);
    let mut sim = Simulation::from_plan(plan.clone());
    assert_eq!(sim.launch.hull, HullClass::Cutter);
    assert_eq!(sim.launch.ships, 3);
    assert_eq!(sim.ships().len(), 3);
    assert_eq!(
        sim.absolute_xz(0).unwrap(),
        anchor + plan.flagship.position.as_dvec2()
    );
    assert!(Arc::ptr_eq(&sim.ships()[0].spec, &sim.ships()[1].spec));
    assert_eq!(sim.player().spec.displacement(), bare + 7_000.);
    assert_eq!(sim.heading_order(), Some(heading));
    assert_eq!(sim.ocean.target(), plan.weather);
    let start = sim.player();
    assert!((start.canvas() - 0.66).abs() < 0.001);
    assert!(
        start
            .velocity
            .xz()
            .distance(plan.flagship.velocity + sim.weather().current)
            < 0.000001
    );
    let mut replay = Simulation::from_plan(plan);
    for host in [&mut sim, &mut replay] {
        host.set_wakes(true);
        host.set_wind_shadows(true);
        assert!(host.set_deck_water(0, true));
        assert!(!host.set_deck_water(3, true));
        assert!(host.ships()[1].deck_water().is_none());
    }
    let mut orders = Vec::new();
    for tick in 0..12 * HZ {
        let command = match tick {
            132 => Some((2, Order::Canvas(0.25))),
            263 => Some((1, Order::Course(0.3))),
            390 => Some((0, Order::Sail(0, 0.3))),
            540 => Some((0, Order::Course(0.1))),
            _ => None,
        };
        if let Some((id, o)) = command {
            orders.push(sim.issue(id, o).unwrap());
        }
        sim.step();
    }
    for tick in 0..sim.tick {
        for issued in orders.iter().filter(|o| o.tick == tick) {
            assert_eq!(replay.issue(issued.ship, issued.order), Some(*issued));
        }
        replay.step();
    }
    for (a, b) in sim.ships().iter().zip(replay.ships()) {
        assert!(a.position.is_finite());
        assert_eq!(a.position, b.position);
        assert_eq!(a.orientation, b.orientation);
    }
    assert!((sim.ships()[2].canvas() - 0.25).abs() < 0.001);
}

#[test]
fn a_bay_plan_can_drop_the_pilotage_chart_by_adding_an_escort() {
    let mut plan = Launch::new(Scenario::Calm).plan();
    let mut escort = plan.flagship.clone();
    escort.position = Vec2::new(30., -80.);
    plan.escorts.push(escort);
    let sim = Simulation::from_plan(plan);
    assert!(!sim.launch.in_bay());
    assert_eq!(sim.under_keel(), None);
}

#[test]
fn chart_identity_is_independent_of_weather_and_forecast() {
    let mut plan = Launch::new(Scenario::Squall).plan();
    plan.squall = false;
    plan.weather = SeaState::calm();
    let mut sim = Simulation::from_plan(plan);
    for _ in 0..18 * HZ {
        sim.step();
    }
    assert_eq!(sim.launch.scenario, Scenario::Squall);
    assert_eq!(sim.ocean.target(), SeaState::calm());
}
