//! Run with `cargo test --release -p ocean --test pressure -- --ignored --nocapture --test-threads=1`.
#![cfg(feature = "gpu")]
use glam::{Vec2, Vec4};
use half::f16;
use ocean::GpuPressure;
use wgpu::*;

const WIDTH: f32 = 320.;
const SOURCE: u32 = 1024;
const CELL: f32 = WIDTH / SOURCE as f32;

struct Trial {
    device: Device,
    queue: Queue,
    source: Texture,
    ship_waves: GpuPressure,
}

impl Trial {
    fn new() -> Self {
        Self::request(Features::empty())
    }

    fn request(requested: Features) -> Self {
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            required_features: requested & adapter.features(),
            ..Default::default()
        }))
        .unwrap();
        let source = device.create_texture(&TextureDescriptor {
            label: Some("Moving test pressure"),
            size: Extent3d {
                width: SOURCE,
                height: SOURCE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba16Float,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let ship_waves = GpuPressure::new(&device, &source.create_view(&Default::default()), WIDTH);
        println!(
            "{} {}²",
            adapter.get_info().name,
            ship_waves.field().texture().width()
        );
        Self {
            device,
            queue,
            source,
            ship_waves,
        }
    }

    fn step(&mut self, delta: Vec2, dt: f32, reset: bool) {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.ship_waves
            .update(&self.queue, &mut encoder, delta, dt, reset);
        self.queue.submit([encoder.finish()]);
    }

    fn field(&self) -> Vec<Vec4> {
        let texture = self.ship_waves.field().texture();
        let width = texture.width();
        let buffer = self.device.create_buffer(&BufferDescriptor {
            label: Some("Gravity wave readback"),
            size: (width * width * 8) as u64,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 8),
                    rows_per_image: Some(width),
                },
            },
            texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(MapMode::Read, |result| result.unwrap());
        self.device.poll(PollType::wait_indefinitely()).unwrap();
        let bytes = slice.get_mapped_range().unwrap();
        bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|pixel| {
                Vec4::from_array(std::array::from_fn(|i| {
                    f16::from_le_bytes([pixel[2 * i], pixel[2 * i + 1]]).to_f32()
                }))
            })
            .collect()
    }
    // A separable pressure pulse, optionally modulated by a travelling
    // wave carrier. Use a small moving subrectangle to keep uploads cheap.
    fn load(&self, size: u32, offset: Vec2, radius: Vec2, strength: f32, k: f32) {
        let axis = |i| (i as f32 + 0.5 - size as f32 * 0.5) * CELL;
        let profile: Vec<_> = (0..size)
            .map(|i| {
                let x = axis(i) - offset.x;
                strength * (k * x).cos() * (-(x / radius.x).powi(2)).exp()
            })
            .collect();
        let mut stamp = Vec::with_capacity((size * size) as usize);
        for i in 0..size {
            let envelope = (-((axis(i) - offset.y) / radius.y).powi(2)).exp();
            stamp.extend(
                profile
                    .iter()
                    .map(|x| [f16::from_f32(x * envelope).to_bits(), 0, 0, 0]),
            );
        }
        let origin = (SOURCE - size) / 2;
        self.queue.write_texture(
            TexelCopyTextureInfo {
                texture: &self.source,
                mip_level: 0,
                origin: Origin3d {
                    x: origin,
                    y: origin,
                    z: 0,
                },
                aspect: TextureAspect::All,
            },
            bytemuck::cast_slice(&stamp),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8 * size),
                rows_per_image: Some(size),
            },
            Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
        );
    }
}

#[test]
#[ignore = "requires compute hardware"]
fn still_water() {
    let mut trial = Trial::new();
    trial.step(Vec2::ZERO, 1. / 60., true);
    trial.step(Vec2::new(CELL, 0.), 0.1, false);
    assert!(trial.field().iter().all(|p| *p == Vec4::ZERO));
}

fn sample(field: &[Vec4], p: Vec2) -> Vec4 {
    let n = field.len().isqrt();
    let uv = (p / WIDTH + 0.5) * n as f32 - 0.5;
    let [i, j] = uv.as_uvec2().to_array();
    let f = uv.fract();
    let idx = j as usize * n + i as usize;
    field[idx]
        .lerp(field[idx + 1], f.x)
        .lerp(field[idx + n].lerp(field[idx + n + 1], f.x), f.y)
}

#[test]
#[ignore = "requires compute hardware"]
fn free_waves_follow_deep_water_dispersion() {
    let mut trial = Trial::new();
    for wavelength in [5., 21.] {
        let k = std::f32::consts::TAU / wavelength;
        let period = std::f32::consts::TAU / (9.81 * k).sqrt();
        trial.load(768, Vec2::ZERO, Vec2::splat(43.), 1., k);
        trial.step(Vec2::ZERO, 0., true);
        let initial = trial.field();
        let h = sample(&initial, Vec2::ZERO).x;
        let gx = sample(&initial, Vec2::X * (0.25 * wavelength)).z;
        println!(
            "wavelength {wavelength:.2} m, period {period:.3} s, h0 {h:.4} gx {gx:.4} k {k:.4}"
        );
        assert!(h < -0.89 && (gx / k - 1.).abs() < 0.12);
        trial.load(768, Vec2::ZERO, Vec2::ONE, 0., 0.);
        trial.step(Vec2::ZERO, 0.0001, false);
        let dt = period / 80.;
        for quadrant in 1..=4 {
            for _ in 0..20 {
                trial.step(Vec2::ZERO, dt, false);
            }
            let value = sample(&trial.field(), Vec2::ZERO);
            let attenuation =
                (-(0.024 + k * (0.008 + 0.006 * k)) * period * 0.25 * quadrant as f32).exp();
            let predicted = h * attenuation * [0., 0., -1., 0., 1.][quadrant];
            println!(
                "quarter {quadrant} predicted {predicted:.4}, measured h {:.4} v {:.4}",
                value.x, value.y
            );
            assert!((value.x - predicted).abs() < 0.075);
        }
    }
}

#[test]
#[ignore = "requires compute hardware"]
fn half_cell_translation_does_not_smear_the_wave_train() {
    let mut trial = Trial::new();
    let mut run = |step: Vec2| {
        trial.load(128, Vec2::ZERO, Vec2::new(1.0, 1.5), 1., 0.);
        trial.step(Vec2::ZERO, 0., true);
        trial.load(128, Vec2::ZERO, Vec2::ONE, 0., 0.);
        for _ in 0..80 {
            trial.step(step, 1. / 60., false);
        }
        trial.field()
    };
    let fixed = run(Vec2::ZERO);
    let shift = Vec2::new(CELL, -CELL) * 0.5;
    let moving = run(shift);
    let mut worst = 0_f32;
    for i in 0..4096 {
        let p = Vec2::new((i % 64) as f32 - 32., (i / 64) as f32 - 32.) * 0.625;
        let error = sample(&fixed, p) - sample(&moving, p - shift * 80.);
        worst = worst.max(error.abs().max_element());
    }
    println!("fractional translation max error {worst:.6}");
    assert!(worst < 0.0015);
}

#[test]
#[ignore = "requires compute hardware"]
fn diagonal_wake_and_both_slopes_rotate_with_the_hull() {
    let mut trial = Trial::new();
    let mut run = |radius, delta| {
        trial.load(128, Vec2::ZERO, radius, 1., 0.);
        trial.step(Vec2::ZERO, 0., true);
        for _ in 0..240 {
            trial.step(delta, 1. / 60., false);
        }
        trial.field()
    };
    let step = Vec2::new(0.09, -0.15);
    let a = run(Vec2::new(1., 3.), step);
    let b = run(Vec2::new(3., 1.), step.perp());
    let n = a.len().isqrt();
    let mut worst = 0_f32;
    for z in 0..n {
        for x in 0..n {
            let p = a[z * n + x];
            let rotated = Vec4::new(p.x, p.y, -p.w, p.z);
            let err = (b[x * n + n - 1 - z] - rotated).abs();
            assert!(err.is_finite());
            worst = worst.max(err.max_element());
        }
    }
    println!("quarter turn max error {worst:.6}");
    assert!(worst < 0.004);
}

#[test]
#[ignore = "requires compute hardware"]
fn moving_pressure_leaves_a_dispersive_wake() {
    let mut trial = Trial::new();
    for speed in [2., 9.] {
        let dt = 0.05;
        let radius = if speed < 3. {
            Vec2::new(0.50, 0.73)
        } else {
            Vec2::new(3., 2.)
        };
        let mut last = 0.;
        for i in 0..=1200 {
            let x = i as f32 * dt * speed;
            let center = (x / CELL).round() * CELL;
            trial.load(96, Vec2::X * (x - center), radius, 1., 0.);
            trial.step(Vec2::X * (center - last), dt, i == 0);
            last = center;
        }
        let field = trial.field();
        assert!(field.iter().all(|v| v.is_finite()));
        let peak = field.iter().map(|v| v.x.abs()).fold(0., f32::max);
        let lambda = std::f32::consts::TAU * speed * speed / 9.81;
        let rms = |dir| {
            let vals = (0..512)
                .map(|i| {
                    let dist = (0.35 + 1.8 * (i as f32 / 511.)) * lambda;
                    sample(&field, Vec2::X * dist * dir).x.powi(2)
                })
                .sum::<f32>();
            (vals / 512.).sqrt()
        };
        let front = rms(1.);
        let back = rms(-1.);
        // Measure the transverse train a wavelength or more astern to
        // avoid the local bow pressure. For finite-width hulls the near
        // field displaces the first zero crossing.
        let mut crossings = Vec::new();
        let mut last_h = sample(&field, Vec2::ZERO).x;
        for i in 1..=500 {
            let d = CELL * i as f32;
            let h = sample(&field, -Vec2::X * d).x;
            if last_h < 0. && h >= 0. {
                crossings.push(d - CELL * h / (h - last_h));
            }
            last_h = h;
        }
        assert!(crossings.len() >= 3);
        let measured = crossings[2] - crossings[1];
        assert!((measured / lambda - 1.).abs() < 0.08);
        println!(
            "speed {speed:.1} m/s, transverse λ {measured:.2} m vs expected {lambda:.2} m, peak {peak:.4} m, rms forward {front:.4} m aft {back:.4} m"
        );
        assert!(peak > 0.05 && peak < 8. && back > 2. * front);
    }
}

#[test]
#[ignore = "requires compute hardware"]
fn absorbing_fringe_removes_waves_without_wrapping() {
    let mut trial = Trial::new();
    trial.load(128, Vec2::ZERO, Vec2::splat(2.2), 1., 0.);
    trial.step(Vec2::ZERO, 0., true);
    trial.load(128, Vec2::ZERO, Vec2::ONE, 0., 0.);
    // Move the observation window just over one full width. A periodic
    // domain would bring the outgoing pulse back into the centre.
    for _ in 0..180 {
        trial.step(Vec2::X * (6. * CELL), 0.1, false);
    }
    let residual = trial.field().iter().map(|p| p.x.abs()).fold(0., f32::max);
    println!("peak after traversing the domain {residual:.6} m");
    assert!(residual < 0.001);
}

#[test]
#[ignore = "six minutes of continuous GPU forcing"]
fn repeated_pressure_converges_to_a_bounded_wake() {
    let mut trial = Trial::new();
    trial.load(128, Vec2::ZERO, Vec2::new(3., 2.), 1., 0.);
    trial.step(Vec2::ZERO, 0., true);
    let mut steady = || {
        for _ in 0..1800 {
            trial.step(Vec2::X * (3. * CELL), 0.1, false);
        }
        let field = trial.field();
        assert!(field.iter().all(|v| v.is_finite()));
        field
    };
    let early = steady();
    let late = steady();
    let peak = late.iter().map(|p| p.x.abs()).fold(0., f32::max);
    let change = early
        .iter()
        .zip(&late)
        .map(|(a, b)| (a.x - b.x).abs())
        .fold(0., f32::max);
    println!("steady wake peak {peak:.4} m, largest change from 180 to 360 s {change:.5} m");
    assert!((0.25..2.5).contains(&peak) && change < 0.005);

    trial.load(128, Vec2::ZERO, Vec2::ONE, 0., 0.);
    trial.step(Vec2::ZERO, 0., true);
    assert!(trial.field().iter().all(|v| *v == Vec4::ZERO));
}

#[test]
#[ignore = "requires GPU timestamp support"]
fn time_pressure() {
    let mut trial =
        Trial::request(Features::TIMESTAMP_QUERY | Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
    const N: u32 = 480;
    if !trial
        .device
        .features()
        .contains(Features::TIMESTAMP_QUERY_INSIDE_ENCODERS)
    {
        return;
    }
    let queries = trial.device.create_query_set(&QuerySetDescriptor {
        label: Some("Pressure benchmark"),
        ty: QueryType::Timestamp,
        count: N * 2,
    });
    let size = u64::from(N) * 16;
    let buffer = |usage| {
        trial.device.create_buffer(&BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let store = buffer(BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC);
    let read = buffer(BufferUsages::COPY_DST | BufferUsages::MAP_READ);
    trial.load(128, Vec2::ZERO, Vec2::new(4., 2.), 1., 0.);
    for i in 0..N {
        let mut encoder = trial.device.create_command_encoder(&Default::default());
        encoder.write_timestamp(&queries, i * 2);
        trial
            .ship_waves
            .update(&trial.queue, &mut encoder, Vec2::X * CELL, 1. / 30., i == 0);
        encoder.write_timestamp(&queries, i * 2 + 1);
        if i == N - 1 {
            encoder.resolve_query_set(&queries, 0..2 * N, &store, 0);
            encoder.copy_buffer_to_buffer(&store, 0, &read, 0, size);
        }
        trial.queue.submit([encoder.finish()]);
    }
    let slice = read.slice(..);
    slice.map_async(MapMode::Read, |result| result.unwrap());
    trial.device.poll(PollType::wait_indefinitely()).unwrap();
    let bytes = slice.get_mapped_range().unwrap();
    let mut times = bytemuck::cast_slice::<u8, [u64; 2]>(&bytes)
        .iter()
        .map(|[start, end]| {
            end.saturating_sub(*start) as f64 * f64::from(trial.queue.get_timestamp_period()) / 1e6
        })
        .collect::<Vec<_>>();
    let cold = times.remove(0);
    times.sort_by(f64::total_cmp);
    let n = times.len();
    let mean = times.iter().sum::<f64>() / n as f64;
    println!(
        "pressure {N} steps cold {cold:.3}ms, mean {mean:.3}ms, median {:.3}ms, p99 {:.3}ms",
        times[n / 2],
        times[n * 99 / 100]
    );
}
