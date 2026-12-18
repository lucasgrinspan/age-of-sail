mod horizon;
use super::wake::Wake;
use super::{
    gpu::*,
    lighting::Globals,
    sky::{COMMON, LIGHTING, Sky, World},
};
use glam::Vec4;
use horizon::Horizon;
use ocean::{GpuOcean, Ocean};
use wgpu::{BindingResource::TextureView as View, *};

const QUADS: u32 = 72;
const RINGS: usize = 11;

pub struct Water {
    pub waves: GpuOcean,
    horizon: Horizon,
    bottom: TextureView,
    shelf: super::coast::Shelf,
    wide: usize,
    bend: RenderPipeline,
    light_source: [BindGroup; 4],
    pipeline: RenderPipeline,
    indices: Buffer,
    tiles: Stream,
    count: u32,
    layout: BindGroupLayout,
    bind: [BindGroup; 4],
}

impl Water {
    pub fn new(
        gpu: &Gpu,
        world: &World,
        sky: &Sky,
        ocean: &Ocean,
        mirror: &TextureView,
        scene: &TextureView,
        wake: &Wake,
    ) -> Self {
        let device = &gpu.device;
        let waves = GpuOcean::new(device, ocean);
        let layout = layout(
            device,
            "Water maps",
            ShaderStages::VERTEX_FRAGMENT,
            &[
                float_tex(TextureViewDimension::D2Array),
                float_tex(TextureViewDimension::D2Array),
                TEX,
                TEX,
                TEX,
                float_tex(TextureViewDimension::D2Array),
                TEX,
                TEX,
                TEX,
                TEX,
            ],
        );
        let bottom = target(
            device,
            "Sun on the floor",
            [1024, 1024],
            TextureFormat::R16Float,
            1,
        );
        let shelf = super::coast::Shelf::new(device);
        let horizon = Horizon::new(device, world, &waves, wake);
        let bind = Self::bindings(
            device,
            &layout,
            &waves,
            mirror,
            scene,
            wake,
            [&bottom, &shelf.view, &horizon.view],
        );
        let light_source = Self::bindings(
            device,
            &layout,
            &waves,
            &wake.contact,
            &wake.contact,
            wake,
            [&wake.contact, &shelf.view, &horizon.view],
        );
        let module = shader(
            device,
            "Wave optics",
            &[
                &COMMON,
                LIGHTING,
                include_str!("shaders/surface.wgsl"),
                include_str!("shaders/bounce.wgsl"),
                include_str!("shaders/caustics.wgsl"),
            ],
        );
        let add = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        let bend = Draw {
            name: "Solar caustics",
            groups: &[&world.layout, &sky.layout, &layout],
            shader: &module,
            vs: "bend",
            fs: Some("focus"),
            buffers: &[],
            format: TextureFormat::R16Float,
            samples: 1,
            depth: None,
            blend: Some(BlendState {
                color: add,
                alpha: add,
            }),
        }
        .build(device);
        let pipeline = Draw {
            name: "Whitecaps",
            groups: &[&world.layout, &sky.layout, &layout],
            shader: &module,
            vs: "wave",
            fs: Some("ocean_color"),
            buffers: &[Some(VertexBufferLayout {
                array_stride: 16,
                step_mode: VertexStepMode::Instance,
                attributes: &vertex_attr_array![0=>Float32x4],
            })],
            format: HDR,
            samples: SAMPLES,
            depth: Some(true),
            blend: None,
        }
        .build(device);
        // The same 72 by 72 tile is instanced in concentric rings. Two
        // triangles per cell, with no vertex positions stored or uploaded.
        let mut ids = Vec::<u16>::new();
        let n = QUADS as u16;
        for z in 0..n {
            for x in 0..n {
                let a = z * (n + 1) + x;
                let b = a + n + 1;
                ids.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
        let indices = buffer(device, "Water tile", &ids, BufferUsages::INDEX);
        let tiles = Stream::new(device, "Water rings", BufferUsages::VERTEX);
        Self {
            waves,
            horizon,
            bottom,
            shelf,
            wide: 0,
            bend,
            light_source,
            pipeline,
            indices,
            tiles,
            count: 0,
            layout,
            bind,
        }
    }

    fn bindings(
        device: &Device,
        layout: &BindGroupLayout,
        waves: &GpuOcean,
        mirror: &TextureView,
        scene: &TextureView,
        wake: &Wake,
        [bottom, shelf, faces]: [&TextureView; 3],
    ) -> [BindGroup; 4] {
        // The local fluid grid and distant foam trails advance at different
        // rates. Bind just one of each to stay inside 16 sampled textures.
        [0, 1, 2, 3].map(|i| {
            bind(
                device,
                layout,
                "Water maps",
                &[
                    View(waves.displacement()),
                    View(waves.surface()),
                    View(mirror),
                    View(scene),
                    View(&wake.maps[i % 2]),
                    View(faces),
                    View(bottom),
                    View(wake.pressure.field()),
                    View(&wake.trails.maps[i / 2]),
                    View(shelf),
                ],
            )
        })
    }

    pub fn resize(
        &mut self,
        device: &Device,
        mirror: &TextureView,
        scene: &TextureView,
        wake: &Wake,
    ) {
        self.bind = Self::bindings(
            device,
            &self.layout,
            &self.waves,
            mirror,
            scene,
            wake,
            [&self.bottom, &self.shelf.view, &self.horizon.view],
        );
    }

    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        world: &World,
        wake: &Wake,
        g: &Globals,
    ) {
        self.horizon.update(encoder, world, wake);
        self.wide = g.trail.w as usize;
        if g.shelf.w > 0. {
            self.shelf.prepare(gpu);
        }
        let mut tiles = [Vec4::ZERO; RINGS * 12 + 4];
        let mut n = 0;
        let width = QUADS as f32;
        let view = g.vp.transpose();
        let margin_x = view.x_axis.truncate().length() + 1.;
        let margin_y = view.y_axis.truncate().length() + 1.;
        for level in 0..RINGS {
            let dx = g.lens.w * (1 << level) as f32;
            let radius = 0.71 * width * dx + 4. + g.weather.w * 14.;
            for z in -2..2 {
                for x in -2..2 {
                    if level != 0 && (-1..=0).contains(&x) && (-1..=0).contains(&z) {
                        continue;
                    }
                    let center = Vec4::new(
                        g.eye.x + (x as f32 + 0.5) * width * dx,
                        g.weather.x,
                        g.eye.z + (z as f32 + 0.5) * width * dx,
                        1.,
                    );
                    let p = g.vp * center;
                    if p.w < -radius
                        || p.x.abs() > p.w + margin_x * radius
                        || p.y.abs() > p.w + margin_y * radius
                    {
                        continue;
                    }
                    tiles[n] = Vec4::new(x as f32 * width, z as f32 * width, dx, width);
                    n += 1;
                }
            }
        }
        self.tiles.upload(gpu, &tiles[..n]);
        self.count = n as u32;
    }

    pub fn focus(&self, encoder: &mut CommandEncoder, world: &World, sky: &Sky, wake: &Wake) {
        let mut p = pass(
            encoder,
            "Irradiance on the sand",
            Some(&self.bottom),
            None,
            None,
            true,
        );
        p.set_pipeline(&self.bend);
        p.set_bind_group(0, &world.bind, &[]);
        p.set_bind_group(1, &sky.bind, &[]);
        p.set_bind_group(2, &self.light_source[wake.current], &[]);
        p.set_index_buffer(self.indices.slice(..), IndexFormat::Uint16);
        p.draw_indexed(0..QUADS * QUADS * 6, 0, 0..64);
    }

    pub fn draw(&self, pass: &mut RenderPass<'_>, world: &World, sky: &Sky, wake: &Wake) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &world.bind, &[]);
        pass.set_bind_group(1, &sky.bind, &[]);
        pass.set_bind_group(2, &self.bind[wake.current + 2 * self.wide], &[]);
        pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint16);
        pass.set_vertex_buffer(0, self.tiles.buffer.slice(..));
        pass.draw_indexed(0..QUADS * QUADS * 6, 0, 0..self.count);
    }
}
