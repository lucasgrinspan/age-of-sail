//! Large, faint billboards can cover the screen many times over when
//! breaking seas reach the lens. Accumulate diffuse scattering and
//! optical depth at low resolution, rejecting occluded drops. Blend the
//! result once. Sharp spray and rain stay in the main multisample pass.
use super::super::{gpu::*, sky::World};
use wgpu::{BindingResource::TextureView as View, *};

const RADIANCE: TextureFormat = HDR;

struct Layer {
    opacity: TextureView,
    depth: TextureView,
    read_depth: BindGroup,
    combine: BindGroup,
}

impl Layer {
    fn new(device: &Device, depth: &TextureView, layouts: &[BindGroupLayout; 2]) -> Self {
        let w = depth.texture().width();
        let h = depth.texture().height();
        let rate = h.div_ceil(576).max(2);
        let size = [w.div_ceil(rate), h.div_ceil(rate)];
        let opacity = target(device, "Spindrift opacity", size, RADIANCE, 1);
        let z = target(device, "Spindrift depth", size, DEPTH, 1);
        let read_depth = bind(device, &layouts[0], "Spindrift occluders", &[View(depth)]);
        let combine = bind(
            device,
            &layouts[1],
            "Haze resolve",
            &[View(depth), View(&z), View(&opacity)],
        );
        Self {
            opacity,
            depth: z,
            read_depth,
            combine,
        }
    }
}

pub(super) struct Mist {
    layer: Layer,
    layouts: [BindGroupLayout; 2],
    reduce: RenderPipeline,
    integrate: RenderPipeline,
    scatter: RenderPipeline,
}

impl Mist {
    pub(super) fn new(
        device: &Device,
        world: &World,
        depth: &TextureView,
        module: &ShaderModule,
        spray: &Draw<'_>,
    ) -> Self {
        let z = |multisampled| BindingType::Texture {
            sample_type: TextureSampleType::Depth,
            view_dimension: TextureViewDimension::D2,
            multisampled,
        };
        let layouts = [
            layout(
                device,
                "Depth reduction",
                ShaderStages::FRAGMENT,
                &[z(true)],
            ),
            layout(
                device,
                "Mist resolve",
                ShaderStages::FRAGMENT,
                &[z(true), z(false), TEX],
            ),
        ];
        let layer = Layer::new(device, depth, &layouts);
        let reduce = Draw {
            name: "Depth reduction",
            groups: &[&world.layout, &layouts[0]],
            shader: module,
            vs: "screen",
            fs: Some("reduce_depth"),
            buffers: &[],
            format: RADIANCE,
            samples: 1,
            depth: Some(true),
            blend: None,
        }
        .build(device);
        let add = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        let integrate = Draw {
            name: "Spindrift",
            vs: "haze",
            blend: Some(BlendState {
                color: add,
                alpha: add,
            }),
            format: RADIANCE,
            samples: 1,
            ..*spray
        }
        .build(device);
        let scatter = Draw {
            name: "Haze resolve",
            groups: &[&world.layout, &layouts[1]],
            shader: module,
            vs: "screen",
            fs: Some("scatter"),
            buffers: &[],
            format: HDR,
            samples: 1,
            depth: None,
            blend: spray.blend,
        }
        .build(device);
        Self {
            layer,
            layouts,
            reduce,
            integrate,
            scatter,
        }
    }
    pub(super) fn resize(&mut self, device: &Device, depth: &TextureView) {
        self.layer = Layer::new(device, depth, &self.layouts);
    }
    pub(super) fn draw(
        &self,
        encoder: &mut CommandEncoder,
        world: &World,
        drops: &Buffer,
        draws: &Buffer,
        light: &BindGroup,
        resolved: &TextureView,
    ) {
        let layer = &self.layer;
        {
            let mut p = pass(
                encoder,
                "Sea mist",
                Some(&layer.opacity),
                None,
                Some(&layer.depth),
                true,
            );
            p.set_pipeline(&self.reduce);
            p.set_bind_group(0, &world.bind, &[]);
            p.set_bind_group(1, &layer.read_depth, &[]);
            p.draw(0..3, 0..1);
            p.set_pipeline(&self.integrate);
            p.set_bind_group(1, light, &[]);
            p.set_vertex_buffer(0, drops.slice(..));
            p.draw_indirect(draws, 0);
        }
        let mut p = pass(encoder, "Scatter", Some(resolved), None, None, false);
        p.set_pipeline(&self.scatter);
        p.set_bind_group(0, &world.bind, &[]);
        p.set_bind_group(1, &layer.combine, &[]);
        p.draw(0..3, 0..1);
    }
}
