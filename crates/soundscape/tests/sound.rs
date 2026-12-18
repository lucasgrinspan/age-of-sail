use glam::Vec3;
use soundscape::{Cue, Scene, Synth};
use std::sync::Arc;
use vessel::{HullClass, Ship, ShipSpec};

fn gale() -> Scene {
    Scene {
        wind: 26.,
        rain: 0.91,
        storm: 1.,
        speed: 10.,
        heave: 2.4,
        strain: 0.25,
        luffing: 0.14,
        ..Scene::default()
    }
}

fn render(synth: &mut Synth, frames: usize) -> Vec<f32> {
    let mut samples = vec![0.; frames * 2];
    synth.render(&mut samples);
    assert!(samples.iter().all(|x| x.abs() <= 0.5));
    samples
}

fn rms(samples: &[f32]) -> f64 {
    (samples.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
}

fn balance(samples: &[f32]) -> f32 {
    let mut energy = [0.; 2];
    for (i, value) in samples.iter().enumerate() {
        energy[i % 2] += value * value;
    }
    10. * (energy[1] / energy[0]).log10()
}

#[test]
fn control_snapshot_uses_relative_motion_and_camera_axes() {
    let mut ship = Ship::new(Arc::new(ShipSpec::new(HullClass::Brig)), Vec3::ZERO, 0.);
    ship.apparent_wind = Vec3::X * 12.;
    ship.velocity = Vec3::NEG_Z * 8.;
    ship.water_velocity = Vec3::NEG_Z * 3. - Vec3::Y * 2.;
    ship.angular_velocity = Vec3::X * 0.14;
    ship.bow_impact = 3.5;
    ship.set_canvas(0.);
    let scene = Scene::from_ship(&ship, Vec3::X, 0.3, 0.8);
    assert_eq!(scene.bow_pan, 0.);
    assert_eq!(scene.wind_pan, -1.);
    assert_eq!(scene.speed, 5.);
    assert_eq!(scene.strain, 0.14);
    assert_eq!(scene.heave, 2.);
    assert_eq!(scene.impact, 3.5);
    assert_eq!(scene.hauling, 1.);
    assert_eq!(scene.rain, 0.3);
    assert_eq!(scene.storm, 0.8);
    let broadside = Scene::from_ship(&ship, Vec3::Z, 0., 0.);
    assert_eq!(broadside.bow_pan, -1.);
}

#[test]
fn reproducible_across_device_buffer_sizes() {
    let take = |block: usize| {
        let mut synth = Synth::new(44_100, 0);
        synth.update(gale());
        synth.cue(Cue::Thunder);
        let mut output = vec![0.; 2 * 44_100];
        for samples in output.chunks_mut(2 * block) {
            synth.render(samples);
        }
        output
    };
    assert_eq!(take(137), take(44_100));
}

#[test]
fn wide_mix_has_audible_storm_and_headroom_across_rates() {
    for rate in [8_000, 32_000, 44_100, 48_000, 96_000, 384_000] {
        let mut synth = Synth::new(rate, 42);
        let quiet = rms(&render(&mut synth, rate as usize));
        synth.update(gale());
        let loud = render(&mut synth, rate as usize);
        let level = rms(&loud);
        assert!(
            quiet > 0.001 && level > 3. * quiet && level < 0.08,
            "{rate} {quiet} {level}"
        );
        assert!(loud.iter().sum::<f32>().abs() / (loud.len() as f32) < 0.0004);
        let (mut l, mut r, mut cross) = (0., 0., 0.);
        for &[x, y] in loud.as_chunks::<2>().0 {
            l += x * x;
            r += y * y;
            cross += x * y;
        }
        let corr = cross / (l * r).sqrt();
        assert!((-0.2..0.85).contains(&corr), "{rate} {corr}");
    }
}

#[test]
fn wind_and_bow_entries_move_across_the_listener() {
    for side in [-1., 1.] {
        let mut synth = Synth::new(48_000, 71);
        synth.update(Scene {
            wind: 29.,
            wind_pan: side,
            ..Scene::default()
        });
        let wind = render(&mut synth, 48_000);
        assert!(balance(&wind) * side > 1.5);
        let mut synth = Synth::new(48_000, 71);
        let scene = Scene {
            bow_pan: side,
            ..Scene::default()
        };
        synth.update(scene);
        let quiet = render(&mut synth, 24_000);
        synth.update(Scene {
            impact: 7.,
            ..scene
        });
        synth.update(scene);
        let strike = render(&mut synth, 6_000);
        assert!(balance(&strike) * side > 3.);
        assert!(rms(&strike) > rms(&quiet) * 2.5);
        render(&mut synth, 96_000);
        assert!(rms(&render(&mut synth, 24_000)) < rms(&strike) * 0.4);
    }
}

#[test]
fn decks_are_closer_and_commands_have_a_short_attack() {
    let command = |cue, distance| {
        let mut synth = Synth::new(48_000, 90);
        synth.update(Scene {
            distance,
            ..Scene::default()
        });
        render(&mut synth, 24_000);
        synth.cue(cue);
        let samples = render(&mut synth, 2_400);
        assert!(samples[..192].iter().any(|x| x.abs() > 0.02));
        rms(&samples)
    };
    for cue in [Cue::Helm, Cue::Canvas, Cue::Brace] {
        assert!(command(cue, 15.) > 1.25 * command(cue, 88.));
    }
}

#[test]
fn thunder_rolls_then_fades_without_another_cue() {
    let mut synth = Synth::new(32_000, 10);
    synth.cue(Cue::Thunder);
    let onset = rms(&render(&mut synth, 8_000));
    render(&mut synth, 32_000);
    let tail = rms(&render(&mut synth, 8_000));
    render(&mut synth, 6 * 32_000);
    let quiet = rms(&render(&mut synth, 8_000));
    assert!(
        onset > 0.025 && tail > 0.010 && tail > 2. * quiet,
        "{onset} {tail} {quiet}"
    );
}

#[test]
fn noise_and_transients_are_bounded_even_under_repeated_orders() {
    let mut synth = Synth::new(48_000, u64::MAX);
    synth.update(Scene {
        distance: 0.,
        speed: 30.,
        wind: 60.,
        impact: 20.,
        heave: 9.,
        strain: 2.,
        hauling: 1.,
        luffing: 1.,
        ..gale()
    });
    for _ in 0..150 {
        for cue in [Cue::Helm, Cue::Brace, Cue::Canvas, Cue::Thunder] {
            synth.cue(cue);
        }
        render(&mut synth, 800);
    }
    synth.volume(0.);
    let fade = render(&mut synth, 24_000);
    assert!(rms(&fade[..2_000]) > 0.001);
    assert!(fade[40_000..].iter().all(|&x| x == 0.));
    synth.volume(1.);
    assert!(rms(&render(&mut synth, 24_000)) > 0.01);
}

#[cfg(not(feature = "live"))]
#[test]
fn headless_build_declines_device_access() {
    assert!(soundscape::Audio::open().is_err());
}

#[test]
fn deck_flow_follows_the_rush_and_recedes_from_the_camera() {
    // Subtract an identically seeded dry take to isolate the effect.
    let difference = |side, distance, active| {
        let mut dry = Synth::new(48_000, 655);
        let mut wet = Synth::new(48_000, 655);
        let base = Scene { distance, ..gale() };
        dry.update(base);
        wet.update(Scene {
            deck_rush: active,
            deck_pan: side,
            intake: active * 3.,
            drainage: active,
            ..base
        });
        let mut a = render(&mut wet, 48_000);
        let b = render(&mut dry, 48_000);
        for (x, y) in a.iter_mut().zip(b) {
            *x -= y;
        }
        a
    };
    let left = difference(-0.93, 9., 1.);
    let right = difference(0.93, 9., 1.);
    let far = difference(0.93, 91., 1.);
    let still = difference(0.93, 9., 0.);
    assert!(balance(&left) < -6. && balance(&right) > 6.);
    assert!(rms(&right) > 5. * rms(&far) && rms(&right) > 0.01);
    assert_eq!(rms(&still), 0.);
}

#[test]
fn breaking_surf_follows_the_listener_and_washes_out() {
    for side in [-1., 1.] {
        let mut synth = Synth::new(48_000, 42);
        let quiet = rms(&render(&mut synth, 48_000));
        synth.update(Scene {
            shore: 31.,
            shore_pan: side,
            ..Default::default()
        });
        render(&mut synth, 24_000);
        let surge = render(&mut synth, 36_000);
        synth.update(Scene::default());
        let tail = rms(&render(&mut synth, 9_600));
        render(&mut synth, 4 * 48_000);
        let after = rms(&render(&mut synth, 48_000));
        let db = balance(&surge);
        eprintln!(
            "Shore {side}, level {:.4} tail {tail:.4} initial {quiet:.4} final {after:.4} pan {db:.1} dB",
            rms(&surge)
        );
        assert!(db * side > 6.);
        assert!(rms(&surge) > quiet * 2. && tail > quiet * 1.5 && after < quiet * 1.4);
    }
}
