//! Reproducible flat-water sea trials. All steering uses normal orders.
//!
//! cargo run --release -p vessel --example trials -- 10 1
//! cargo run --release -p vessel --example trials -- 14 0.65 brig --trace
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;
use vessel::{HullClass, Ship, ShipSpec, WaterSample};

const DT: f32 = 1. / 60.;

fn angle(r: f32) -> f32 {
    (r + PI).rem_euclid(TAU) - PI
}
fn flat(_: Vec2) -> WaterSample {
    WaterSample::default()
}
fn wind(deg: f32, speed: f32) -> Vec2 {
    let (x, z) = deg.to_radians().sin_cos();
    Vec2::new(x, z) * speed
}

fn trial(class: HullClass, angle_deg: f32, speed: f32, canvas: f32) -> (Ship, Vec2) {
    let wind = wind(angle_deg, speed);
    let mut ship = Ship::new(Arc::new(ShipSpec::new(class)), Vec3::ZERO, 0.);
    ship.set_canvas(canvas);
    ship.prepare(wind);
    (ship, wind)
}

fn polar(class: HullClass, speed: f32, canvas: f32) {
    println!(
        "\n{}   Wind {speed:.1} m/s   Sail {:.0}%",
        class.name(),
        canvas * 100.
    );
    println!(" TWA | 2s   5s  10s  30s  60s m/s |   heading  heel  pitch  leeway  helm");
    for deg in [
        0, 15, 25, 35, 40, 45, 50, 55, 60, 65, 70, 75, 80, 90, 100, 110, 120, 130, 140, 150, 160,
        170, 180,
    ] {
        let (mut s, w) = trial(class, deg as f32, speed, canvas);
        print!("{deg:4} |");
        for i in 1..=3600 {
            s.orders.helm = s.steer_to(0.);
            s.step(DT, w, flat);
            if [120, 300, 600, 1800, 3600].contains(&i) {
                print!("{:5.1}", s.speed())
            }
        }
        let slip = s
            .velocity
            .dot(s.forward().cross(Vec3::Y).normalize_or_zero())
            .atan2(s.speed())
            .to_degrees();
        println!(
            "       | {:8.1} {:6.1} {:6.1} {:7.1} {:6.1}",
            angle(s.heading()).to_degrees(),
            s.roll().to_degrees(),
            s.pitch().to_degrees(),
            slip,
            s.rudder.to_degrees()
        );
    }
}

fn turn(class: HullClass, speed: f32, canvas: f32, to_wind: bool, verbose: bool) {
    let direction = if to_wind { -1. } else { 1. };
    let (mut s, w) = trial(class, 90., speed, canvas);
    for _ in 0..1800 {
        s.orders.helm = s.steer_to(0.);
        s.step(DT, w, flat);
    }
    let mut delta = 0.;
    let mut next = 45.;
    let mut max_rate = 0.0_f32;
    let mut min_speed = s.speed();
    let mut old = s.heading();
    let pos = s.position;
    println!(
        "\n{} {} from {:.1} m/s",
        class.name(),
        if to_wind { "Tack" } else { "Wear" },
        s.speed()
    );
    for i in 1..=3600 {
        s.orders.helm = direction;
        s.step(DT, w, flat);
        delta += direction * angle(s.heading() - old).to_degrees();
        old = s.heading();
        min_speed = min_speed.min(s.speed());
        max_rate = max_rate.max(direction * s.heading_rate().to_degrees());
        if verbose && i % 30 == 0 {
            println!(
                "t {:5.1} heading {:6.1} v {:5.1} r {:5.1} heel {:6.1} rudder {:6.1} arm {:?} ",
                i as f32 * DT,
                delta,
                s.speed(),
                s.heading_rate().to_degrees(),
                s.roll().to_degrees(),
                s.rudder.to_degrees(),
                s.sails
                    .iter()
                    .map(|x| x.angle.to_degrees().round() as i32)
                    .collect::<Vec<_>>()
            );
        }
        if delta >= next || i == 3600 {
            println!(
                "{:5.1}° after {:5.2}s at {:5.1} m/s  min {:5.1} m/s  max {:5.1}°/s  advance {:5.1}m transfer {:5.1}m",
                delta,
                i as f32 * DT,
                s.speed(),
                min_speed,
                max_rate,
                pos.z - s.position.z,
                direction * (s.position.x - pos.x)
            );
            next += 45.;
            if next > 181. {
                break;
            }
        }
    }
}

fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let speed = args
        .first()
        .map(|x| x.parse().expect("wind in m/s"))
        .unwrap_or(10.);
    let canvas = args
        .get(1)
        .map(|x| x.parse().expect("sail fraction"))
        .unwrap_or(1.);
    assert!(speed >= 0. && (0.0..=1.).contains(&canvas));
    assert!(
        args.get(2).is_none_or(|x| HullClass::ALL
            .iter()
            .any(|h| x.eq_ignore_ascii_case(h.name()))),
        "expected cutter, brig or frigate"
    );
    let trace = args.get(3).is_some_and(|x| x == "--trace");
    for class in HullClass::ALL {
        if args
            .get(2)
            .is_some_and(|x| !x.eq_ignore_ascii_case(class.name()))
        {
            continue;
        }
        polar(class, speed, canvas);
        turn(class, speed, canvas, true, trace);
        turn(class, speed, canvas, false, trace);
    }
}
