//! Water shipped over the rail. The headless solver owns the volume,
//! velocity and motion of the ship. Here we reconstruct a finer sheet on
//! the moulded planks, advect surface detail and feed wetting back to Film.
mod surge;
use super::{
    gpu::*,
    sky::{COMMON, LIGHTING, Sky, World},
};
use crate::Frame;
use glam::{DVec2, Mat4, Vec4};
use half::f16;
use std::sync::Arc;
use vessel::{DeckWater, ShipSpec};
use wgpu::{BindingResource::TextureView as View, *};

const FIELD: [u32; 2] = [256, 896];
const ACROSS: u16 = 72;
const ALONG: u16 = 240;

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    model: Mat4,
    // Time since previous display, sub-tick prediction in seconds and
    // discharge onto and off the deck in cubic metres per second.
    timing: Vec4,
}

fn pixel(v: [f32; 4]) -> [f16; 4] {
    v.map(f16::from_f32)
}

fn upload(queue: &Queue, tex: &Texture, values: &[[f16; 4]]) {
    queue.write_texture(
        tex.as_image_copy(),
        bytemuck::cast_slice(values),
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(tex.width() * 8),
            rows_per_image: None,
        },
        tex.size(),
    );
}

/// Created only on the first boarding event of a particular ship. No
/// triangulation, binding, allocation or flow dispatch in ordinary weather.
struct Grid {
    spec: Arc<ShipSpec>,
    cells: Texture,
    staging: Vec<[f16; 4]>,
    integrate: [BindGroup; 2],
    deck: Buffer,
    triangles: Buffer,
}

impl Grid {
    fn new(gpu: &Gpu, spec: Arc<ShipSpec>, water: &DeckWater, flow: &Boarding) -> Self {
        let device = &gpu.device;
        let size = water.size();
        let cells = |name| {
            texture(
                device,
                name,
                size.map(|n| n as u32),
                HDR,
                1,
                TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
            )
        };
        let bed = cells("Deck soundings");
        let cells = cells("Water columns on deck");
        let mut staging = Vec::with_capacity(water.cells().len());
        let [nx, nz] = size;
        for j in 0..nz {
            let station = (j as f32 + 0.5) / nz as f32;
            for i in 0..nx {
                let x = ((i as f32 + 0.5) / nx as f32 - 0.5) * spec.beam;
                let plank = spec.deck_point(station, x).y;
                let top = water.bed(j * nx + i);
                let obstacle = top.map_or(0., |h| (h - plank).max(0.));
                let rim = spec.deck_half_width(station) - x.abs();
                staging.push(pixel([plank, obstacle, rim, f32::from(top.is_some())]));
            }
        }
        upload(&gpu.queue, &bed, &staging);
        let integrate = [0, 1].map(|i| {
            bind(
                device,
                &flow.sim_layout,
                "Green water detail",
                &[
                    flow.params.as_entire_binding(),
                    View(&cells.create_view(&Default::default())),
                    View(&bed.create_view(&Default::default())),
                    View(&flow.fields[1 - i]),
                    View(&flow.fields[i]),
                    View(&flow.tracers[1 - i]),
                    View(&flow.tracers[i]),
                ],
            )
        });
        let mut vertices = Vec::with_capacity((ACROSS as usize + 1) * (ALONG as usize + 1));
        let mut indices = Vec::with_capacity(ACROSS as usize * ALONG as usize * 6);
        for j in 0..=ALONG {
            let s = j as f32 / ALONG as f32;
            let width = spec.deck_half_width(s);
            for i in 0..=ACROSS {
                let x = (i as f32 * 2. / ACROSS as f32 - 1.) * width;
                let local = spec.deck_point(s, x);
                vertices.push(local.extend(width - x.abs()));
                if j < ALONG && i < ACROSS {
                    let a = j * (ACROSS + 1) + i;
                    let b = a + ACROSS + 1;
                    indices.extend([a, b, a + 1, a + 1, b, b + 1]);
                }
            }
        }
        Self {
            spec,
            cells,
            staging,
            integrate,
            deck: buffer(device, "Cambered planks", &vertices, BufferUsages::VERTEX),
            triangles: buffer(device, "Deck facets", &indices, BufferUsages::INDEX),
        }
    }
}

pub(super) struct Boarding {
    grid: Option<Grid>,
    params: Buffer,
    sim_layout: BindGroupLayout,
    layout: BindGroupLayout,
    project: ComputePipeline,
    sheet: RenderPipeline,
    pub fields: [TextureView; 2],
    tracers: [TextureView; 2],
    draw: [BindGroup; 2],
    last: Option<(f64, DVec2)>,
    index: usize,
    wet: bool,
    surge: surge::Surge,
}

impl Boarding {
    pub fn new(device: &Device, world: &World, sky: &Sky, scene: &TextureView) -> Self {
        let pair = |label| {
            [0, 1].map(|_| {
                texture(
                    device,
                    label,
                    FIELD,
                    HDR,
                    1,
                    TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING,
                )
                .create_view(&Default::default())
            })
        };
        let fields = pair("Advected water on planks");
        let tracers = pair("Material origins on deck");
        let params = device.create_buffer(&BufferDescriptor {
            label: Some("Moving deck"),
            size: size_of::<Params>() as u64,
            usage: BufferUsages::COPY_DST | BufferUsages::UNIFORM,
            mapped_at_creation: false,
        });
        let sim_layout = layout(
            device,
            "Water column reconstruction",
            ShaderStages::COMPUTE,
            &[
                UNIFORM,
                TEX,
                TEX,
                TEX,
                storage_tex(HDR, TextureViewDimension::D2),
                TEX,
                storage_tex(HDR, TextureViewDimension::D2),
            ],
        );
        let layout = layout(
            device,
            "Shipped water",
            ShaderStages::VERTEX_FRAGMENT,
            &[UNIFORM, TEX, TEX, TEX],
        );
        let advance = shader(
            device,
            "Green water motion",
            &[&COMMON, include_str!("shaders/rush.wgsl")],
        );
        let optics = shader(
            device,
            "Green water optics",
            &[
                &COMMON,
                LIGHTING,
                include_str!("shaders/boarding.wgsl"),
                include_str!("shaders/surge.wgsl"),
            ],
        );
        let project = compute(
            device,
            "Advect bubbles",
            &[&world.layout, &sim_layout],
            &advance,
            "rush",
        );
        let sheet = Draw {
            name: "Shipped water",
            groups: &[&world.layout, &sky.layout, &layout],
            shader: &optics,
            vs: "surface",
            fs: Some("sheet"),
            buffers: &[Some(VertexBufferLayout {
                array_stride: 16,
                step_mode: VertexStepMode::Vertex,
                attributes: &vertex_attr_array![0=>Float32x4],
            })],
            format: HDR,
            samples: SAMPLES,
            depth: Some(true),
            blend: None,
        }
        .build(device);
        let surge = surge::Surge::new(device, &[&world.layout, &sky.layout, &layout], &optics);
        let draw = Self::bindings(device, &layout, &params, &fields, &tracers, scene);
        Self {
            grid: None,
            params,
            sim_layout,
            layout,
            project,
            sheet,
            fields,
            tracers,
            draw,
            last: None,
            index: 0,
            wet: false,
            surge,
        }
    }

    fn bindings(
        device: &Device,
        layout: &BindGroupLayout,
        params: &Buffer,
        fields: &[TextureView; 2],
        tracers: &[TextureView; 2],
        scene: &TextureView,
    ) -> [BindGroup; 2] {
        [0, 1].map(|i| {
            bind(
                device,
                layout,
                "Running water",
                &[
                    params.as_entire_binding(),
                    View(&fields[i]),
                    View(scene),
                    View(&tracers[i]),
                ],
            )
        })
    }

    pub fn resize(&mut self, device: &Device, scene: &TextureView) {
        self.draw = Self::bindings(
            device,
            &self.layout,
            &self.params,
            &self.fields,
            &self.tracers,
            scene,
        );
    }

    pub fn reset(&mut self) {
        self.last = None;
        self.wet = false;
        self.surge.reset();
    }

    pub fn field(&self) -> Option<usize> {
        self.wet.then_some(self.index)
    }

    pub fn advance(
        &mut self,
        gpu: &Gpu,
        world: &World,
        encoder: &mut CommandEncoder,
        frame: Frame,
    ) {
        let ship = frame.sim.player();
        let Some(water) = ship.deck_water().filter(|v| v.volume() > 0.00001) else {
            self.reset();
            return;
        };
        if self
            .grid
            .as_ref()
            .is_none_or(|grid| !Arc::ptr_eq(&grid.spec, &ship.spec))
        {
            self.grid = Some(Grid::new(gpu, ship.spec.clone(), water, self));
            self.reset();
        }
        let stamp = (frame.time, frame.sim.ocean.origin());
        if self.last == Some(stamp) {
            return;
        }
        self.surge.advance(gpu, frame, water);
        let dt = self.last.map_or(-1., |(t, _)| (frame.time - t) as f32);
        let params = Params {
            model: frame.pose(ship).matrix(),
            timing: Vec4::new(dt, frame.offset, water.inflow(), water.outflow()),
        };
        gpu.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        self.last = Some(stamp);
        // The model and ballistic drops have a new chart position even
        // on a paused rebase. The field and flow memory are in hull space.
        if dt == 0. {
            return;
        }
        let grid = self.grid.as_mut().unwrap();
        for (sample, cell) in grid.staging.iter_mut().zip(water.cells()) {
            *sample = pixel([cell.depth, cell.velocity.x, cell.velocity.y, cell.foam]);
        }
        upload(&gpu.queue, &grid.cells, &grid.staging);
        self.wet = true;
        self.index = 1 - self.index;
        dispatch(
            encoder,
            "Free surface on deck",
            &self.project,
            &[&world.bind, &grid.integrate[self.index]],
            [FIELD[0] / 8, FIELD[1] / 8, 1],
        );
    }

    pub fn draw(&self, pass: &mut RenderPass<'_>, world: &World, sky: &Sky) {
        let Some(i) = self.field() else { return };
        let grid = self.grid.as_ref().unwrap();
        pass.set_pipeline(&self.sheet);
        pass.set_bind_group(0, &world.bind, &[]);
        pass.set_bind_group(1, &sky.bind, &[]);
        pass.set_bind_group(2, &self.draw[i], &[]);
        pass.set_vertex_buffer(0, grid.deck.slice(..));
        pass.set_index_buffer(grid.triangles.slice(..), IndexFormat::Uint16);
        pass.draw_indexed(0..u32::from(ACROSS) * u32::from(ALONG) * 6, 0, 0..1);
        self.surge.draw(pass);
    }
}
