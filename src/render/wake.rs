pub(super) mod cloth;
mod race;
mod trails;
use super::{
    gpu::*,
    lighting::Globals,
    sky::{COMMON, World},
};
use crate::Frame;
use glam::{DVec2, Vec3Swizzles, Vec4, Vec4Swizzles, vec4};
use passage::wakes::Footprint;
use trails::Trails;
use wgpu::{BindingResource::TextureView as View, *};

const N: u32 = 1024;
const SIZE: f32 = 320.;
const DX: f32 = SIZE / N as f32;

fn stamp_layout() -> VertexBufferLayout<'static> {
    const FIELDS: [VertexAttribute; 3] = vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4];
    VertexBufferLayout {
        array_stride: size_of::<[Vec4; 3]>() as u64,
        step_mode: VertexStepMode::Instance,
        attributes: &FIELDS,
    }
}

/// Relative immersion of both ends and the two sides. A bow rising clear
/// of a crest stops generating pressure and foam until it enters again.
fn stamp_data(ship: &vessel::Ship, frame: Frame, close: bool) -> [Vec4; 3] {
    let pose = frame.pose(ship);
    if close {
        Footprint::new(ship, pose.position, pose.orientation, &frame.sim.ocean)
    } else {
        Footprint::uniform(ship, pose.position, pose.orientation)
    }
    .packed()
}

/// Wake height, hull contact and two decay rates of entrained air.
/// The moving grid is snapped in the current's frame to avoid introducing
/// viscosity from repeated subpixel resampling when the ship turns.
pub struct Wake {
    pub(super) cloth: cloth::Cloth,
    seeking: shipwright::Mesh,
    pub maps: [TextureView; 2],
    pub contact: TextureView,
    pub(super) trails: Trails,
    pub pressure: ocean::GpuPressure,
    stamp: RenderPipeline,
    source: Stream,
    scratch: Vec<[Vec4; 3]>,
    propagate: ComputePipeline,
    updates: [BindGroup; 2],
    atlas: race::StreamAtlas,
    params: Buffer,
    last: Option<(f64, DVec2)>,
    pub current: usize,
}

impl Wake {
    pub fn new(device: &Device, world: &World) -> Self {
        let contact = target(device, "Waterline sources", [N, N], HDR, 1);
        let pressure = ocean::GpuPressure::new(device, &contact, SIZE);
        let maps = ["Wake A", "Wake B"].map(|label| {
            texture(
                device,
                label,
                [N, N],
                HDR,
                1,
                TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING,
            )
            .create_view(&Default::default())
        });
        let src = shader(
            device,
            "Hull pressure",
            &[&COMMON, include_str!("shaders/wake.wgsl")],
        );
        let add = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        let stamp = Draw {
            name: "Hull pressure",
            groups: &[&world.layout],
            shader: &src,
            vs: "footprint",
            fs: Some("disturb"),
            buffers: &[Some(stamp_layout())],
            samples: 1,
            format: HDR,
            depth: None,
            blend: Some(BlendState {
                color: add,
                alpha: add,
            }),
        }
        .build(device);
        let source = Stream::new(device, "Moving waterlines", BufferUsages::VERTEX);
        let atlas = race::StreamAtlas::new(device);
        let layout = layout(
            device,
            "Advect",
            ShaderStages::COMPUTE,
            &[
                TEX,
                TEX,
                storage_tex(HDR, TextureViewDimension::D2),
                UNIFORM,
                TEX,
                float_tex(TextureViewDimension::D2Array),
            ],
        );
        let params = buffer(
            device,
            "Wake offset",
            &[0f32; 4],
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        let updates = [0, 1].map(|i| {
            bind(
                device,
                &layout,
                "Wake",
                &[
                    View(&maps[1 - i]),
                    View(&contact),
                    View(&maps[i]),
                    params.as_entire_binding(),
                    View(pressure.field()),
                    View(&atlas.view),
                ],
            )
        });
        let module = shader(
            device,
            "Wake",
            &[&COMMON, include_str!("shaders/propagate.wgsl")],
        );
        let propagate = compute(
            device,
            "Local surface waves",
            &[&world.layout, &layout],
            &module,
            "advance",
        );
        Self {
            maps,
            pressure,
            cloth: cloth::Cloth::default(),
            seeking: shipwright::Mesh::default(),
            contact,
            stamp,
            trails: Trails::new(device, world, &src),
            source,
            scratch: Vec::new(),
            propagate,
            updates,
            atlas,
            params,
            last: None,
            current: 0,
        }
    }

    pub fn reset(&mut self) {
        self.last = None;
        self.trails.reset();
        self.cloth.reset();
    }
    pub fn warm_cloth(&mut self, frame: Frame) {
        self.cloth.warm(frame, &mut self.seeking);
    }

    pub fn advance(
        &mut self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        world: &World,
        frame: Frame,
        g: &mut Globals,
        discharge: impl FnOnce(&mut CommandEncoder, &TextureView),
    ) {
        let sim = frame.sim;
        self.trails.advance(gpu, encoder, world, frame, g);
        let time = frame.time;
        let drift = frame.water + sim.wake_drift_offset(frame.offset) - sim.ocean.origin();
        let cell = ((g.ship.xz().as_dvec2() - drift) / f64::from(DX)).round();
        let center = (cell * f64::from(DX) + drift).as_vec2();
        g.wake = vec4(center.x, center.y, SIZE, DX);
        let (previous, old) = self.last.unwrap_or((time - 0.016, cell));
        if time == previous {
            return;
        }
        let offset = (cell - old).as_vec2();
        let elapsed = (time - previous) as f32;
        let dt = elapsed.clamp(0.0001, 0.1);
        let valid = self.last.is_some() && (0.0..0.33).contains(&elapsed);
        let params = vec4(offset.x, offset.y, dt, if valid { 1. } else { 0. });
        gpu.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        self.last = Some((time, cell));
        let stamps = &mut self.scratch;
        stamps.clear();
        for ship in sim.ships() {
            if (ship.position.xz() - center).abs().max_element()
                < SIZE * 0.5 + ship.spec.length * 1.35
            {
                stamps.push(stamp_data(ship, frame, true));
            }
        }
        if sim.launch.in_bay() {
            self.atlas.upload(&gpu.queue);
            race::marks(frame, center, stamps);
        }
        stamps.extend_from_slice(&self.cloth.foam);
        self.source.upload(gpu, stamps);
        {
            let mut p = pass(
                encoder,
                "Hull-water contact",
                Some(&self.contact),
                None,
                None,
                true,
            );
            p.set_pipeline(&self.stamp);
            p.set_bind_group(0, &world.bind, &[]);
            p.set_vertex_buffer(0, self.source.buffer.slice(..));
            p.draw(0..6, 0..stamps.len() as u32);
        }
        self.pressure
            .update(&gpu.queue, encoder, offset * DX, dt, !valid);
        discharge(encoder, &self.contact);
        self.current = 1 - self.current;
        dispatch(
            encoder,
            "Ship waves",
            &self.propagate,
            &[&world.bind, &self.updates[self.current]],
            [N / 8, N / 8, 1],
        );
    }
}
