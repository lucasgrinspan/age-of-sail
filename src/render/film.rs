//! Wetting and drainage attached to the flagship. A ship-local volume
//! handles both sides, the inclined deck and overhangs without UV channels
//! or quantising heel. This is optical history only. Never feeds the helm.
use super::{
    gpu::*,
    sky::{COMMON, World},
    wake::Wake,
};
use crate::Frame;
use glam::{Mat4, Vec3, Vec4};
use ocean::GpuOcean;
use wgpu::{BindingResource::TextureView as View, *};

const GRID: [u32; 3] = [48, 40, 144];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Basis {
    model: Mat4,
    // Velocity in texture coordinates, dt or -1 to start a new history.
    runoff: Vec4,
    boarding: Vec4,
}

pub(super) struct Film {
    pub layout: BindGroupLayout,
    read: [BindGroup; 2],
    update: [BindGroup; 4],
    params: Buffer,
    job: ComputePipeline,
    last: Option<f64>,
    index: usize,
}

impl Film {
    pub fn new(
        device: &Device,
        world: &World,
        waves: &GpuOcean,
        wake: &Wake,
        green: &[TextureView; 2],
    ) -> Self {
        let params = device.create_buffer(&BufferDescriptor {
            label: Some("Waterline transform"),
            size: size_of::<Basis>() as u64,
            usage: BufferUsages::COPY_DST | BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        let shape = TextureViewDimension::D3;
        let volume = float_tex(shape);
        let maps = [0, 1].map(|_| {
            device
                .create_texture(&TextureDescriptor {
                    label: Some("Water on timber"),
                    dimension: TextureDimension::D3,
                    size: Extent3d {
                        width: GRID[0],
                        height: GRID[1],
                        depth_or_array_layers: GRID[2],
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    format: HDR,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        });
        let write = layout(
            device,
            "Hull wetting",
            ShaderStages::COMPUTE,
            &[
                float_tex(TextureViewDimension::D2Array),
                TEX,
                volume,
                storage_tex(HDR, shape),
                UNIFORM,
                TEX,
            ],
        );
        let update = [0, 1, 2, 3].map(|k| {
            let i = k % 2;
            bind(
                device,
                &write,
                "Runoff",
                &[
                    View(waves.displacement()),
                    View(wake.pressure.field()),
                    View(&maps[1 - i]),
                    View(&maps[i]),
                    params.as_entire_binding(),
                    View(&green[k / 2]),
                ],
            )
        });
        let layout = layout(device, "Salt film", ShaderStages::FRAGMENT, &[volume]);
        let read = [0, 1].map(|i| bind(device, &layout, "Salt film", &[View(&maps[i])]));
        let source = shader(
            device,
            "Wet timber",
            &[&COMMON, include_str!("shaders/film.wgsl")],
        );
        let job = compute(device, "Wetting", &[&world.layout, &write], &source, "soak");
        Self {
            layout,
            read,
            update,
            params,
            job,
            last: None,
            index: 0,
        }
    }
    pub fn reset(&mut self) {
        self.last = None;
    }
    pub fn sample(&self) -> &BindGroup {
        &self.read[self.index]
    }
    pub fn advance(
        &mut self,
        gpu: &Gpu,
        world: &World,
        encoder: &mut CommandEncoder,
        frame: Frame,
        green: Option<usize>,
    ) {
        if self.last == Some(frame.time) {
            return;
        }
        let ship = frame.sim.player();
        let pose = frame.pose(ship);
        let dt = self.last.map_or(-1., |last| (frame.time - last) as f32);
        let l = ship.spec.length;
        let extent = Vec3::new(1.44 * ship.spec.beam, 0.46 * l, 1.29 * l);
        let downhill = pose.orientation.conjugate() * Vec3::NEG_Y;
        let basis = Basis {
            model: pose.matrix() * Mat4::from_scale(extent),
            runoff: (downhill / extent * 0.49).extend(dt),
            boarding: extent.extend(f32::from(green.is_some())),
        };
        gpu.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&basis));
        self.index = 1 - self.index;
        self.last = Some(frame.time);
        dispatch(
            encoder,
            "Wetting",
            &self.job,
            &[
                &world.bind,
                &self.update[self.index + 2 * green.unwrap_or(0)],
            ],
            [GRID[0] / 4, GRID[1] / 4, GRID[2] / 4],
        );
    }
}
