//! Inspect the compacted spray stream and light columns at fixed times.
//! The rest of the renderer consumes them without a CPU round trip.
use super::*;
use crate::{
    Frame,
    camera::{Camera, CameraMode},
    render::{
        Look, Renderer, Sun,
        readback::{Capture, OUTPUT, read_buffer},
    },
};
use glam::Vec4;
use passage::{HZ, Launch, Scenario, Simulation};

fn primary(gpu: &Gpu, fx: &WeatherFx) -> anyhow::Result<Vec<[Vec4; 3]>> {
    read_buffer(gpu, &fx.drops, 0, u64::from(COUNT) * 48)
}

fn depth(gpu: &Gpu, fx: &WeatherFx) -> anyhow::Result<(f64, f64)> {
    let b = &fx.light.volume;
    let data = read_buffer::<u32>(gpu, b, 0, b.size())?;
    let [w, h, _] = lighting::GRID;
    let stride = (w * h) as usize;
    assert!(
        data.iter().zip(&data[stride..]).all(|(a, b)| a <= b),
        "Optical depth decreased behind a sheet of spray"
    );
    let end = &data[data.len() - stride..];
    let sum: u64 = end.iter().map(|&n| u64::from(n)).sum();
    Ok((
        sum as f64 / 65536.,
        f64::from(*end.iter().max().unwrap()) / 65536.,
    ))
}

#[test]
#[ignore = "requires a compute-capable graphics adapter"]
fn airborne_water_survives_light_changes_and_skipped_frames() -> anyhow::Result<()> {
    let gpu = Gpu::new(&Gpu::instance(), None)?;
    let launch = Launch::new(Scenario::Storm);
    let mut r = Renderer::new(&gpu, [512, 288], OUTPUT, &Simulation::new(launch));
    let target = Capture::new(&gpu.device, [512, 288]);
    let mut measures = Vec::new();
    for fps in [20, 30, 60, 120] {
        r.reset();
        let mut sim = Simulation::new(launch);
        let mut sum = 0.;
        let mut strongest = 0f64;
        let mut peak = 0;
        let mut count = 0;
        let mut shed = 0;
        for n in 0..=6 * fps {
            let ticks = 18 * HZ + HZ * n / fps;
            while sim.tick < ticks {
                sim.step();
            }
            let offset = ((HZ * n) % fps) as f32 / (HZ * fps) as f32;
            let frame = Frame::new(&sim, offset);
            let view = Camera::new(&sim, CameraMode::Beam).view(&sim);
            r.draw_frame(&gpu, frame, view, Look::default(), &target.view);
            if n < fps || n % (fps / 5) != 0 {
                continue;
            }
            let fx = &r.effects;
            let args = read_buffer::<u32>(&gpu, &fx.crests.arguments, 0, 16)?;
            assert_eq!(args[0], 6);
            assert!((COUNT..TOTAL).contains(&args[1]));
            let extra = args[1] - COUNT;
            peak = peak.max(extra);
            shed += extra;
            let (integral, high) = depth(&gpu, fx)?;
            assert!((0.01..1500.).contains(&high), "out of range {high}");
            strongest = strongest.max(high);
            sum += integral;
            count += 1;
        }
        let mean = sum / f64::from(count);
        eprintln!(
            "{fps} fps · mean {} extra particles, peak {peak} · integrated optical depth {mean:.2}, peak column {strongest:.3}",
            shed / count
        );
        assert!(peak > 100);
        measures.push(mean);

        // Freeze the wave clock. Neither changing the light nor moving
        // the camera may regenerate a drop or alter its flight.
        let particles = primary(&gpu, &r.effects)?;
        assert!(particles.iter().flatten().all(|v| v.is_finite()));
        let view = Camera::new(&sim, CameraMode::Deck).view(&sim);
        let look = Look {
            sun: Some(Sun::Morning),
            ..Default::default()
        };
        r.draw(&gpu, &sim, view, look, &target.view);
        let after = primary(&gpu, &r.effects)?;
        assert_eq!(
            after
                .iter()
                .zip(particles)
                .filter(|(a, b)| **a != *b)
                .count(),
            0
        );
    }
    for m in &measures {
        assert!((0.78..1.22).contains(&(m / measures[2])), "{measures:?}");
    }
    Ok(())
}

#[test]
#[ignore = "requires a compute-capable graphics adapter"]
fn shore_spray_follows_incident_power_and_the_chart() -> anyhow::Result<()> {
    use glam::{Vec3Swizzles, Vec4Swizzles};
    use passage::Order;
    let gpu = Gpu::new(&Gpu::instance(), None)?;
    let mut sim = Simulation::new(Launch::new(Scenario::Race));
    sim.set_deck_water(0, true);
    sim.issue(0, Order::Course(334f32.to_radians()));
    let mut r = Renderer::new(&gpu, [320, 180], OUTPUT, &sim);
    let target = Capture::new(&gpu.device, [320, 180]);
    let mut prev = 0;
    let mut closest = f32::INFINITY;
    let mut low = f32::INFINITY;
    let mut high = 0_f32;
    for seconds in [42.5_f32, 47., 49., 54.] {
        while sim.tick < (seconds * HZ as f32) as u64 {
            sim.step();
            assert!(!sim.grounded);
            closest = closest.min(sim.under_keel().unwrap());
        }
        let surf = sim.surf().unwrap();
        let mut energy = 0.;
        let mut centre = glam::Vec3::ZERO;
        for hit in surf.impacts() {
            energy += hit.power();
            centre += hit.position * hit.power();
        }
        low = low.min(energy);
        high = high.max(energy);
        centre = centre / energy + sim.chart_offset().extend(0.).xzy();
        r.reset();
        let view = Camera::new(&sim, CameraMode::Beam).view(&sim);
        r.draw(&gpu, &sim, view, Look::default(), &target.view);
        let drops = primary(&gpu, &r.effects)?;
        let slots = &drops[118784..];
        let mut output = glam::Vec3::ZERO;
        let mut num = 0;
        for &[p, v, _] in slots {
            if p.w > 0. {
                assert!(p.is_finite() && v.is_finite() && v.y > 0.);
                output += p.xyz();
                num += 1;
            }
        }
        let fraction = num as f32 / slots.len() as f32;
        let gap = (output / num as f32).distance(centre);
        let expected = energy / (energy + 63.);
        eprintln!(
            "Shore {seconds} s, {energy:.2} kW, {num} spray slots, fraction {fraction:.3} vs {expected:.3}, centroid error {gap:.2} m"
        );
        assert!((fraction - expected).abs() < 0.012);
        assert!(gap < 3. && num > 50);
        if seconds == 47. {
            assert!(num < prev / 3);
        }
        prev = num;
        if seconds == 42.5 {
            sim.rebase(glam::DVec2::new(1024., -1024.));
        }
    }
    eprintln!("Course 334°, minimum chart clearance {closest:.2} m");
    assert!(high > low * 4. && (0.55..1.).contains(&closest));
    Ok(())
}

/// The forward edge of a detached jet crosses the eye at 28 s here.
/// Check optical continuity during the crossing and make sure the
/// close-range representation still carries spray past the camera.
#[test]
#[ignore = "requires a compute-capable graphics adapter"]
fn waterline_camera_passes_through_a_breaker() -> anyhow::Result<()> {
    let gpu = Gpu::new(&Gpu::instance(), None)?;
    let size = [512, 288];
    let look = Look {
        no_flash: true,
        ..Look::default()
    };
    let launch = Launch::new(Scenario::Storm);
    let mut r = Renderer::new(&gpu, size, OUTPUT, &Simulation::new(launch));
    let target = Capture::new(&gpu.device, size);
    let mut pixels = Vec::new();
    let mut previous = Vec::new();
    let mut integrals = Vec::new();
    for fps in [20, 30, 60, 120] {
        r.reset();
        let mut sim = Simulation::new(launch);
        sim.set_deck_water(0, true);
        let mut cam = Camera::new(&sim, CameraMode::Beam);
        cam.orbit.x = -203f32.to_radians();
        cam.pan_rate = 2.3f32.to_radians();
        cam.set_zoom(0.89);
        cam.snap(&sim);
        let mut deltas = Vec::new();
        let mut closest = f32::INFINITY;
        let mut integral = 0.;
        for i in 0..3 * fps {
            let tick = 26 * HZ + i * HZ / fps;
            while sim.tick < tick {
                sim.step();
                cam.step(&sim, passage::STEP);
            }
            let fraction = (i * HZ % fps) as f32 / fps as f32;
            let frame = Frame::new(&sim, fraction * passage::STEP);
            let view = cam.view_at(frame);
            r.draw_frame(&gpu, frame, view, look, &target.view);
            if i < fps + fps / 2 || i > 2 * fps + fps / 2 {
                continue;
            }
            target.rgba(&gpu, &mut pixels)?;
            if i > fps + fps / 2 {
                let total: u64 = pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(previous.as_chunks::<4>().0)
                    .map(|(a, b)| (0..3).map(|j| u64::from(a[j].abs_diff(b[j]))).sum::<u64>())
                    .sum();
                deltas.push(total as f64 / (size[0] * size[1] * 3) as f64);
            }
            std::mem::swap(&mut pixels, &mut previous);
            let fx = &r.effects;
            let end = read_buffer::<u32>(&gpu, &fx.crests.arguments, 0, 16)?[1];
            assert!((COUNT..TOTAL).contains(&end));
            let shed = read_buffer::<[Vec4; 3]>(
                &gpu,
                &fx.drops,
                u64::from(COUNT) * 48,
                u64::from(end - COUNT) * 48,
            )?;
            for [p, amount, life] in shed {
                if life.x >= 0. {
                    continue;
                }
                let offset = p.truncate() - view.eye;
                closest = closest.min(offset.length());
                // A centre ray through the same density kernels. The
                // integrated thickness should not scale with refresh rate.
                let x = offset / p.w;
                let z = x.dot((view.target - view.eye).normalize());
                let d2 = (x.length_squared() - z * z).max(0.);
                let u = (0.5 + z / 3.88).clamp(0., 1.);
                integral += amount.w * (-0.5 * d2).exp() * u * u * (3. - 2. * u) / fps as f32;
            }
        }
        deltas.sort_by(f64::total_cmp);
        let median = deltas[deltas.len() / 2];
        let worst = deltas.last().unwrap();
        eprintln!(
            "{fps} Hz, closest parcel {closest:.3} m, central depth integral {integral:.4} s, frame change median {median:.2}, peak {worst:.2}"
        );
        assert!(closest < 1.6 && integral > 0.0001);
        assert!(*worst < median * 3. && *worst < 29.);
        integrals.push(integral);
    }
    for x in &integrals {
        assert!((0.6..1.4).contains(&(x / integrals[2])), "{integrals:?}");
    }
    Ok(())
}
