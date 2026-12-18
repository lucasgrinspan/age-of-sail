//! Spectral displacements address the undisturbed material plane. For
//! secondary rays we need the *opposite* map. Solve it once on a moving
//! grid, then reuse it for the low sun and the reflected hemisphere.
use super::{COMMON, Wake, World};
use crate::render::gpu::*;
use ocean::GpuOcean;
use wgpu::{BindingResource::TextureView as View, *};

const N: u32 = 512;

#[cfg(test)]
mod tests;

pub(super) struct Horizon {
    pub view: TextureView,
    build: ComputePipeline,
    sources: [BindGroup; 2],
    expose: ComputePipeline,
    light: BindGroup,
}

impl Horizon {
    pub fn new(device: &Device, world: &World, waves: &GpuOcean, wake: &Wake) -> Self {
        let field = device.create_texture(&TextureDescriptor {
            label: Some("Local sea for secondary rays"),
            size: Extent3d {
                width: N,
                height: N,
                depth_or_array_layers: 2,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: HDR,
            usage: TextureUsages::TEXTURE_BINDING
                | TextureUsages::STORAGE_BINDING
                | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = field.create_view(&Default::default());
        let [shape, exposure] = [0, 1].map(|layer| {
            field.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            })
        });
        let array = float_tex(TextureViewDimension::D2Array);
        let field = layout(
            device,
            "Surface horizon",
            ShaderStages::COMPUTE,
            &[
                array,
                array,
                TEX,
                storage_tex(HDR, TextureViewDimension::D2),
            ],
        );
        let sources = std::array::from_fn(|i| {
            bind(
                device,
                &field,
                "Surface horizon",
                &[
                    View(waves.displacement()),
                    View(waves.surface()),
                    View(&wake.maps[i]),
                    View(&shape),
                ],
            )
        });
        let module = shader(
            device,
            "Eulerian wave geometry",
            &[&COMMON, include_str!("../shaders/horizon.wgsl")],
        );
        let build = compute(
            device,
            "Local horizon",
            &[&world.layout, &field],
            &module,
            "invert",
        );
        let rays = layout(
            device,
            "Solar path",
            ShaderStages::COMPUTE,
            &[TEX, storage_tex(HDR, TextureViewDimension::D2)],
        );
        let light = bind(
            device,
            &rays,
            "Solar path",
            &[View(&shape), View(&exposure)],
        );
        let module = shader(
            device,
            "Water column",
            &[&COMMON, include_str!("../shaders/exposure.wgsl")],
        );
        let expose = compute(
            device,
            "Crest transmission",
            &[&world.layout, &rays],
            &module,
            "illuminate",
        );
        Self {
            view,
            build,
            sources,
            expose,
            light,
        }
    }

    pub fn update(&self, encoder: &mut CommandEncoder, world: &World, wake: &Wake) {
        dispatch(
            encoder,
            "Reconstruct wave faces",
            &self.build,
            &[&world.bind, &self.sources[wake.current]],
            [N / 8, N / 8, 1],
        );
        dispatch(
            encoder,
            "Sun and sky over the wave",
            &self.expose,
            &[&world.bind, &self.light],
            [N / 8, N / 8, 1],
        );
    }
}
