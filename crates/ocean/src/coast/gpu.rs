//! Derive the chart textures from the same local envelopes and incident
//! Fourier waves used for probes. The render path never feeds simulation.

use super::{AUX, CELLS, Coastal, DEPTH, GROUPS, LEVELS as TIDES, SIDE, TideBlend};
use crate::{GpuOcean, Ocean, physics::N, wrapped_uv};
use bytemuck::{Pod, Zeroable};
use glam::Vec4;
use half::{f16, slice::HalfFloatSliceExt};
use std::sync::Arc;
use wgpu::{BindingResource as Resource, *};

const CURVES: usize = 2 * AUX;
const AUX_CELLS: usize = N * N;
const SIZE: u32 = 1024;
const LEVELS: u32 = SIZE.ilog2() + 1;

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Frame {
    geometry: [f32; 4],
    phase: [[f32; 4]; 2],
    energy: [[f32; 4]; 2],
    indices: [i32; 4],
    weights: [f32; 4],
}

struct Pass {
    shader: ComputePipeline,
    groups: Vec<BindGroup>,
}

impl Pass {
    fn new(
        device: &Device,
        module: &ShaderModule,
        name: &str,
        entries: &[(u32, Resource<'_>)],
    ) -> Self {
        let shader = device.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some(name),
            layout: None,
            module,
            entry_point: Some(name),
            compilation_options: Default::default(),
            cache: None,
        });
        let mut pass = Self {
            shader,
            groups: Vec::new(),
        };
        pass.add(device, entries);
        pass
    }
    fn add(&mut self, device: &Device, entries: &[(u32, Resource<'_>)]) {
        let entries = entries
            .iter()
            .map(|(binding, r)| BindGroupEntry {
                binding: *binding,
                resource: r.clone(),
            })
            .collect::<Vec<_>>();
        self.groups
            .push(device.create_bind_group(&BindGroupDescriptor {
                label: Some("Coastal wave fields"),
                layout: &self.shader.get_bind_group_layout(0),
                entries: &entries,
            }));
    }
    fn run(&self, pass: &mut ComputePass<'_>, size: u32, layers: u32) {
        pass.set_pipeline(&self.shader);
        for (i, group) in self.groups.iter().enumerate() {
            pass.set_bind_group(0, group, &[]);
            let groups = (size >> i).div_ceil(8);
            pass.dispatch_workgroups(groups, groups, layers);
        }
    }
}

fn field(
    device: &Device,
    label: &str,
    side: u32,
    levels: u32,
    layers: u32,
    format: TextureFormat,
    usage: TextureUsages,
) -> TextureView {
    device
        .create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: layers,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING | usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

/// Chart-local replacements for the two displacement-carrying bands.
/// Keep one of these only while rendering coastal water.
pub struct GpuCoast {
    view: TextureView,
    maps: TextureView,
    depth: TextureView,
    params: Buffer,
    nodes: Buffer,
    predicted: Vec<Vec4>,
    resample: Pass,
    tidal: Pass,
    project: Pass,
    publish: Pass,
    reduce: Pass,
    history: Option<Arc<()>>,
    revision: Option<Arc<()>>,
    previous: f64,
}

impl GpuCoast {
    /// Number of samples on an edge at mip zero.
    pub const SIZE: u32 = SIZE;

    /// Tiny view compatible with the coastal binding for an offshore pass.
    pub fn placeholder(device: &Device) -> TextureView {
        field(
            device,
            "No coastal waves",
            1,
            1,
            4,
            TextureFormat::Rgba16Float,
            TextureUsages::empty(),
        )
    }

    /// Bind the offshore transform that supplies the two unmodified bands.
    pub fn new(device: &Device, waves: &GpuOcean) -> Self {
        use Resource::{Sampler as S, TextureView as T};
        use TextureFormat as F;
        use TextureUsages as U;
        let view = field(
            device,
            "Coastal waves",
            SIZE,
            LEVELS,
            4,
            F::Rgba16Float,
            U::STORAGE_BINDING | U::COPY_SRC,
        );
        let layer = |first, level| {
            view.texture().create_view(&TextureViewDescriptor {
                base_array_layer: first,
                array_layer_count: Some(2),
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let maps = field(
            device,
            "Complex propagation maps",
            SIDE as u32,
            1,
            (2 * GROUPS * TIDES) as u32,
            F::Rg32Uint,
            U::COPY_DST,
        );
        let current = field(
            device,
            "Tidal phase and energy",
            SIDE as u32,
            1,
            (2 * GROUPS) as u32,
            F::Rgba16Float,
            U::STORAGE_BINDING,
        );
        let depth = field(
            device,
            "Coastal soundings",
            DEPTH as u32,
            1,
            1,
            F::R16Float,
            U::COPY_DST,
        );
        let aux = field(
            device,
            "Incident analytic waves",
            (2 * N) as u32,
            1,
            CURVES as u32,
            F::Rgba16Float,
            U::STORAGE_BINDING,
        );
        let activity = field(
            device,
            "Local wave exposure",
            SIZE,
            1,
            1,
            F::Rgba8Unorm,
            U::STORAGE_BINDING,
        );
        let sampler = |address| {
            device.create_sampler(&SamplerDescriptor {
                label: Some("Coastal interpolation"),
                address_mode_u: address,
                address_mode_v: address,
                mag_filter: FilterMode::Linear,
                min_filter: FilterMode::Linear,
                ..Default::default()
            })
        };
        let wrap = sampler(AddressMode::Repeat);
        let clamp = sampler(AddressMode::ClampToEdge);
        let buffer = |name, size, usage| {
            device.create_buffer(&BufferDescriptor {
                label: Some(name),
                size,
                usage: BufferUsages::COPY_DST | usage,
                mapped_at_creation: false,
            })
        };
        let params = buffer(
            "Coastal conditions",
            size_of::<Frame>() as u64,
            BufferUsages::UNIFORM,
        );
        let nodes = buffer(
            "Incident spline grid",
            (CURVES * AUX_CELLS * size_of::<Vec4>()) as u64,
            BufferUsages::STORAGE,
        );
        let history = buffer(
            "Dissipating shore foam",
            u64::from(SIZE * SIZE) * 8,
            BufferUsages::STORAGE,
        );
        let shader = device.create_shader_module(wgpu::include_wgsl!("coast.wgsl"));
        let resample = Pass::new(
            device,
            &shader,
            "incident",
            &[(0, nodes.as_entire_binding()), (1, T(&aux))],
        );
        let tidal = Pass::new(
            device,
            &shader,
            "tide",
            &[
                (2, params.as_entire_binding()),
                (16, T(&maps)),
                (17, T(&current)),
            ],
        );
        let project = Pass::new(
            device,
            &shader,
            "transform",
            &[
                (2, params.as_entire_binding()),
                (3, T(&current)),
                (4, T(&depth)),
                (5, T(&aux)),
                (6, T(waves.displacement())),
                (7, S(&wrap)),
                (8, S(&clamp)),
                (9, T(&layer(0, 0))),
                (10, T(&activity)),
            ],
        );
        let publish = Pass::new(
            device,
            &shader,
            "publish",
            &[
                (2, params.as_entire_binding()),
                (7, S(&wrap)),
                (11, T(&layer(0, 0))),
                (12, T(&activity)),
                (13, T(waves.surface())),
                (14, history.as_entire_binding()),
                (15, T(&layer(2, 0))),
            ],
        );
        let mips = device.create_shader_module(wgpu::include_wgsl!("../mips.wgsl"));
        let mip = |i| [layer(0, i - 1), layer(2, i - 1), layer(0, i), layer(2, i)];
        fn bindings<'a>(v: &'a [TextureView; 4], clamp: &'a Sampler) -> [(u32, Resource<'a>); 5] {
            [
                (0, T(&v[0])),
                (1, T(&v[1])),
                (2, S(clamp)),
                (3, T(&v[2])),
                (4, T(&v[3])),
            ]
        }
        let mut reduce = Pass::new(device, &mips, "reduce", &bindings(&mip(1), &clamp));
        for i in 2..LEVELS {
            reduce.add(device, &bindings(&mip(i), &clamp));
        }
        Self {
            view,
            maps,
            depth,
            params,
            nodes,
            resample,
            tidal,
            project,
            publish,
            reduce,
            predicted: vec![Vec4::ZERO; AUX_CELLS],
            history: None,
            revision: None,
            previous: f64::NEG_INFINITY,
        }
    }

    /// Stable 1024² RGBA16Float view with eleven mip levels. Layers 0 and
    /// 1 replace [GpuOcean::displacement] bands 0 and 1. Layers 2 and 3
    /// replace [GpuOcean::surface] bands 0 and 1. Sample with clamp and
    /// uv = (undeformed XZ - local chart centre) / chart width + 0.5.
    /// Blend back to offshore with smoothstep(0.41, 0.5, max(abs(uv−0.5))).
    pub fn view(&self) -> &TextureView {
        &self.view
    }

    fn upload(&mut self, queue: &Queue, patch: &Coastal) -> bool {
        let write = |texture: &Texture, channels: u32, src: &[u16]| {
            queue.write_texture(
                texture.as_image_copy(),
                bytemuck::cast_slice(src),
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(texture.width() * channels * 2),
                    rows_per_image: Some(texture.height()),
                },
                texture.size(),
            );
        };
        let reset = self
            .history
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, &patch.history));
        if reset {
            let mut bed = vec![f16::ZERO; DEPTH * DEPTH];
            bed.convert_from_f32_slice(&patch.chart.atlas.bed);
            write(self.depth.texture(), 1, bed.reinterpret_cast());
            self.history = Some(patch.history.clone());
        }
        if self
            .revision
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, &patch.revision))
        {
            let mut data = vec![[0u32; 2]; CELLS * 2 * GROUPS * TIDES];
            for (i, plane) in data.as_chunks_mut::<CELLS>().0.iter_mut().enumerate() {
                let group = i / TIDES;
                let l = &patch.layers[group / GROUPS];
                let offset = i % TIDES * CELLS;
                for ((p, a), b) in plane
                    .iter_mut()
                    .zip(&l.from[group % GROUPS][offset..])
                    .zip(&l.to[group % GROUPS][offset..])
                {
                    *p = [a.0, b.0];
                }
            }
            write(self.maps.texture(), 4, bytemuck::cast_slice(&data));
            self.revision = Some(patch.revision.clone());
        }
        reset
    }

    /// Encode after [GpuOcean::present] with the same `seconds` lookahead
    /// (a fraction of one fixed tick). If the ocean has no chart, skip this
    /// view entirely in the renderer.
    pub fn present(
        &mut self,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        ocean: &Ocean,
        seconds: f32,
    ) {
        assert!(seconds >= 0. && seconds.is_finite());
        let Some(patch) = ocean.coastal.as_ref() else {
            self.previous = f64::NEG_INFINITY;
            return;
        };
        let time = ocean.time() + f64::from(seconds);
        let dt = (time - self.previous) as f32;
        let reset = self.upload(queue, patch) || !(0.0..=0.5).contains(&dt);
        self.previous = time;
        let c = ocean.atmosphere.conditions(time);
        let drift = ocean.drifts_after(seconds).0 - ocean.origin();
        let tide = TideBlend::new(c.tide);
        let mut frame = Frame {
            geometry: [patch.center.x, patch.center.y, patch.chart.width, c.tide],
            phase: [[0.; 4]; 2],
            energy: [[0.; 4]; 2],
            indices: tide.indices.map(|i| i as i32),
            weights: tide.weights,
        };
        let mut dst = queue
            .write_buffer_with(&self.nodes, 0, BufferSize::new(self.nodes.size()).unwrap())
            .unwrap();
        let stride = AUX_CELLS * 16;
        let flows = patch.layers.iter().flat_map(|l| l.grids.iter());
        for (i, grid) in flows.enumerate() {
            let mut dest = dst.slice(i * stride..(i + 1) * stride);
            let (position, velocity) = grid.data();
            if seconds == 0. {
                dest.copy_from_slice(bytemuck::cast_slice(position));
            } else {
                for ((out, p), v) in self.predicted.iter_mut().zip(position).zip(velocity) {
                    *out = *p + *v * seconds;
                }
                dest.copy_from_slice(bytemuck::cast_slice(&self.predicted));
            }
        }
        drop(dst);
        for (j, l) in patch.layers.iter().enumerate() {
            let b = ocean.spectrum.bands[j].at(time);
            let shift = wrapped_uv(drift, j);
            frame.phase[j] = [shift.x, shift.y, b.weight, b.setup];
            let persistence = if reset {
                0.
            } else {
                (-dt / [2.8, 1.3][j]).exp()
            };
            frame.energy[j] = l.variance(b.weight).extend(persistence).to_array();
        }
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&frame));
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Coastal refraction and breaking"),
            ..Default::default()
        });
        self.resample.run(&mut pass, (N * 2) as u32, CURVES as u32);
        self.tidal.run(&mut pass, SIDE as u32, 2 * GROUPS as u32);
        self.project.run(&mut pass, SIZE, 1);
        self.publish.run(&mut pass, SIZE, 1);
        self.reduce.run(&mut pass, SIZE / 2, 2);
    }
}
