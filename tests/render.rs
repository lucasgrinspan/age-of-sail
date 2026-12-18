//! End-to-end WebGPU checks. Run with a real adapter via
//! cargo test --release --test render -- --ignored --nocapture --test-threads=1
use age_of_sail::{
    camera::{Camera, CameraMode},
    render::{
        Look, Renderer, Sun,
        gpu::Gpu,
        readback::{Capture, OUTPUT},
    },
};
use glam::DVec2;
use passage::{Launch, STEP, Scenario, Simulation};

fn difference(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .map(|(p, q)| (0..3).map(|i| f64::from(p[i].abs_diff(q[i]))).sum::<f64>())
        .sum::<f64>()
        / (3 * a.len() / 4) as f64
}

fn check_image(image: &[u8], size: [u32; 2]) {
    assert_eq!(image.len(), (size[0] * size[1] * 4) as usize);
    let mut mean = 0.;
    let mut squared = 0.;
    for p in image.as_chunks::<4>().0 {
        let luma =
            (0.2126 * f64::from(p[0])) + (0.7152 * f64::from(p[1])) + (0.0722 * f64::from(p[2]));
        assert_eq!(p[3], 255);
        mean += luma;
        squared += luma * luma;
    }
    mean /= (image.len() / 4) as f64;
    let std = (squared / (image.len() / 4) as f64 - mean * mean).sqrt();
    assert!((7.0..250.).contains(&mean) && std > 9., "{mean} ± {std}");
}

#[test]
#[ignore = "requires a compute-capable graphics adapter"]
fn reconfigure_all_trials_and_cameras() -> anyhow::Result<()> {
    let gpu = Gpu::new(&Gpu::instance(), None)?;
    let mut renderer = Renderer::new(
        &gpu,
        [320, 180],
        OUTPUT,
        &Simulation::new(Launch::default()),
    );
    let mut previous = Vec::new();
    let mut pixels = Vec::new();
    for (index, trial) in Scenario::ALL.into_iter().enumerate() {
        let mut sim = Simulation::new(Launch::new(trial));
        renderer.reset();
        let size = if index % 2 == 0 {
            [512, 288]
        } else {
            [419, 271]
        };
        renderer.resize(&gpu.device, size);
        let capture = Capture::new(&gpu.device, size);
        for mode in [
            CameraMode::Chase,
            CameraMode::Deck,
            CameraMode::Bow,
            CameraMode::Beam,
            CameraMode::Survey,
        ] {
            let mut camera = Camera::new(&sim, mode);
            for frame in 0..6 {
                sim.step();
                camera.step(&sim, STEP);
                let look = Look {
                    pixel: mode == CameraMode::Beam,
                    ..Look::default()
                };
                renderer.draw(&gpu, &sim, camera.view(&sim), look, &capture.view);
                if frame == 0 || frame == 5 {
                    capture.rgba(&gpu, &mut pixels)?;
                    check_image(&pixels, size);
                    if frame == 5 {
                        assert!(
                            difference(&previous, &pixels) > 0.12,
                            "{trial:?} {mode:?} never moved"
                        );
                    }
                    std::mem::swap(&mut previous, &mut pixels);
                }
            }
        }
        let camera = Camera::new(&sim, CameraMode::Chase);
        for sun in [Sun::Moon, Sun::Day] {
            renderer.draw(
                &gpu,
                &sim,
                camera.view(&sim),
                Look {
                    sun: Some(sun),
                    ..Look::default()
                },
                &capture.view,
            );
            capture.rgba(&gpu, &mut pixels)?;
            check_image(&pixels, size);
            std::mem::swap(&mut pixels, &mut previous);
        }
        eprintln!("{trial:?} – five views, resize, recording and light change OK");
    }
    Ok(())
}

#[test]
#[ignore = "requires a compute-capable graphics adapter"]
fn image_stays_registered_across_origin_change() -> anyhow::Result<()> {
    let gpu = Gpu::new(&Gpu::instance(), None)?;
    let size = [800, 450];
    let mut renderer = Renderer::new(&gpu, size, OUTPUT, &Simulation::new(Launch::default()));
    let capture = Capture::new(&gpu.device, size);
    let mut before = Vec::new();
    let mut after = Vec::new();
    for trial in [
        Scenario::Calm,
        Scenario::Race,
        Scenario::Chop,
        Scenario::Swell,
        Scenario::Storm,
        Scenario::Night,
        Scenario::Fleet,
    ] {
        let origin = DVec2::new(14_035_131.25, -9_735_433.125);
        let mut sim = Simulation::new_at(Launch::new(trial), origin);
        let mut camera = Camera::new(&sim, CameraMode::Chase);
        let look = Look {
            no_temporal: true,
            ..Look::default()
        };
        renderer.reset();
        for _ in 0..30 {
            sim.step();
            camera.step(&sim, STEP);
            renderer.draw(&gpu, &sim, camera.view(&sim), look, &capture.view);
        }
        capture.rgba(&gpu, &mut before)?;
        let old_eye = camera.view(&sim).eye;
        let shift = sim.rebase(origin + DVec2::new(1024., -1024.));
        camera.step(&sim, 0.);
        let moved = camera.view(&sim);
        assert!(
            moved
                .eye
                .distance(old_eye + glam::vec3(shift.x, 0., shift.y))
                < 0.001
        );
        renderer.draw(&gpu, &sim, moved, look, &capture.view);
        capture.rgba(&gpu, &mut after)?;
        let error = difference(&before, &after);
        eprintln!("{trial:?}: mean absolute difference {error:.3} display levels");
        assert!(error < 5., "{trial:?} jumped visibly by {error} levels");
    }
    Ok(())
}

#[test]
#[ignore = "requires a compute-capable graphics adapter"]
fn shipped_water_follows_a_rebased_hull_and_clears_on_removal() -> anyhow::Result<()> {
    let gpu = Gpu::new(&Gpu::instance(), None)?;
    let mut sim = Simulation::new(Launch::new(Scenario::Storm));
    assert!(sim.set_deck_water(0, true));
    let size = [784, 441];
    let mut renderer = Renderer::new(&gpu, size, OUTPUT, &sim);
    let mut camera = Camera::new(&sim, CameraMode::Bow);
    camera.orbit = glam::vec2(-47_f32.to_radians(), 24_f32.to_radians());
    camera.set_zoom(1.12);
    let capture = Capture::new(&gpu.device, size);
    let look = Look {
        no_temporal: true,
        ..Look::default()
    };
    let mut before = Vec::new();
    let mut after = Vec::new();
    // Watch the entire wave cross the rail. Go through the same frame at
    // two chart origins with the airborne spray still moving.
    for i in 1..=1788 {
        sim.step();
        camera.step(&sim, STEP);
        if i >= 1735 {
            renderer.draw(&gpu, &sim, camera.view(&sim), look, &capture.view);
        }
    }
    assert!(sim.player().deck_water().unwrap().volume() > 2.);
    capture.rgba(&gpu, &mut before)?;
    check_image(&before, size);
    sim.rebase(DVec2::new(1024., -1024.));
    camera.step(&sim, 0.);
    renderer.draw(&gpu, &sim, camera.view(&sim), look, &capture.view);
    capture.rgba(&gpu, &mut after)?;
    let shift = difference(&before, &after);
    // Start with clean render histories for both versions of the very
    // same pose. This isolates the visual from the load on the ship.
    renderer.reset();
    renderer.draw(&gpu, &sim, camera.view(&sim), look, &capture.view);
    capture.rgba(&gpu, &mut before)?;
    assert!(sim.set_deck_water(0, false));
    renderer.reset();
    renderer.draw(&gpu, &sim, camera.view(&sim), look, &capture.view);
    capture.rgba(&gpu, &mut after)?;
    let dry = difference(&before, &after);
    eprintln!(
        "Bow camera: {shift:.3} levels across rebase, {dry:.3} levels from removing the water"
    );
    assert!(dry > 1. && shift < dry * 0.5);
    assert!(sim.set_deck_water(0, true));
    renderer.reset();
    renderer.draw(&gpu, &sim, camera.view(&sim), look, &capture.view);
    capture.rgba(&gpu, &mut before)?;
    let fresh = difference(&before, &after);
    assert!(fresh < 0.2, "stale water left changes of {fresh} levels");
    Ok(())
}
