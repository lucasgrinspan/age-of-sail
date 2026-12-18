//! Light-space volume for windblown droplets. Splat their optical area,
//! scan towards the light, then let each particle sample the result.
//! The grid follows the current, separately from the observer's view.
use super::super::{
    gpu::*,
    sky::{COMMON, World},
};
use wgpu::*;

use std::sync::LazyLock;

pub(super) const GRID: [u32; 3] = [192, 96, 128];
pub(super) static SPRAY: LazyLock<String> = LazyLock::new(|| {
    let [x, y, z] = GRID;
    format!(
        "const VOLUME=vec3u({x},{y},{z});\n{}",
        include_str!("../shaders/spray_common.wgsl")
    )
});

pub(super) struct Light {
    pub(super) volume: Buffer,
    gather: ComputePipeline,
    scan: ComputePipeline,
    drops: BindGroup,
    pub layout: BindGroupLayout,
    pub sample: BindGroup,
}

impl Light {
    pub(super) fn new(device: &Device, world: &World, drops: &Buffer, args: &Buffer) -> Self {
        let volume = device.create_buffer(&BufferDescriptor {
            label: Some("Droplet optical depth"),
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST | BufferUsages::COPY_SRC,
            size: u64::from(GRID.into_iter().product::<u32>()) * 4,
            mapped_at_creation: false,
        });
        let storage = |read_only| BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let field = layout(
            device,
            "Spray density",
            ShaderStages::COMPUTE,
            &[storage(true), storage(true), storage(false)],
        );
        let resources = bind(
            device,
            &field,
            "Droplet flux",
            &[
                drops.as_entire_binding(),
                args.as_entire_binding(),
                volume.as_entire_binding(),
            ],
        );
        let module = shader(
            device,
            "Optical depth",
            &[&COMMON, &SPRAY, include_str!("../shaders/spray_light.wgsl")],
        );
        let groups = [&world.layout, &field];
        let gather = compute(device, "Splat droplets", &groups, &module, "splat");
        let scan = compute(device, "Sun transmittance", &groups, &module, "integrate");
        let layout = layout(
            device,
            "Mist shadow",
            ShaderStages::VERTEX,
            &[storage(true)],
        );
        let sample = bind(
            device,
            &layout,
            "Mist shadow",
            &[volume.as_entire_binding()],
        );
        Self {
            volume,
            gather,
            scan,
            drops: resources,
            layout,
            sample,
        }
    }

    pub(super) fn update(&self, encoder: &mut CommandEncoder, world: &World, count: u32) {
        encoder.clear_buffer(&self.volume, 0, None);
        let groups = [&world.bind, &self.drops];
        dispatch(
            encoder,
            "Light through spray",
            &self.gather,
            &groups,
            [count.div_ceil(128), 1, 1],
        );
        dispatch(
            encoder,
            "Optical depth",
            &self.scan,
            &groups,
            [GRID[0].div_ceil(8), GRID[1].div_ceil(8), 1],
        );
    }
}
