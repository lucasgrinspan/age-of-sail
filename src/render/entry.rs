//! Near-field flow off the flagship. Each advancing side of the actual
//! moulded hull displaces a sheet of water. Rows retain launch velocity
//! and continue ballistically until they meet the sea. The pressure wave
//! carries energy farther out. None of these buffers require readback.
use super::{
    gpu::*,
    sky::{COMMON, LIGHTING, Sky, World},
};
use crate::Frame;
use glam::{DVec3, Mat4, Vec3, Vec3Swizzles, Vec4};
use std::sync::Arc;
use vessel::ShipSpec;
use wgpu::{BindingResource::TextureView as View, *};

const STATIONS: u32 = 128;
const LEVELS: u32 = 65;
const PROBES: usize = 9;
const TRACKS: u32 = 2 * STATIONS;
const STEPS: u32 = 72;
const ROWS: u32 = STEPS + 1;
const RATE: f64 = 60.;
const STRIDE: u64 = 48;
const ATTRS: [VertexAttribute; 3] = vertex_attr_array![0=>Float32x4, 1=>Float32x4, 2=>Float32x4];

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Entry {
    pose: Mat4,
    velocity: Vec4,
    angular: Vec4,
    offset: Vec4,
    clock: Vec4,
    flow: [[Vec4; PROBES]; 2],
}

struct Lines {
    spec: Arc<ShipSpec>,
    probes: [[Vec3; PROBES]; 2],
}

impl Lines {
    fn bake(queue: &Queue, spec: &Arc<ShipSpec>, texture: &Texture) -> Self {
        let lines = shipwright::Shell::new(spec);
        let mut data = Vec::with_capacity((STATIONS * LEVELS) as usize);
        for j in 0..LEVELS {
            let h = j as f32 * (2. / (LEVELS - 1) as f32) - 1.;
            for i in 0..STATIONS {
                let u = i as f32 / (STATIONS - 1) as f32;
                let p = lines.starboard(u, h);
                data.push(p.extend(1.).to_array().map(half::f16::from_f32));
            }
        }
        queue.write_texture(
            texture.as_image_copy(),
            bytemuck::cast_slice(&data),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(STATIONS * 8),
                rows_per_image: None,
            },
            texture.size(),
        );
        let probes = std::array::from_fn(|side| {
            std::array::from_fn(|i| {
                let p = lines.starboard(i as f32 / (PROBES - 1) as f32, 0.);
                if side == 0 { p.with_x(-p.x) } else { p }
            })
        });
        Self {
            spec: Arc::clone(spec),
            probes,
        }
    }
}

pub(super) struct Sheets {
    lines: Option<Lines>,
    shape: Texture,
    calc: BindGroup,
    uniforms: Buffer,
    root: ComputePipeline,
    flight: ComputePipeline,
    foam: RenderPipeline,
    runup: RenderPipeline,
    water: TextureView,
    layer: RenderPipeline,
    pub(super) points: Buffer,
    indices: Buffer,
    count: u32,
    previous: Option<(f64, DVec3)>,
}

impl Sheets {
    pub fn new(
        device: &Device,
        world: &World,
        sky: &Sky,
        waves: &ocean::GpuOcean,
        pressure: &ocean::GpuPressure,
    ) -> Self {
        let shape = texture(
            device,
            "Moulded shell",
            [STATIONS, LEVELS],
            HDR,
            1,
            TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
        );
        let uniforms = device.create_buffer(&BufferDescriptor {
            label: Some("Hull motion & water velocities"),
            size: size_of::<Entry>() as u64,
            usage: BufferUsages::COPY_DST | BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        let allocate = |name, usage| {
            device.create_buffer(&BufferDescriptor {
                label: Some(name),
                size: STRIDE * u64::from(TRACKS * ROWS),
                usage: BufferUsages::STORAGE | usage,
                mapped_at_creation: false,
            })
        };
        let history = allocate("Bow wave history", BufferUsages::empty());
        let points = allocate(
            "Breaking jets",
            BufferUsages::VERTEX | BufferUsages::COPY_SRC,
        );
        let storage = BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only: false },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let resources = layout(
            device,
            "Hull intersection",
            ShaderStages::COMPUTE,
            &[
                UNIFORM,
                TEX,
                float_tex(TextureViewDimension::D2Array),
                TEX,
                storage,
                storage,
            ],
        );
        let calc = bind(
            device,
            &resources,
            "Free sheet",
            &[
                uniforms.as_entire_binding(),
                View(&shape.create_view(&Default::default())),
                View(waves.displacement()),
                View(pressure.field()),
                history.as_entire_binding(),
                points.as_entire_binding(),
            ],
        );
        let physics = shader(
            device,
            "Entry and separation",
            &[&COMMON, include_str!("shaders/entry.wgsl")],
        );
        let pipeline = |name| compute(device, name, &[&world.layout, &resources], &physics, name);
        let root = pipeline("contact_line");
        let flight = pipeline("free_sheet");
        let shader = shader(
            device,
            "White water",
            &[&COMMON, LIGHTING, include_str!("shaders/sheet.wgsl")],
        );
        let add = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        let mut spec = Draw {
            name: "Falling water",
            groups: &[&world.layout],
            shader: &shader,
            vs: "splash",
            fs: Some("entrain"),
            buffers: &[Some(VertexBufferLayout {
                array_stride: STRIDE,
                step_mode: VertexStepMode::Instance,
                attributes: &ATTRS,
            })],
            format: HDR,
            samples: 1,
            depth: None,
            blend: Some(BlendState {
                color: add,
                alpha: add,
            }),
        };
        let foam = spec.build(device);
        spec.name = "Surface pile-up";
        spec.vs = "bank";
        spec.fs = Some("swell");
        let runup = spec.build(device);
        spec.name = "Water off the bow";
        spec.vs = "arc";
        spec.fs = Some("spilling");
        let groups = [&world.layout, &sky.layout];
        spec.groups = &groups;
        spec.samples = SAMPLES;
        spec.buffers = &[Some(VertexBufferLayout {
            array_stride: STRIDE,
            step_mode: VertexStepMode::Vertex,
            attributes: &ATTRS,
        })];
        spec.depth = Some(false);
        spec.blend = Some(BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::SrcAlpha,
                dst_factor: BlendFactor::OneMinusSrcAlpha,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        });
        let layer = spec.build(device);
        let mut strips = Vec::<u16>::new();
        for j in 0..STEPS {
            for side in [0, STATIONS] {
                for i in 0..STATIONS - 1 {
                    let a = (j * TRACKS + side + i) as u16;
                    let b = a + TRACKS as u16;
                    strips.extend([a, b, b + 1, a, b + 1, a + 1]);
                }
            }
        }
        let count = strips.len() as u32;
        let indices = buffer(device, "Splash topology", &strips, BufferUsages::INDEX);
        Self {
            lines: None,
            shape,
            calc,
            uniforms,
            root,
            flight,
            foam,
            layer,
            runup,
            water: pressure.field().clone(),
            points,
            indices,
            count,
            previous: None,
        }
    }

    pub fn reset(&mut self) {
        self.previous = None;
    }

    pub fn advance(
        &mut self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        world: &World,
        frame: Frame,
        contact: &TextureView,
    ) {
        let ship = frame.sim.player();
        let pose = frame.pose(ship);
        let origin = frame.sim.ocean.origin();
        let center = pose.position.as_dvec3() + DVec3::new(origin.x, 0., origin.y);
        if self
            .lines
            .as_ref()
            .is_none_or(|m| !Arc::ptr_eq(&m.spec, &ship.spec))
        {
            self.lines = Some(Lines::bake(&gpu.queue, &ship.spec, &self.shape));
            self.previous = None;
        }
        let lines = self.lines.as_ref().unwrap();
        let pose = pose.matrix();
        let flow = lines.probes.map(|probes| {
            probes.map(|p| {
                let water = frame.sim.sample_water(0, pose.transform_point3(p).xz());
                water.velocity.extend(water.height)
            })
        });
        let (last, old) = self.previous.unwrap_or((frame.time, center));
        let dt = (frame.time - last) as f32;
        let clock = frame.time * RATE;
        let elapsed = (clock.floor() - (last * RATE).floor()) as f32;
        let entry = Entry {
            pose,
            velocity: ship.velocity.extend(ship.spec.draft),
            angular: ship.angular_velocity.extend(ship.spec.freeboard),
            offset: (old - center).as_vec3().extend(dt),
            clock: Vec4::new(
                clock.fract() as f32,
                elapsed,
                (clock.floor() as u64 % u64::from(STEPS)) as f32,
                RATE as f32,
            ),
            flow,
        };
        gpu.queue
            .write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&entry));
        self.previous = Some((frame.time, center));
        let groups = [&world.bind, &self.calc];
        dispatch(
            encoder,
            "Find moving waterline",
            &self.root,
            &groups,
            [TRACKS / 64, 1, 1],
        );
        dispatch(
            encoder,
            "Follow separated sheets",
            &self.flight,
            &groups,
            [TRACKS / 64, ROWS, 1],
        );
        {
            let mut p = pass(
                encoder,
                "Surface pile-up",
                Some(&self.water),
                None,
                None,
                false,
            );
            p.set_pipeline(&self.runup);
            p.set_bind_group(0, &world.bind, &[]);
            p.set_vertex_buffer(0, self.points.slice(..));
            p.draw(0..6, 0..TRACKS);
        }
        let mut p = pass(encoder, "Sheet impact", Some(contact), None, None, false);
        p.set_pipeline(&self.foam);
        p.set_bind_group(0, &world.bind, &[]);
        p.set_vertex_buffer(0, self.points.slice(..));
        p.draw(0..6, 0..TRACKS * ROWS);
    }

    pub fn draw(&self, pass: &mut RenderPass<'_>, world: &World, sky: &Sky) {
        pass.set_pipeline(&self.layer);
        pass.set_bind_group(0, &world.bind, &[]);
        pass.set_bind_group(1, &sky.bind, &[]);
        pass.set_vertex_buffer(0, self.points.slice(..));
        pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint16);
        pass.draw_indexed(0..self.count, 0, 0..1);
    }
}

#[cfg(test)]
mod tests;
