//! Compare apparent wind and sail drive against the same orders with
//! inter-ship wind disabled. Water wakes are active in both runs.
//!
//! cargo run -p passage --release --example lee -- hold
//! cargo run -p passage --release --example lee -- furl
//! cargo run -p passage --release --example lee -- port
//! cargo run -p passage --release --example lee -- starboard
use glam::{Vec3, Vec3Swizzles};
use passage::{HZ, KNOTS, Launch, Order, Scenario, Ship, Simulation};

fn drive(ship: &Ship) -> f32 {
    ship.sails
        .iter()
        .map(|s| s.force)
        .sum::<Vec3>()
        .dot(ship.forward())
        / 1000.
}

fn main() {
    let action = std::env::args().nth(1).unwrap_or_else(|| "hold".into());
    let event = match action.as_str() {
        "hold" => None,
        "furl" => Some((9 * HZ, 1, Order::Canvas(0.))),
        "port" => Some((13 * HZ, 0, Order::Course(336_f32.to_radians()))),
        "starboard" => Some((13 * HZ, 0, Order::Course(33_f32.to_radians()))),
        _ => panic!("usage: lee [hold|furl|port|starboard]"),
    };
    let [mut off, mut on] = [false, true].map(|enabled| {
        let mut sim = Simulation::new(Launch::new(Scenario::Lee));
        sim.set_wind_shadows(enabled);
        sim.set_wakes(true);
        sim
    });
    println!("The Weather Gauge, {action}, seed 42. Each pair gives shadows on / off.");
    println!("Wind loss and shift compare with free air at the disturbed ship's velocity.");
    println!(
        "sec   speed over ground    sail drive    loss   shift    max sail offset    track gap"
    );
    for tick in 1..=HZ * 42 {
        for sim in [&mut off, &mut on] {
            if let Some((time, ship, order)) = event
                && time == sim.tick
            {
                sim.issue(ship, order).unwrap();
            }
            sim.step();
        }
        if tick % HZ != 0 {
            continue;
        }
        let p = on.player();
        let delta = on.wind_delta(0);
        let wind = p.apparent_wind.xz();
        let ambient = wind - delta;
        let spread = (0..p.sails.len())
            .map(|j| on.sail_wind_delta(0, j).unwrap().distance(delta))
            .fold(0., f32::max);
        println!(
            "{:>3}   {:>5.2} / {:>5.2} kn    {:>5.1}/{:>5.1} kN  {:>5.1}%  {:+5.1}°        {:>4.2} m/s     {:>6.1} m",
            tick / HZ,
            p.velocity.xz().length() * KNOTS,
            off.player().velocity.xz().length() * KNOTS,
            drive(p),
            drive(off.player()),
            (1. - wind.length() / ambient.length().max(0.001)) * 100.,
            ambient.angle_to(wind).to_degrees(),
            spread,
            off.absolute_xz(0)
                .unwrap()
                .distance(on.absolute_xz(0).unwrap())
        );
    }
}
