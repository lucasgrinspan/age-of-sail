//! Render four consecutive sea trials without opening an audio device.
//! cargo run --release -p soundscape --example audition -- /tmp/trials.wav
use glam::{Vec2, Vec3, Vec3Swizzles};
use hound::{SampleFormat, WavSpec, WavWriter};
use ocean::{Ocean, SeaState};
use soundscape::{Cue, Scene, Synth};
use std::sync::Arc;
use std::time::{Duration, Instant};
use vessel::{HullClass, Ship, ShipSpec, WaterSample};

const RATE: u32 = 48_000;
const HZ: u32 = 60;
const SECONDS: u32 = 12;
const DT: f32 = 1. / HZ as f32;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("please supply an output .wav path")?;
    let mut file = WavWriter::create(
        path,
        WavSpec {
            channels: 2,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: SampleFormat::Float,
        },
    )?;
    let mut synth = Synth::new(RATE, 812);
    let mut buffer = [0.; (2 * RATE / HZ) as usize];
    let mut cpu_time = Duration::ZERO;
    for (name, state, hull, canvas) in [
        ("Calm", SeaState::calm(), HullClass::Cutter, 1.),
        ("Chop", SeaState::chop(), HullClass::Brig, 1.),
        ("Swell", SeaState::swell(), HullClass::Frigate, 0.80),
        ("Storm", SeaState::storm(), HullClass::Brig, 0.32),
    ] {
        let mut sea = Ocean::new(state, 42);
        let mut ship = Ship::new(
            Arc::new(ShipSpec::new(hull)),
            Vec3::Y * sea.sample(Vec2::ZERO).height,
            0.,
        );
        ship.velocity = ship.forward() * state.wind.length().min(8.) * 0.7;
        ship.set_canvas(canvas);
        ship.prepare(sea.weather(Vec2::ZERO).wind);
        let mut peak = 0_f32;
        let mut sum = 0_f64;
        let mut slam = 0_f32;
        for tick in 0..SECONDS * HZ {
            let t = tick as f32 * DT;
            if tick == HZ * 3 {
                synth.cue(if state.storm > 0.5 {
                    Cue::Thunder
                } else {
                    Cue::Helm
                });
            }
            if tick == HZ * 6 {
                ship.set_canvas(canvas * 0.56);
                synth.cue(Cue::Canvas);
            }
            if tick == HZ * 9 {
                ship.trim(0, Some(-0.12));
                synth.cue(Cue::Brace);
            }
            sea.advance(DT);
            let weather = sea.weather(ship.position.xz());
            ship.orders.helm = ship.steer_to(if t > 3. { 0.69 } else { 0. });
            ship.step(DT, weather.wind, |xz| {
                let w = sea.sample(xz);
                WaterSample {
                    height: w.height,
                    velocity: w.velocity,
                    normal: w.normal,
                }
            });
            let right = Vec3::new((0.25 * t).cos(), 0., (0.25 * t).sin());
            let mut scene = Scene::from_ship(&ship, right, weather.rain, weather.storm);
            scene.distance = 45. + 23. * (t * 0.49).cos();
            slam = slam.max(scene.impact);
            if name == "Storm" && tick > SECONDS * HZ - HZ / 2 {
                synth.volume((SECONDS as f32 - t) * 2.);
            }
            let start = Instant::now();
            synth.update(scene);
            synth.render(&mut buffer);
            cpu_time += start.elapsed();
            for &x in &buffer {
                file.write_sample(x)?;
                sum += f64::from(x * x);
                peak = peak.max(x.abs());
            }
        }
        let rms = 10. * (sum / f64::from(2 * SECONDS * RATE)).log10();
        let peak = 20. * peak.log10();
        println!(
            "{name:<5}   {rms:5.1} dBFS RMS    {peak:5.1} dBFS peak    {slam:4.1} m/s bow entry"
        );
    }
    file.finalize()?;
    println!(
        "Rendered {} s of stereo in {:.3} s excluding physics and I/O",
        4 * SECONDS,
        cpu_time.as_secs_f64()
    );
    Ok(())
}
