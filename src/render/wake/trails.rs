//! Wide foam map for formations. The near field solves dispersive waves at
//! every frame. Out past the edge, carry just the two foam densities through
//! the current at 10 Hz. No per-ship allocation or per-pixel loop over ships.
use super::{stamp_data, stamp_layout};
use crate::Frame;
use crate::render::{gpu::*, lighting::Globals, sky::World};
use glam::{DVec2, Vec3Swizzles, Vec4, Vec4Swizzles, vec4};
use wgpu::{BindingResource::TextureView as View, *};

const WIDTH: u32 = 2048;
const CELL: f64 = 2.;
const AREA: f32 = WIDTH as f32 * CELL as f32;
const FORMAT: TextureFormat = TextureFormat::Rg8Unorm;

pub(in crate::render) struct Trails {
    pub maps: [TextureView; 2],
    copy: RenderPipeline,
    sources: [BindGroup; 2],
    stamp: RenderPipeline,
    stream: Stream,
    scratch: Vec<[Vec4; 3]>,
    history: Option<(f64, DVec2)>,
    index: usize,
}

impl Trails {
    pub fn new(device: &Device, world: &World, module: &ShaderModule) -> Self {
        let maps = ["Ship tracks A", "Ship tracks B"]
            .map(|name| target(device, name, [WIDTH, WIDTH], FORMAT, 1));
        let old = layout(device, "Old tracks", ShaderStages::FRAGMENT, &[TEX]);
        let sources = [0, 1].map(|i| bind(device, &old, "Old tracks", &[View(&maps[1 - i])]));
        let copy = Draw {
            name: "Move tracks with tide",
            groups: &[&world.layout, &old],
            shader: module,
            vs: "screen",
            fs: Some("carry"),
            buffers: &[],
            format: FORMAT,
            samples: 1,
            depth: None,
            blend: None,
        }
        .build(device);
        let max = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Max,
        };
        let stamp = Draw {
            name: "Wide wakes",
            groups: &[&world.layout],
            shader: module,
            vs: "distant",
            fs: Some("trail"),
            buffers: &[Some(stamp_layout())],
            format: FORMAT,
            samples: 1,
            depth: None,
            blend: Some(BlendState {
                color: max,
                alpha: max,
            }),
        }
        .build(device);
        Self {
            maps,
            copy,
            sources,
            stamp,
            stream: Stream::new(device, "Formation wakes", BufferUsages::VERTEX),
            scratch: Vec::new(),
            history: None,
            index: 0,
        }
    }

    pub fn reset(&mut self) {
        self.history = None;
    }

    pub fn advance(
        &mut self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        world: &World,
        frame: Frame,
        g: &mut Globals,
    ) {
        let sim = frame.sim;
        if sim.ships().len() <= 1 {
            return;
        }
        let time = frame.time;
        let current = frame.water - sim.ocean.origin();
        let cell = ((g.ship.xz().as_dvec2() - current) / CELL).round();
        let (last, previous) = self.history.unwrap_or((time - 1., cell));
        let dt = time - last;
        let update = !(0.0..0.099).contains(&dt);
        if update {
            self.index = 1 - self.index;
            self.history = Some((time, cell));
        }
        let center = (self.history.unwrap().1 * CELL + current).as_vec2();
        g.trail = vec4(center.x, center.y, AREA, self.index as f32);
        if !update {
            return;
        }
        let shift = ((cell - previous) / f64::from(WIDTH)).as_vec2();
        let valid = (0.0..0.5).contains(&dt);
        g.trail_history = vec4(
            shift.x,
            shift.y,
            dt.max(0.) as f32,
            if valid { 1. } else { 0. },
        );
        self.scratch.clear();
        for ship in sim.ships() {
            let offset = (ship.position.xz() - center).abs().max_element();
            if offset < AREA * 0.5 + ship.spec.length {
                self.scratch.push(stamp_data(ship, frame, false));
            }
        }
        self.stream.upload(gpu, &self.scratch);
        let mut p = pass(
            encoder,
            "Formation wakes",
            Some(&self.maps[self.index]),
            None,
            None,
            true,
        );
        p.set_bind_group(0, &world.bind, &[]);
        if valid {
            p.set_pipeline(&self.copy);
            p.set_bind_group(1, &self.sources[self.index], &[]);
            p.draw(0..3, 0..1);
        }
        p.set_pipeline(&self.stamp);
        p.set_vertex_buffer(0, self.stream.buffer.slice(..));
        p.draw(0..6, 0..self.scratch.len() as u32);
    }
}
