use super::gpu::*;
use wgpu::{BindingResource::TextureView as View, *};

/// Noise is made on-device so no image files, decoding or runtime uploads are needed.
pub fn bake(gpu: &Gpu) -> (TextureView, TextureView) {
    let device = &gpu.device;
    const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
    let new = |name, size, depth, mips| {
        device.create_texture(&TextureDescriptor {
            label: Some(name),
            size: Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: depth,
            },
            mip_level_count: mips,
            sample_count: 1,
            dimension: if depth > 1 {
                TextureDimension::D3
            } else {
                TextureDimension::D2
            },
            format: FORMAT,
            usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    };

    let field = new("Wind & sea foam", 1024, 1, 11);
    let volume = new("Cloud volume", 128, 128, 1).create_view(&Default::default());
    let mip = |level| {
        field.create_view(&TextureViewDescriptor {
            base_mip_level: level,
            mip_level_count: Some(1),
            ..Default::default()
        })
    };

    let mut encoder = device.create_command_encoder(&Default::default());
    let write = storage_tex(FORMAT, TextureViewDimension::D2);
    let baked = layout(
        device,
        "Noise",
        ShaderStages::COMPUTE,
        &[write, storage_tex(FORMAT, TextureViewDimension::D3)],
    );
    let bindings = bind(device, &baked, "Noise", &[View(&mip(0)), View(&volume)]);
    let module = shader(device, "Noise", &[include_str!("shaders/noise.wgsl")]);
    for (entry, grid) in [("bake_field", [128, 128, 1]), ("bake_volume", [32, 32, 32])] {
        let job = compute(device, entry, &[&baked], &module, entry);
        dispatch(&mut encoder, entry, &job, &[&bindings], grid);
    }
    let down = layout(
        device,
        "Noise pyramid",
        ShaderStages::COMPUTE,
        &[TEX, write],
    );
    let box_shader = shader(device, "Noise pyramid", &[include_str!("shaders/box.wgsl")]);
    let job = compute(device, "Noise pyramid", &[&down], &box_shader, "down");
    for level in 1..field.mip_level_count() {
        let size = (field.width() >> level).div_ceil(8);
        let bindings = bind(
            device,
            &down,
            "Downsample",
            &[View(&mip(level - 1)), View(&mip(level))],
        );
        dispatch(
            &mut encoder,
            "Downsample",
            &job,
            &[&bindings],
            [size, size, 1],
        );
    }
    gpu.queue.submit([encoder.finish()]);
    (field.create_view(&Default::default()), volume)
}
