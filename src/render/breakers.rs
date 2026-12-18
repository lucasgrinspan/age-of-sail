//! Short-lived water sheets shed by moving gravity crests. A time slice
//! contains the surface traced by the crest line between two observations.
//! Keep each vertex's launch conditions as the rest of the sea moves on.
//! No history crosses from the renderer into the physics simulation.
use super::{
    gpu::*,
    sky::{COMMON, LIGHTING, Sky, World},
};
use crate::Frame;
use glam::{DVec2, IVec2, Vec3Swizzles, Vec4};
use wgpu::{BindingResource::TextureView as View, *};

const N: u32 = 256;
const SPACING: f64 = 1.25;
const CAPACITY: u32 = 8192;
const SLOTS: usize = 32;
const RATE: f64 = 30.;
const VOLUME: &str = include_str!("shaders/breaker_common.wgsl");

fn definitions() -> String {
    format!(
        "const N = {N}u; const SLOTS = {SLOTS}u; const CAP = {CAPACITY}u; const DX = {SPACING}f;"
    )
}
const ARGUMENT: u64 = size_of::<wgpu::util::DrawIndexedIndirectArgs>() as u64;

#[derive(Clone, Copy)]
struct Layer {
    time: f64,
    cell: DVec2,
    duration: f32,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            time: f64::NEG_INFINITY,
            cell: DVec2::ZERO,
            duration: 0.,
        }
    }
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct History {
    offset: IVec2,
    slot: u32,
    elapsed: f32,
    // Current local XZ of a material grid's centre and elapsed seconds.
    // Updating this palette keeps sub-metre accuracy after an origin shift.
    origin: [Vec4; SLOTS],
}

pub(super) struct Breakers {
    prepare: [ComputePipeline; 3],
    source: [BindGroup; 2],
    palette: Buffer,
    layers: [Layer; SLOTS],
    head: usize,
    latest: usize,
    count: usize,
    display: Option<f64>,
    committed: Option<Layer>,
    arguments: Buffer,
    indices: Buffer,
    vertices: Buffer,
    material: BindGroup,
    surface: RenderPipeline,
    impact: RenderPipeline,
    #[cfg(test)]
    grids: [Buffer; 2],
}

fn storage(read_only: bool) -> BindingType {
    BindingType::Buffer {
        ty: BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

impl Breakers {
    pub(super) fn new(device: &Device, world: &World, sky: &Sky, waves: &ocean::GpuOcean) -> Self {
        let palette = device.create_buffer(&BufferDescriptor {
            label: Some("Crest history"),
            size: size_of::<History>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pool = |label, count: u32, bytes: u64, use_for| {
            device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size: u64::from(count) * bytes,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC | use_for,
                mapped_at_creation: false,
            })
        };
        let grids = ["Previous crest", "Latest crest"]
            .map(|label| pool(label, N * N, 48, BufferUsages::empty()));
        let cells = pool("Crest cells", N * N * 2, 8, BufferUsages::empty());
        let vertices = pool(
            "Discharged water",
            CAPACITY * SLOTS as u32,
            48,
            BufferUsages::VERTEX,
        );
        let indices = pool(
            "Connected breakers",
            CAPACITY * SLOTS as u32,
            18 * 4,
            BufferUsages::INDEX,
        );
        let arguments = pool(
            "Breaker batches",
            SLOTS as u32,
            ARGUMENT + 4,
            BufferUsages::INDIRECT | BufferUsages::COPY_DST,
        );

        let types = float_tex(TextureViewDimension::D2Array);
        let layout = super::gpu::layout(
            device,
            "Crest tracking",
            ShaderStages::COMPUTE,
            &[
                UNIFORM,
                types,
                types,
                storage(true),
                storage(false),
                storage(false),
                storage(false),
                storage(false),
                storage(false),
            ],
        );
        let source = [0, 1].map(|i| {
            bind(
                device,
                &layout,
                "Crest sources",
                &[
                    palette.as_entire_binding(),
                    View(waves.displacement()),
                    View(waves.surface()),
                    grids[1 - i].as_entire_binding(),
                    grids[i].as_entire_binding(),
                    cells.as_entire_binding(),
                    vertices.as_entire_binding(),
                    indices.as_entire_binding(),
                    arguments.as_entire_binding(),
                ],
            )
        });
        let defs = definitions();
        let module = shader(
            device,
            "Crest kinematics",
            &[
                &COMMON,
                &defs,
                VOLUME,
                include_str!("shaders/breakers.wgsl"),
            ],
        );
        let prepare = ["observe", "release", "connect"]
            .map(|name| compute(device, name, &[&world.layout, &layout], &module, name));

        let optics = super::gpu::layout(
            device,
            "Spilling water",
            ShaderStages::VERTEX_FRAGMENT,
            &[UNIFORM, types],
        );
        let material = bind(
            device,
            &optics,
            "Crest optics",
            &[palette.as_entire_binding(), View(waves.displacement())],
        );
        let optics_src = shader(
            device,
            "Pour and entrain",
            &[
                &COMMON,
                LIGHTING,
                &defs,
                VOLUME,
                include_str!("shaders/roller.wgsl"),
            ],
        );
        let mut draw = Draw {
            name: "Spilling crests",
            groups: &[&world.layout, &sky.layout, &optics],
            shader: &optics_src,
            vs: "flight",
            fs: Some("roller"),
            buffers: &[Some(VertexBufferLayout {
                array_stride: 48,
                step_mode: VertexStepMode::Vertex,
                attributes: &vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4],
            })],
            format: HDR,
            samples: SAMPLES,
            // Test against the sea and hull, leaving them as the depth
            // surface for the transparent spray and sheets behind this lip.
            depth: Some(false),
            blend: Some(BlendState {
                color: BlendState::ALPHA_BLENDING.color,
                alpha: BlendComponent {
                    src_factor: BlendFactor::Zero,
                    dst_factor: BlendFactor::One,
                    operation: BlendOperation::Add,
                },
            }),
        };
        let surface = draw.build(device);
        draw.name = "Returning water";
        draw.vs = "impact";
        draw.fs = Some("aerate");
        draw.samples = 1;
        draw.depth = None;
        let component = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Max,
        };
        draw.blend = Some(BlendState {
            color: component,
            alpha: component,
        });
        let impact = draw.build(device);
        Self {
            prepare,
            source,
            palette,
            layers: [Layer::default(); SLOTS],
            head: 0,
            latest: 0,
            count: 0,
            display: None,
            committed: None,
            arguments,
            indices,
            vertices,
            material,
            surface,
            impact,
            #[cfg(test)]
            grids,
        }
    }

    pub(super) fn reset(&mut self) {
        self.head = 0;
        self.count = 0;
        self.display = None;
        self.committed = None;
        self.layers.fill(Layer::default());
    }

    pub(super) fn advance(
        &mut self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        world: &World,
        frame: Frame,
    ) {
        let now = frame.time;
        let ship = frame.pose(frame.sim.player()).position.xz().as_dvec2();
        let drift = frame.water - frame.sim.ocean.origin();
        let cell = ((ship - drift) / SPACING).round();
        let previous = self.committed.unwrap_or(Layer {
            time: now,
            cell,
            duration: 0.,
        });
        if !(0. ..=0.2).contains(&(now - previous.time))
            || (cell - previous.cell).abs().max_element() > f64::from(N / 4)
        {
            self.reset();
        }
        let slot = self.head;
        let changed = self.display != Some(now);
        let mut args = History {
            offset: IVec2::ZERO,
            elapsed: 0.,
            slot: slot as u32,
            origin: [Vec4::ZERO; SLOTS],
        };
        if changed {
            self.display = Some(now);
            if self.committed.is_some() {
                args.offset = (cell - previous.cell).as_ivec2();
                args.elapsed = (now - previous.time) as f32;
            }
            self.layers[slot] = Layer {
                time: now,
                cell,
                duration: args.elapsed,
            };
        }
        for (ref_pos, layer) in args.origin.iter_mut().zip(self.layers) {
            *ref_pos = (layer.cell * SPACING + drift)
                .as_vec2()
                .extend((now - layer.time).min(10.) as f32)
                .extend(layer.duration);
        }
        gpu.queue
            .write_buffer(&self.palette, 0, bytemuck::bytes_of(&args));
        if !changed {
            return;
        }
        let bucket = (now * RATE + 1e-6).floor();
        let commit = self.committed.is_none() || bucket > (previous.time * RATE + 1e-6).floor();
        // A partial slab fills the interval to the current display time at
        // high refresh rates. Overwrite it until a new 30 Hz sample commits.
        if self.count == 0 || self.latest != slot {
            self.count = (self.count + 1).min(SLOTS - 1);
            self.latest = slot;
        }
        self.head = (slot + 1) % SLOTS;
        if commit {
            self.committed = Some(self.layers[slot]);
        } else {
            self.head = slot;
        }
        gpu.queue.write_buffer(
            &self.arguments,
            slot as u64 * ARGUMENT,
            bytemuck::cast_slice(&[0u32, 1, slot as u32 * 18 * CAPACITY, 0, 0]),
        );
        gpu.queue.write_buffer(
            &self.arguments,
            SLOTS as u64 * ARGUMENT + slot as u64 * 4,
            &[0; 4],
        );
        for (i, pipeline) in self.prepare.iter().enumerate() {
            if i != 0 && args.elapsed <= 0. {
                break;
            }
            dispatch(
                encoder,
                "Moving crests",
                pipeline,
                &[&world.bind, &self.source[slot % 2]],
                [N / 8, N / 8, 1],
            );
        }
    }

    fn render(&self, p: &mut RenderPass<'_>, world: &World, sky: &Sky) {
        p.set_bind_group(0, &world.bind, &[]);
        p.set_bind_group(1, &sky.bind, &[]);
        p.set_bind_group(2, &self.material, &[]);
        p.set_vertex_buffer(0, self.vertices.slice(..));
        p.set_index_buffer(self.indices.slice(..), IndexFormat::Uint32);
        for j in 0..self.count {
            let slot = (self.latest + SLOTS - j) % SLOTS;
            p.draw_indexed_indirect(&self.arguments, slot as u64 * ARGUMENT);
        }
    }

    pub(super) fn draw(&self, p: &mut RenderPass<'_>, world: &World, sky: &Sky) {
        p.set_pipeline(&self.surface);
        self.render(p, world, sky);
    }

    pub(super) fn entrain(
        &self,
        encoder: &mut CommandEncoder,
        world: &World,
        sky: &Sky,
        contact: &TextureView,
    ) {
        let mut p = pass(encoder, "Crest bubbles", Some(contact), None, None, false);
        p.set_pipeline(&self.impact);
        self.render(&mut p, world, sky);
    }
}

/// Compact the dispersed edge of each jet directly into the weather
/// particle stream. The two size classes share the ordinary mist and
/// spray passes, including occlusion by the hull and the wave itself.
pub(super) struct Spray {
    shade: ComputePipeline,
    source: BindGroup,
    pub arguments: Buffer,
}

impl Spray {
    pub fn new(device: &Device, world: &World, breakers: &Breakers, drops: &Buffer) -> Self {
        let arguments = device.create_buffer(&BufferDescriptor {
            label: Some("Spray instance count"),
            size: 16,
            usage: BufferUsages::COPY_DST
                | BufferUsages::STORAGE
                | BufferUsages::INDIRECT
                | BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let sources = layout(
            device,
            "Roller particles",
            ShaderStages::COMPUTE,
            &[
                UNIFORM,
                storage(true),
                storage(true),
                storage(false),
                storage(false),
            ],
        );
        let source = bind(
            device,
            &sources,
            "Roller particles",
            &[
                breakers.palette.as_entire_binding(),
                breakers.vertices.as_entire_binding(),
                breakers.arguments.as_entire_binding(),
                drops.as_entire_binding(),
                arguments.as_entire_binding(),
            ],
        );
        let module = shader(
            device,
            "Spray separation",
            &[
                &COMMON,
                &definitions(),
                VOLUME,
                include_str!("shaders/separate.wgsl"),
            ],
        );
        let shade = compute(
            device,
            "Spray separation",
            &[&world.layout, &sources],
            &module,
            "shed",
        );
        Self {
            arguments,
            source,
            shade,
        }
    }

    pub fn update(&self, gpu: &Gpu, encoder: &mut CommandEncoder, world: &World, base: u32) {
        gpu.queue.write_buffer(
            &self.arguments,
            0,
            bytemuck::cast_slice(&[6u32, base, 0u32, 0u32]),
        );
        dispatch(
            encoder,
            "Aerate breaking crests",
            &self.shade,
            &[&world.bind, &self.source],
            [CAPACITY / 128, SLOTS as u32, 1],
        );
    }
}

#[cfg(test)]
mod tests;
