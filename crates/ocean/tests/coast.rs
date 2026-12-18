use glam::{DVec2, Vec2};
use ocean::{Coast, Ocean, SeaState, Swell, Tide};
use std::{sync::LazyLock, time::Instant};

const WIDTH: f32 = 1280.;
static ISLAND: LazyLock<Coast> = LazyLock::new(|| {
    let t = Instant::now();
    let atlas = Coast::new(DVec2::ZERO, WIDTH, |p| {
        ((p.distance(Vec2::new(-130., 0.)) - 112.) * 0.45).min(22.)
    });
    println!("chart bake {:.2} ms", t.elapsed().as_secs_f64() * 1000.);
    atlas
});

fn train(dir: Vec2, period: f32) -> SeaState {
    SeaState {
        swell: [
            Swell {
                height: 2.8,
                period,
                direction: dir,
                spread: 0.14,
                bandwidth: 0.16,
            },
            Swell::NONE,
        ],
        wind: Vec2::ZERO,
        current: Vec2::ZERO,
        tide: Tide::NONE,
        sharpness: 1.,
        ..SeaState::calm()
    }
}

fn tidal() -> SeaState {
    let mut state = train(Vec2::X, 8.2);
    state.tide = Tide {
        amplitude: 1.68,
        period: 180.,
        phase: 0.6,
        flood: Vec2::new(-0.12, -1.37),
    };
    state
}

#[test]
fn chart_joins_offshore_and_retains_phase_through_interruptions() {
    let center = DVec2::new(-17_825_523.131, 7_522_573.293);
    let mut sea = Ocean::new(tidal(), 137);
    sea.set_origin(center);
    sea.set_coast(Some(ISLAND.at(center)));
    assert_eq!(sea.coast().unwrap().center(), center);
    let points = [
        Vec2::new(-494., 52.),
        Vec2::new(79., 10.),
        Vec2::new(230., 331.),
        Vec2::new(-99., -245.),
        Vec2::new(618., 17.),
        Vec2::new(120., -534.),
        Vec2::new(821., 17.),
        Vec2::new(-55., -990.),
    ];
    for target in [SeaState::swell(), SeaState::storm(), SeaState::chop()] {
        sea.advance(3.6);
        let before = points.map(|p| sea.sample(p));
        sea.transition(target, 12.);
        for (p, b) in points.into_iter().zip(before) {
            let a = sea.sample(p);
            assert!(
                (a.height - b.height).abs() < 0.003,
                "retarget {p}: {a:?} vs {b:?}"
            );
        }
        let before = points.map(|p| sea.sample(p));
        let offset = DVec2::new(432.007, -871.317);
        sea.set_origin(center + offset);
        for (p, b) in points.into_iter().zip(before) {
            let a = sea.sample((p.as_dvec2() - offset).as_vec2());
            assert!(
                (a.height - b.height).abs() < 0.001,
                "translation {p}: {a:?} vs {b:?}"
            );
            assert!(a.velocity.distance(b.velocity) < 0.005);
            assert!(a.normal.distance(b.normal) < 0.005);
        }
        sea.set_origin(center);
    }
    let before = points.map(|p| sea.sample(p));
    sea.set_coast(None);
    assert!(sea.coast().is_none());
    for (p, b) in points.into_iter().zip(before).skip(6) {
        let a = sea.sample(p);
        assert_eq!(a.height, b.height);
        assert_eq!(a.velocity, b.velocity);
        assert_eq!(a.normal, b.normal);
    }
}

#[test]
fn chart_velocity_follows_crest_motion_through_flood_and_ebb() {
    let mut state = tidal();
    state.swell[0].height = 1.6;
    // Cross both ends of the propagation table and both slack tides.
    state.tide.amplitude = 2.75;
    state.tide.period = 32.;
    let mut ocean = Ocean::new(state, 7);
    ocean.set_coast(Some(ISLAND.clone()));
    let points = [
        Vec2::new(-267., 2.),
        Vec2::new(38., -35.),
        Vec2::new(536., 131.),
        Vec2::new(130., 183.),
    ];
    let dt = 1. / 60.;
    let mut previous = points.map(|p| ocean.sample(p));
    ocean.advance(dt);
    let mut now = points.map(|p| ocean.sample(p));
    let mut err = 0.;
    let mut worst = 0_f32;
    let n = 1920;
    for _ in 0..n {
        ocean.advance(dt);
        let next = points.map(|p| ocean.sample(p));
        for i in 0..points.len() {
            let sample = now[i];
            // Kinematic surface condition at a fixed Eulerian point.
            let rate = sample.normal.dot(sample.velocity) / sample.normal.y;
            let difference = (next[i].height - previous[i].height) / (2. * dt) - rate;
            err += difference * difference;
            worst = worst.max(difference.abs());
        }
        previous = now;
        now = next;
    }
    let rms = (err / (points.len() * n) as f32).sqrt();
    println!("Surface-rate error RMS {rms:.4}, peak {worst:.4} m/s");
    assert!(rms < 0.01 && worst < 0.12);
}

#[test]
fn a_flat_deep_chart_preserves_crossing_families() {
    let chart = Coast::new(DVec2::ZERO, WIDTH, |_| 48.);
    let mut local = Ocean::new(SeaState::chop(), 844);
    let mut offshore = Ocean::new(SeaState::chop(), 844);
    local.set_coast(Some(chart));
    for sea in [SeaState::swell(), SeaState::chop(), tidal()] {
        for water in [&mut local, &mut offshore] {
            water.transition(sea, 8.);
            water.advance(5.3);
        }
        for i in 0..512 {
            let p = Vec2::new((i * 617 % 1200) as f32, (i * 821 % 1200) as f32) - 600.;
            let a = local.sample(p);
            let b = offshore.sample(p);
            assert!(
                (a.height - b.height).abs() < 0.001,
                "flat chart {p}: {a:?} vs {b:?}"
            );
            assert!(a.velocity.distance(b.velocity) < 0.002);
        }
    }
}

#[test]
fn headland_protects_the_lee_until_the_train_turns() {
    let chart = ISLAND.clone();
    let mut ocean = Ocean::new(train(Vec2::X, 8.), 42);
    ocean.set_coast(Some(chart));
    let windward = Vec2::new(-388., 0.);
    let lee = Vec2::new(95., 0.);
    for direction in [Vec2::X, Vec2::NEG_X, Vec2::Y] {
        ocean.transition(train(direction, 8.), 0.);
        let mut variance = Vec2::ZERO;
        for _ in 0..240 {
            ocean.advance(0.25);
            let h = Vec2::new(ocean.sample(windward).height, ocean.sample(lee).height);
            variance += h * h;
        }
        let hs = Vec2::new(variance.x.sqrt(), variance.y.sqrt()) * (4. / 240f32.sqrt());
        println!("direction {direction} Hs west,east {hs}");
        if direction.x > 0. {
            assert!(hs.y < 0.60 * hs.x);
        }
        if direction.x < 0. {
            assert!(hs.x < 0.60 * hs.y);
        }
        if direction.y > 0. {
            assert!(hs.min_element() > 1.);
        }
    }
}

#[test]
#[ignore = "timing test, use --release -- --ignored --nocapture"]
fn time_chart() {
    use std::hint::black_box;
    let chart = ISLAND.clone();
    let mut ocean = Ocean::new(SeaState::chop(), 42);
    let start = Instant::now();
    ocean.set_coast(Some(chart));
    println!("attach {:.3} ms", start.elapsed().as_secs_f64() * 1000.);
    for state in [SeaState::storm(), SeaState::swell(), SeaState::calm()] {
        let t = Instant::now();
        ocean.transition(state, 5.);
        println!("front {:.3} ms", t.elapsed().as_secs_f64() * 1000.);
        let mut update = Vec::new();
        let mut queries = Vec::new();
        for j in 0..240 {
            let start = Instant::now();
            ocean.advance(1. / 60.);
            let probe = Instant::now();
            for i in 0..26 {
                let p = Vec2::new(20. + j as f32 * 0.14, (i as f32 - 13.) * 0.7);
                black_box(ocean.sample(p));
            }
            update.push((probe - start).as_secs_f64() * 1000.);
            queries.push(probe.elapsed().as_secs_f64() * 1000.);
        }
        for (name, mut times) in [("update", update), ("26 probes", queries)] {
            times.sort_by(f64::total_cmp);
            let n = times.len();
            println!(
                "{name} mean {:.4}ms p50 {:.4} p99 {:.4}",
                times.iter().sum::<f64>() / n as f64,
                times[n / 2],
                times[n * 99 / 100]
            );
        }
    }
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "performance measurement, requires timestamp queries"]
fn time_coastal_compute() {
    use ocean::{GpuCoast, GpuOcean};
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
    ocean.set_coast(Some(ISLAND.clone()));
    let mut coast = GpuCoast::new(&device, &gpu);
    let mut cpu = Vec::new();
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
        gpu.present(&queue, &mut encoder, &ocean, 0.007);
        encoder.write_timestamp(&queries, 2 * i);
        let t = Instant::now();
        coast.present(&queue, &mut encoder, &ocean, 0.007);
        cpu.push(t.elapsed().as_secs_f64() * 1000.);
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
    cpu.sort_by(f64::total_cmp);
    println!(
        "Coastal CPU encode median {:.4} ms, p99 {:.4} ms",
        cpu[cpu.len() / 2],
        cpu[99 * cpu.len() / 100]
    );
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let median = times[times.len() / 2];
    let p99 = times[times.len() * 99 / 100];
    println!(
        "{} coastal GPU, cold {initial:.3}ms, mean {mean:.3}ms, median {median:.3}ms, p99 {p99:.3}ms",
        adapter.get_info().name
    );
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "requires an adapter supporting compute"]
fn chart_probes_match_the_rendered_crest_across_a_rebase() {
    use glam::{Vec4, Vec4Swizzles};
    use ocean::{GpuCoast, GpuOcean};
    use wgpu::{BufferUsages as B, *};
    let instance = Instance::new(InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let center = DVec2::new(17_321_098.123, -32_654_019.875);
    let mut ocean = Ocean::new(tidal(), 42);
    ocean.set_origin(center);
    ocean.set_coast(Some(ISLAND.at(center)));
    let mut waves = GpuOcean::new(&device, &ocean);
    let mut coast = GpuCoast::new(&device, &waves);
    let size = GpuCoast::SIZE;
    let buffer = device.create_buffer(&BufferDescriptor {
        label: Some("Read coastal maps"),
        size: u64::from(size * size * 4 * 8),
        usage: B::COPY_DST | B::MAP_READ,
        mapped_at_creation: false,
    });
    for j in 0..5 {
        match j {
            1 => ocean.transition(SeaState::storm(), 10.),
            2 => ocean.set_origin(center + DVec2::new(-365.255, 422.344)),
            4 => ocean.transition(SeaState::chop(), 3.),
            _ => {}
        }
        ocean.advance([4.8, 3., 0., 15., 0.7][j]);
        let mut encoder = device.create_command_encoder(&Default::default());
        let prediction = if j == 4 { 0.013 } else { 0. };
        waves.present(&queue, &mut encoder, &ocean, prediction);
        coast.present(&queue, &mut encoder, &ocean, prediction);
        let t = coast.view().texture();
        encoder.copy_texture_to_buffer(
            t.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size * 8),
                    rows_per_image: Some(size),
                },
            },
            t.size(),
        );
        queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(MapMode::Read, |r| r.unwrap());
        device.poll(PollType::wait_indefinitely()).unwrap();
        let bytes = slice.get_mapped_range().unwrap();
        let at = |i: u32, k: u32| {
            let base = ((i + k * size * size) * 8) as usize;
            Vec4::from_array(std::array::from_fn(|i| {
                let p = base + 2 * i;
                half::f16::from_le_bytes([bytes[p], bytes[p + 1]]).to_f32()
            }))
        };
        let mut sq = 0.;
        let mut worst = 0f32;
        let mut slopes = 0.;
        let mut n = 0.;
        let mut foam = 0.;
        let mut breaking = 0.;
        ocean.advance(prediction);
        let origin = (center - ocean.origin()).as_vec2();
        let tide = ocean.weather(Vec2::ZERO).tide;
        for z in (103..919).step_by(13) {
            for x in (103..919).step_by(13) {
                let p =
                    origin + ((Vec2::new(x as f32, z as f32) + 0.5) / size as f32 - 0.5) * WIDTH;
                let i = z * size + x;
                let d = at(i, 0) + at(i, 1);
                let s = at(i, 2) + at(i, 3);
                assert!(d.is_finite() && s.is_finite());
                let cpu = ocean.sample(p + d.xz());
                let e = (cpu.height - tide - d.y).abs();
                let normal = glam::Vec3::new(-s.x, 1., -s.y).normalize();
                slopes += normal.distance_squared(cpu.normal);
                worst = worst.max(e);
                sq += e * e;
                n += 1.;
                foam += s.z;
                breaking += d.w;
            }
        }
        let rmse = (sq / n).sqrt();
        println!(
            "phase {j}, {n} material samples, height RMSE {rmse:.5} m, worst {worst:.4}, normal {:.4}, breaking {:.3}, foam {:.3}",
            (slopes / n).sqrt(),
            breaking / n,
            foam / n
        );
        assert!(rmse < 0.06);
        assert!(foam + 0.5 >= breaking);
        drop(bytes);
        buffer.unmap();
    }
}
