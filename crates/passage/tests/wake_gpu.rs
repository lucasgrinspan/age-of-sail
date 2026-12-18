//! Compare an actual brig/cutter crossing against the visible 1024² solve.
//! cargo test --release -p passage --features wake-reference --test wake_gpu -- --ignored --nocapture
#![cfg(feature = "wake-reference")]

use glam::{DVec2, Vec2, Vec3Swizzles, Vec4, Vec4Swizzles};
use half::f16;
use ocean::GpuPressure;
use passage::{HZ, Launch, STEP, Scenario, Simulation, wakes::Footprint};
use wgpu::*;

const N: u32 = 1024;
const WIDTH: f32 = 320.;
const DX: f32 = WIDTH / N as f32;
// The brig and full pressure footprint fit in this rectangle. Outside it
// the source remains zero. The propagated field still spans 320 m.
const BOX: u32 = 256;

#[derive(Default)]
struct Comparison {
    signal: Vec4,
    difference: Vec4,
    product: f32,
    cpu_height: f32,
    count: u32,
}

impl Comparison {
    fn compare(&mut self, gpu: &[u8], point: Vec2, center: Vec2, sim: &Simulation) {
        let q = (point - center) / DX + (N as f32 - 1.) * 0.5;
        assert!(q.min_element() >= 0. && q.max_element() < N as f32 - 1.);
        let base = q.floor();
        let f = q - base;
        let i = (base.x as usize + N as usize * base.y as usize) * 8;
        let read = |offset: usize| {
            Vec4::from_array(std::array::from_fn(|channel| {
                let k = i + 8 * offset + channel * 2;
                f16::from_le_bytes([gpu[k], gpu[k + 1]]).to_f32()
            }))
        };
        let value = read(0)
            .lerp(read(1), f.x)
            .lerp(read(N as usize).lerp(read(N as usize + 1), f.x), f.y);
        let wake = sim.wake_sample(0, point);
        let slope = -wake.normal.xz() / wake.normal.y;
        let cpu = Vec4::new(wake.height, wake.velocity.y, slope.x, slope.y);
        let error = value - cpu;
        self.signal += value * value;
        self.product += value.x * cpu.x;
        self.cpu_height += cpu.x * cpu.x;
        self.difference += error * error;
        self.count += 1;
    }

    fn check(&self, name: &str) {
        let rms = (self.signal / self.count as f32).powf(0.5);
        let error = (self.difference / self.count as f32).powf(0.5);
        let correlation = self.product / (self.cpu_height * self.signal.x).sqrt();
        println!(
            "{name}, {} samples. GPU RMS h {:.4} m, v {:.4} m/s, slope {:.4}. CPU error {:.4} m, {:.4} m/s, slope {:.4}, height correlation {:.3}",
            self.count,
            rms.x,
            rms.y,
            rms.zw().length(),
            error.x,
            error.y,
            error.zw().length(),
            correlation
        );
        assert!(rms.x > 0.02 && correlation > 0.9);
        assert!(error.x < 0.055 && error.y < 0.21 && error.zw().length() < 0.075);
    }
}

#[test]
#[ignore = "requires graphics hardware and a 20 s crossing"]
fn crossing_matches_dispersive_gpu_wake() {
    let instance = Instance::new(InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    println!("Adapter {}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let source = device.create_texture(&TextureDescriptor {
        label: Some("Brig pressure"),
        size: Extent3d {
            width: N,
            height: N,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba16Float,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut field = GpuPressure::new(&device, &source.create_view(&Default::default()), WIDTH);
    let readback = device.create_buffer(&BufferDescriptor {
        label: Some("GPU wake readback"),
        size: u64::from(N * N * 8),
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut sim = Simulation::new_at(
        Launch::new(Scenario::Crossing),
        DVec2::new(18_214_672.75, -24_907_111.125),
    );
    sim.set_wakes(true);
    let mut abeam = Comparison::default();
    let mut aft = Comparison::default();
    let mut crossing = Comparison::default();
    let mut stamp = vec![[0u16; 4]; (BOX * BOX) as usize];
    let mut last = DVec2::ZERO;
    // The reference contains only the brig. Sampling the CPU field for
    // target zero excludes the cutter, testing actual self-wake rejection.
    for tick in 0..=20 * HZ {
        if tick > 0 {
            sim.step();
        }
        if tick == 14 * HZ {
            sim.rebase(sim.ocean.origin() + DVec2::new(97., -148.));
        }
        let brig = &sim.ships()[1];
        let footprint = Footprint::new(brig, brig.position, brig.orientation, &sim.ocean);
        let frame = sim.ocean.origin() - sim.ocean.drift();
        let absolute =
            ((footprint.center.as_dvec2() + frame) / f64::from(DX)).round() * f64::from(DX);
        let center = (absolute - frame).as_vec2();
        for (i, pixel) in stamp.iter_mut().enumerate() {
            let x = (i as u32 % BOX) as f32;
            let z = (i as u32 / BOX) as f32;
            let local = center + (Vec2::new(x, z) - (BOX as f32 - 1.) * 0.5) * DX;
            pixel[0] = f16::from_f32(footprint.pressure_at(local)).to_bits();
        }
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &source,
                mip_level: 0,
                origin: Origin3d {
                    x: (N - BOX) / 2,
                    y: (N - BOX) / 2,
                    z: 0,
                },
                aspect: TextureAspect::All,
            },
            bytemuck::cast_slice(&stamp),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(BOX * 8),
                rows_per_image: Some(BOX),
            },
            Extent3d {
                width: BOX,
                height: BOX,
                depth_or_array_layers: 1,
            },
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        field.update(
            &queue,
            &mut encoder,
            (absolute - last).as_vec2(),
            STEP,
            tick == 0,
        );
        last = absolute;
        // A stride coprime to the wake update interval covers every age
        // of the between-keyframe prediction.
        let capture = tick >= 5 * HZ && tick.is_multiple_of(9);
        if capture {
            let texture = field.field().texture();
            encoder.copy_texture_to_buffer(
                texture.as_image_copy(),
                TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(N * 8),
                        rows_per_image: Some(N),
                    },
                },
                texture.size(),
            );
        }
        queue.submit([encoder.finish()]);
        if !capture {
            continue;
        }
        let slice = readback.slice(..);
        slice.map_async(MapMode::Read, |r| r.unwrap());
        device.poll(PollType::wait_indefinitely()).unwrap();
        let bytes = slice.get_mapped_range().unwrap();
        let f = footprint.forward;
        let point = |x: f32, z: f32| footprint.center + f * x + f.perp() * z;
        for i in 0..=40 {
            let t = i as f32 / 40.;
            for side in [-1., 1.] {
                for distance in [1.5, 3., 4.5] {
                    let p = point(
                        (t - 0.5) * footprint.length,
                        side * (0.5 * footprint.beam + distance),
                    );
                    abeam.compare(&bytes, p, center, &sim);
                }
            }
            let d = 25. + 80. * t;
            for j in -12..=12 {
                let p = point(-d, (0.37 * d + 6.) * j as f32 / 12.);
                aft.compare(&bytes, p, center, &sim);
            }
        }
        if tick >= 11 * HZ {
            crossing.compare(&bytes, sim.player().position.xz(), center, &sim);
        }
        drop(bytes);
        readback.unmap();
    }
    abeam.check("Abeam 1.5 to 4.5 m outside the beam");
    aft.check("Astern 25 to 105 m");
    crossing.check("Along cutter track");
}
