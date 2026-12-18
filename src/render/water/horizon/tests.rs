use super::*;
use crate::{
    Frame,
    camera::{Camera, CameraMode},
    render::{Look, Renderer, lighting::Globals, readback::OUTPUT},
};
use glam::{Vec2, Vec4, Vec4Swizzles};
use half::f16;
use passage::{Launch, Scenario, Simulation};

/// Independently march the sun ray in 25 cm steps over the measured
/// displacement field. The real-time version takes 18 nonuniform samples.
fn reference(chart: &[Vec4], p: Vec2, height: f32, g: &Globals) -> f32 {
    let mut fraction = 0f32;
    let n = N as usize;
    let smooth = |t: f32| {
        let u = t.clamp(0., 1.);
        u * u * (3. - 2. * u)
    };
    for i in 0..540 {
        let l = 0.84 + i as f32 * 0.25;
        let point = p + g.sun.xz() * (l * N as f32 / g.wake.z);
        let edge = ((point + 0.5) / (N as f32) - 0.5).abs().max_element();
        if edge >= 0.499 {
            break;
        }
        let u = point.fract();
        let j = point.x as usize + point.y as usize * n;
        let a = chart[j].x * (1. - u.x) + chart[j + 1].x * u.x;
        let b = chart[j + n].x * (1. - u.x) + chart[j + n + 1].x * u.x;
        let gap = a * (1. - u.y) + b * u.y - height - l * g.sun.y - 0.046;
        let spread = 0.084 + 0.032 * l;
        let blocked = smooth(0.5 + 0.5 * gap / spread);
        fraction = fraction.max(blocked * smooth((0.499 - edge) / 0.055));
    }
    fraction
}

#[test]
#[ignore = "requires a compute-capable graphics adapter"]
fn displaced_faces_reproduce_height_and_solar_horizon() -> anyhow::Result<()> {
    let gpu = Gpu::new(&Gpu::instance(), None)?;
    let mut r = Renderer::new(
        &gpu,
        [320, 180],
        OUTPUT,
        &Simulation::new(Launch::default()),
    );
    let staging = gpu.device.create_buffer(&BufferDescriptor {
        label: Some("Wave faces and solar paths"),
        size: u64::from(N * N) * 8 * 2,
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    for (sea, beach) in [
        (Scenario::Calm, false),
        (Scenario::Race, false),
        (Scenario::Chop, false),
        (Scenario::Swell, false),
        (Scenario::Storm, false),
        (Scenario::Race, true),
    ] {
        let mut sim = Simulation::new(Launch::new(sea));
        if beach {
            sim.issue(0, passage::Order::Course(26f32.to_radians()));
        }
        for _ in 0..if beach { 70 * passage::HZ } else { 960 } {
            sim.step();
        }
        r.reset();
        let frame = Frame::new(&sim, 0.);
        let view = Camera::new(&sim, CameraMode::Beam).view(&sim);
        let mut g = r.globals(frame, view, Look::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        r.waves(&gpu, &mut encoder, frame);
        r.update_wake(&gpu, &mut encoder, frame, &mut g);
        gpu.queue
            .write_buffer(&r.world.globals, 0, bytemuck::bytes_of(&g));
        r.water.horizon.update(&mut encoder, &r.world, &r.wake);
        let texture = r.water.horizon.view.texture();
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &staging,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(8 * N),
                    rows_per_image: Some(N),
                },
            },
            texture.size(),
        );
        gpu.queue.submit([encoder.finish()]);
        let slice = staging.slice(..);
        slice.map_async(MapMode::Read, |r| r.unwrap());
        gpu.wait()?;
        let chart: Vec<Vec4> = slice
            .get_mapped_range()?
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| Vec4::from_array(bytemuck::pod_read_unaligned::<[f16; 4]>(b).map(f16::to_f32)))
            .collect();
        staging.unmap();
        let (faces, light) = chart.split_at((N * N) as usize);
        assert!(
            faces
                .iter()
                .all(|x| x.is_finite() && (0. ..=1.).contains(&x.w))
        );
        assert!(
            light
                .iter()
                .all(|x| x.min_element() >= 0. && x.max_element() <= 1. && x.is_finite())
        );
        let mut sum = 0f64;
        let mut peak = 0f32;
        let mut blocked = 0.;
        let mut err = 0.;
        let mut observed = 0;
        let mut change = 0_f64;
        let stride = if beach { 1 } else { 6 };
        let tide = sim.weather().tide;
        for i in (0..N).step_by(stride) {
            for j in (0..N).step_by(stride) {
                let p = Vec2::new(i as f32, j as f32);
                let delta = ((p + 0.5) / (N as f32) - 0.5) * g.wake.z;
                // Avoid the flagship's pressure footprint. The hull
                // probes also omit the short wind ripples of band 3.
                let xz = g.wake.xy() + delta;
                if beach {
                    if delta.length() < 20.
                        || delta.abs().max_element() > 55.
                        || (passage::bay::ground(xz - sim.chart_offset()) - tide).abs() > 1.
                    {
                        continue;
                    }
                } else if delta.length() < 36. || delta.abs().max_element() > 118. {
                    continue;
                }
                let k = (i + j * N) as usize;
                let h = faces[k].x;
                let surface = sim.sample_water(0, xz).height;
                if beach {
                    change += f64::from(surface - sim.ocean.sample(xz).height).powi(2);
                }
                let difference = (surface - h).abs();
                sum += f64::from(difference).powi(2);
                peak = peak.max(difference);
                let expected = reference(faces, p, h, &g);
                blocked += expected;
                err += (light[k].x - expected).abs();
                observed += 1;
            }
        }
        let rms = (sum / f64::from(observed)).sqrt();
        let avg = err / observed as f32;
        eprintln!(
            "{sea:?} · {observed} probes, height RMS {rms:.4} m, peak {peak:.3} m · mean occlusion {:.4}, absolute error {avg:.4}",
            blocked / observed as f32
        );
        assert!(rms < 0.08 && avg < 0.012);
        if beach {
            let shore = (change / f64::from(observed)).sqrt();
            eprintln!("Run-up against spectrum, RMS {shore:.3} m");
            assert!(observed > 100 && shore > 0.1 && rms < 0.02);
        }
        if matches!(sea, Scenario::Swell | Scenario::Storm) {
            assert!(blocked / observed as f32 > 0.025);
        }
    }
    Ok(())
}
