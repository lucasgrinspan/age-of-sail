//! Explicit hardware verification. Run with:
//! cargo test --release -p ocean --test gpu -- --ignored --nocapture
#![cfg(feature = "gpu")]

use glam::{DVec2, Vec2, Vec4, Vec4Swizzles};
use half::f16;
use ocean::{GpuOcean, LENGTHS, Ocean, SeaState};

const N: usize = 256;
const CELLS: usize = N * N;

fn read(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::TextureView) -> Vec<Vec4> {
    let t = texture.texture();
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Test readback"),
        size: (CELLS * 4 * 8) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        t.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(N as u32 * 8),
                rows_per_image: Some(N as u32),
            },
        },
        t.size(),
    );
    queue.submit([encoder.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |result| result.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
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

fn interpolate(texels: &[Vec4], band: usize, xz: Vec2) -> Vec4 {
    let q = xz * (N as f32 / LENGTHS[band]) - 0.5;
    let base = q.floor();
    let x = base.x as i32;
    let z = base.y as i32;
    let f = q - base;
    let at =
        |x: i32, z: i32| texels[band * CELLS + (z as usize & (N - 1)) * N + (x as usize & (N - 1))];
    at(x, z)
        .lerp(at(x + 1, z), f.x)
        .lerp(at(x, z + 1).lerp(at(x + 1, z + 1), f.x), f.y)
}

fn check_frame(ocean: &Ocean, d: &[Vec4], s: &[Vec4]) {
    assert!(d.iter().chain(s).all(|v| v.is_finite()));
    for (i, layer) in s.as_chunks::<CELLS>().0.iter().enumerate() {
        let displacement = &d[i * CELLS..(i + 1) * CELLS];
        let rms = |values: &[Vec4], f: fn(&Vec4) -> f32| {
            (values.iter().map(f).sum::<f32>() / CELLS as f32).sqrt()
        };
        let height = rms(displacement, |v| v.y * v.y);
        let slope = rms(layer, |v| v.xy().length_squared());
        let compression = rms(layer, |v| v.w * v.w);
        let breaking = displacement.iter().map(|v| v.w).sum::<f32>() * 100.0 / CELLS as f32;
        let foam = layer.iter().map(|v| v.z).sum::<f32>() * 100.0 / CELLS as f32;
        println!(
            "layer {i} rms height {height:.4}m slope {slope:.4} 1-J {compression:.4} breaking {breaking:.3}% foam {foam:.3}%"
        );
        assert!((0.0..=100.01).contains(&foam) && foam + 0.01 >= breaking);
    }
    let mut squared = 0.0;
    let mut worst = 0.0f32;
    let tide = ocean.weather(Vec2::ZERO).tide;
    for i in 0..4096 {
        let p = Vec2::new((i % 64) as f32 - 32.0, (i / 64) as f32 - 32.0) * 19.37;
        let displacement = interpolate(d, 0, p) + interpolate(d, 1, p);
        // Move a material point to its world location before sampling the CPU
        // inverse. Include even the neighbourhood of steep breaking crests.
        let cpu = ocean.sample(p + displacement.xz());
        let diff = (cpu.height - tide - displacement.y).abs();
        squared += diff * diff;
        worst = worst.max(diff);
    }
    let rmse = (squared / 4096.0).sqrt();
    println!("CPU vs GPU low-band height RMSE {rmse:.5}m (max {worst:.4}m)");
    assert!(rmse < 0.05, "out-of-sync displacement: {rmse:.4} m");
}

#[test]
#[ignore = "requires an adapter supporting compute shaders"]
fn shader_and_buoyancy_share_crests() {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    println!("Ocean adapter: {}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let mut ocean = Ocean::new(SeaState::calm(), 42);
    let mut gpu = GpuOcean::new(&device, &ocean);
    let mut render = |ocean: &Ocean| {
        let mut encoder = device.create_command_encoder(&Default::default());
        gpu.update(&queue, &mut encoder, ocean);
        queue.submit([encoder.finish()]);
        let d = read(&device, &queue, gpu.displacement());
        let s = read(&device, &queue, gpu.surface());
        check_frame(ocean, &d, &s);
    };
    for (label, state) in [
        ("glass", SeaState::calm()),
        ("chop", SeaState::chop()),
        ("swell", SeaState::swell()),
        ("storm", SeaState::storm()),
    ] {
        println!("{label}");
        ocean = Ocean::new(state, 42);
        ocean.advance(7.36);
        render(&ocean);
    }
    println!("normal animation frame");
    ocean.advance(1.0 / 60.0);
    render(&ocean);
    println!("part-way through a squall");
    ocean.transition(SeaState::chop(), 12.0);
    ocean.advance(6.15);
    render(&ocean);
    println!("a day later, after rebasing the GPU phases");
    ocean.advance(86_400.0);
    render(&ocean);
    println!("aligned swell packets and 54 knot wind, above the strain limit");
    ocean = Ocean::new(SeaState::chop(), 42);
    ocean.advance(10.);
    ocean.transition(
        SeaState {
            wind: Vec2::new(26.83342, 7.1899924),
            fetch: 300_000.,
            exposure: 1.1,
            swell: [(11., 10.5), (6., 7.7000003)].map(|(height, period)| ocean::Swell {
                height,
                period,
                direction: Vec2::Y,
                ..ocean::Swell::NONE
            }),
            sharpness: 1.7,
            whitecaps: 1.45,
            ..SeaState::storm()
        },
        5.,
    );
    ocean.advance(51.91667);
    render(&ocean);
}

#[test]
#[ignore = "requires an adapter supporting compute shaders"]
fn rebases_preserve_all_bands_and_foam_while_paused_and_advancing() {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let mut ocean = Ocean::new(SeaState::storm(), 42);
    let anchor = DVec2::new(19_337_512.875, -17_202_163.375);
    ocean.set_origin(anchor);
    let mut fixed = GpuOcean::new(&device, &ocean);
    let mut moving = GpuOcean::new(&device, &ocean);
    let draw = |gpu: &mut GpuOcean, water: &Ocean| {
        let mut encoder = device.create_command_encoder(&Default::default());
        gpu.update(&queue, &mut encoder, water);
        queue.submit([encoder.finish()]);
        [
            read(&device, &queue, gpu.displacement()),
            read(&device, &queue, gpu.surface()),
        ]
    };
    // Match exact texel centres on one layer at a time, even far from
    // the original patch. Other layers undergo fractional translations.
    let shift = |length: f32| {
        let length = f64::from(length);
        let repeats = (26_000_000.0 / length).floor();
        (DVec2::new(-repeats, repeats) + DVec2::new(73., -49.) / N as f64) * length
    };
    let compare = |band: usize, a: &[Vec<Vec4>; 2], b: &[Vec<Vec4>; 2]| {
        let mut error = [Vec4::ZERO; 2];
        for i in 0..CELLS {
            let x = (i % N + 73) % N;
            let z = (i / N + N - 49) % N;
            for (channel, worst) in error.iter_mut().enumerate() {
                let reference = a[channel][band * CELLS + z * N + x];
                let shifted = b[channel][band * CELLS + i];
                *worst = worst.max((reference - shifted).abs());
            }
        }
        println!("Rebased band {band} max displacement / surface errors {error:?}");
        assert!(error[0].xyz().max_element() < 0.009);
        assert!(error[1].xy().max_element() < 0.012);
        assert!(error[0].w < 0.01 && error[1].z < 0.01);
        assert!(error[1].w < 0.002);
    };
    ocean.advance(86_910.);
    ocean.transition(SeaState::calm(), 5.0);
    ocean.advance(1.99);
    let reference = draw(&mut fixed, &ocean);
    draw(&mut moving, &ocean);
    let breaking =
        |maps: &[Vec<Vec4>; 2]| maps[0][..CELLS].iter().map(|v| v.w).sum::<f32>() / CELLS as f32;
    // Rebase without a time step after history reconstruction.
    for (band, length) in LENGTHS.into_iter().enumerate() {
        ocean.set_origin(anchor + shift(length));
        let maps = draw(&mut moving, &ocean);
        check_frame(&ocean, &maps[0], &maps[1]);
        compare(band, &reference, &maps);
        // Sub-texel shifts on the long wave band should not suddenly
        // trigger new breaking all along an existing crest.
        assert!((breaking(&maps) - breaking(&reference)).abs() < 0.0025);
    }
    ocean.set_origin(anchor);
    let restored = draw(&mut moving, &ocean);
    assert!(
        restored == reference,
        "paused rebases altered the foam history"
    );

    // Cross the 512 s phase boundary on the tick the frame moves.
    ocean.advance(1.0 / 60.0);
    let reference = draw(&mut fixed, &ocean);
    ocean.set_origin(anchor + shift(LENGTHS[1]));
    let maps = draw(&mut moving, &ocean);
    compare(1, &reference, &maps);
    check_frame(&ocean, &maps[0], &maps[1]);
    // Calm air arrives first. The inherited long train must remain
    // registered with the hull both before and after another interruption.
    ocean.advance(3.1);
    let maps = draw(&mut moving, &ocean);
    check_frame(&ocean, &maps[0], &maps[1]);
    assert!(maps[0][..CELLS].iter().any(|v| v.y.abs() > 1.));
    ocean.transition(SeaState::swell(), 4.);
    ocean.advance(0.23);
    ocean.set_origin(anchor + DVec2::new(489.635, -346.325));
    let maps = draw(&mut moving, &ocean);
    check_frame(&ocean, &maps[0], &maps[1]);
}

#[test]
#[ignore = "requires an adapter supporting compute shaders"]
fn crest_coverage_is_stable_across_skips_and_frame_rates() {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let mut gpu = GpuOcean::new(&device, &Ocean::new(SeaState::storm(), 42));
    let mut coverage = |fps: u32| {
        let mut ocean = Ocean::new(SeaState::storm(), 42);
        let frames = (6 * fps).max(1);
        for _ in 0..frames {
            ocean.advance(6.0 / frames as f32);
            let mut encoder = device.create_command_encoder(&Default::default());
            gpu.update(&queue, &mut encoder, &ocean);
            queue.submit([encoder.finish()]);
        }
        let s = read(&device, &queue, gpu.surface());
        let mean = s.iter().map(|v| v.z).sum::<f32>() / CELLS as f32;
        let dense = s.iter().filter(|v| v.z > 0.85).count() as f32 / CELLS as f32;
        assert!(s.iter().all(|v| (0.0..=1.0).contains(&v.z)));
        println!(
            "cadence {fps} Hz (zero = jump), summed band coverage {mean:.5}, dense {dense:.5}"
        );
        assert!((0.24..0.4).contains(&mean));
        assert!((0.01..0.075).contains(&dense));
        mean
    };
    let reference = coverage(60);
    let skipped = coverage(0);
    let sparse = coverage(24);
    assert!((skipped - reference).abs() < 0.025);
    assert!((sparse - reference).abs() < 0.012);
}

#[test]
#[ignore = "performance measurement; requires adapter timestamp queries"]
fn time_ocean_compute() {
    use wgpu::{BufferUsages as B, Features};
    const FRAMES: u32 = 360;
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let required_features = Features::TIMESTAMP_QUERY | Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    if !adapter.features().contains(required_features) {
        println!(
            "No encoder timestamp queries on {}",
            adapter.get_info().name
        );
        return;
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features,
        ..Default::default()
    }))
    .unwrap();
    let mut ocean = Ocean::new(SeaState::storm(), 42);
    let mut gpu = GpuOcean::new(&device, &ocean);
    let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("Ocean timing"),
        ty: wgpu::QueryType::Timestamp,
        count: FRAMES * 2,
    });
    let size = u64::from(FRAMES) * 16;
    let storage = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Ocean timings"),
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let result = storage(B::COPY_SRC | B::QUERY_RESOLVE);
    let buffer = storage(B::COPY_DST | B::MAP_READ);
    for i in 0..FRAMES {
        ocean.advance(1.0 / 60.0);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.write_timestamp(&queries, 2 * i);
        gpu.update(&queue, &mut encoder, &ocean);
        encoder.write_timestamp(&queries, 2 * i + 1);
        if i == FRAMES - 1 {
            encoder.resolve_query_set(&queries, 0..2 * FRAMES, &result, 0);
            encoder.copy_buffer_to_buffer(&result, 0, &buffer, 0, size);
        }
        queue.submit([encoder.finish()]);
    }
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = slice.get_mapped_range().unwrap();
    let mut times = bytemuck::cast_slice::<u8, [u64; 2]>(&bytes)
        .iter()
        .map(|[a, b]| b.saturating_sub(*a) as f64 * f64::from(queue.get_timestamp_period()) / 1e6)
        .collect::<Vec<_>>();
    let initial = times.remove(0);
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let median = times[times.len() / 2];
    let p99 = times[times.len() * 99 / 100];
    println!(
        "{} ocean GPU, cold {initial:.3}ms, mean {mean:.3}ms, median {median:.3}ms, p99 {p99:.3}ms",
        adapter.get_info().name
    );
}
