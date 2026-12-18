//! Rebase mid-front and check off-tick GPU wind against the hull sampler.
#![cfg(feature = "gpu")]
use glam::{DVec2, Vec2};
use ocean::{GpuWind, Ocean, SeaState, WIND_WGSL};
use wgpu::{util::DeviceExt, *};

#[test]
#[ignore = "requires a compute adapter"]
fn local_gusts_match_the_helm() {
    let inst = Instance::new(InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(inst.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let code = r#"
        @group(0) @binding(0) var<uniform> air:GpuWind;
        @group(0) @binding(1) var<storage,read_write> output:array<vec4f>;
        @compute @workgroup_size(64)
        fn check(@builtin(global_invocation_id) id:vec3u) {
            let p=(vec2f(f32(id.x%64u),f32(id.x/64u))-32.)*33.731;
            output[id.x]=wind_at(air,p);
        }
    "#;
    let module = device.create_shader_module(ShaderModuleDescriptor {
        label: None,
        source: ShaderSource::Wgsl([WIND_WGSL, code].concat().into()),
    });
    let check = device.create_compute_pipeline(&ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("check"),
        compilation_options: Default::default(),
        cache: None,
    });
    let size = 4096 * 16;
    let allocate = |usage| {
        device.create_buffer(&BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let output = allocate(BufferUsages::COPY_SRC | BufferUsages::STORAGE);
    let read = allocate(BufferUsages::COPY_DST | BufferUsages::MAP_READ);
    let mut sea = Ocean::new(SeaState::calm(), 0x1eb4f42a888c88);
    sea.advance(3854.);
    sea.transition(SeaState::storm(), 18.);
    let mut max_speed = 0f32;
    let mut max_rain = 0f32;
    for (origin, dt) in [
        (DVec2::ZERO, 0.002),
        (DVec2::new(19_542_000.715, -10_345_612.512), 0.016),
        (DVec2::new(19_541_072.8, -10_346_110.42), 0.007),
        (DVec2::new(-17_679_332.4, 8_331_553.2), 0.),
    ] {
        sea.set_origin(origin);
        let gust = device.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::bytes_of(&GpuWind::new(&sea, dt)),
            usage: BufferUsages::UNIFORM,
        });
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &check.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: gust.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: output.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&check);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(64, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &read, 0, size);
        queue.submit([encoder.finish()]);
        let slice = read.slice(..);
        slice.map_async(MapMode::Read, |r| r.unwrap());
        device.poll(PollType::wait_indefinitely()).unwrap();
        sea.advance(dt);
        let mapped = slice.get_mapped_range().unwrap();
        let samples: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
        for (i, &[x, z, delta, rain]) in samples.iter().enumerate() {
            let p = (Vec2::new((i % 64) as f32, (i / 64) as f32) - 32.) * 33.731;
            let cpu = sea.weather(p);
            assert!([x, z, delta, rain].into_iter().all(f32::is_finite));
            max_speed = max_speed.max(cpu.wind.distance(Vec2::new(x, z)));
            max_rain = max_rain.max((cpu.rain - rain).abs());
        }
        drop(mapped);
        read.unmap();
        sea.advance(7.);
    }
    eprintln!("16,384 probes. Maximum velocity error {max_speed:.7} m/s, rain {max_rain:.7}");
    assert!(max_speed < 0.00025 && max_rain < 0.00002);
}
