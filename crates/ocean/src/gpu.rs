//! WGPU implementation of the four physical bands. No GPU-to-CPU readback is
//! needed for gameplay. Shader input changes by 176 bytes per ordinary frame.

use crate::{
    LENGTHS, Ocean,
    spectrum::{self, N},
    wrapped_uv,
};
use bytemuck::{Pod, Zeroable};
use glam::{DVec2, Vec2, Vec4, Vec4Swizzles};
use std::sync::Arc;
use wgpu::{BindingResource as Resource, util::DeviceExt};

const LAYERS: u32 = LENGTHS.len() as u32;
const SIZE: u32 = N as u32;
const MIPS: u32 = SIZE.ilog2() + 1;
const PIXELS: u64 = SIZE as u64 * SIZE as u64 * LAYERS as u64;
const WARM_FRAMES: usize = 19;
const FRAME_BYTES: u64 = size_of::<Frame>() as u64;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Band {
    wave: [f32; 4],
    flow: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    bands: [Band; 4],
    clock: [f32; 4],
    weather: [f32; 4],
    break_gain: [f32; 4],
}

/// Reference frame of each foam history. Retain both so a second draw of
/// the same instant can backtrace from the same preceding simulation time.
#[derive(Clone, Copy)]
struct History {
    time: f64,
    origin: DVec2,
    water: DVec2,
    air: DVec2,
}

impl History {
    fn at(ocean: &Ocean, time: f64) -> Self {
        let (water, air) = if time >= ocean.time {
            ocean.drifts_after((time - ocean.time) as f32)
        } else {
            let (water, air) = ocean.atmosphere.drift(time, ocean.time);
            (ocean.drift - water, ocean.wind_drift - air)
        };
        Self {
            time,
            origin: ocean.origin,
            water,
            air,
        }
    }
}

impl Frame {
    fn new(ocean: &Ocean, epoch: f64, now: History, previous: Option<History>) -> Self {
        let time = now.time;
        let c = ocean.atmosphere.conditions(time);
        let current = now.water - now.origin;
        let (dt, transport) = previous.map_or((0.2, DVec2::ZERO), |prev| {
            let flow = (now.water - prev.water) + (now.air - prev.air) * 0.021;
            ((time - prev.time) as f32, flow - (now.origin - prev.origin))
        });
        let wind = c.wind.normalize_or_zero();
        let mut resample = 0u32;
        let mut break_gain = [1.0; 4];
        let rebase = previous.filter(|p| p.origin != now.origin);
        let bands = std::array::from_fn(|b| {
            let length = LENGTHS[b];
            let blend = ocean.spectrum.bands[b].at(time);
            if blend.requested_shape > blend.shape {
                break_gain[b] = blend.requested_shape / blend.shape;
            }
            let uv = wrapped_uv(current, b);
            let flow = wrapped_uv(transport, b) * SIZE as f32;
            if let Some(prev) = rebase {
                let shift = wrapped_uv(now.origin - prev.origin, b) * SIZE as f32;
                if (shift - shift.round()).abs().max_element() > 0.001 {
                    resample |= 1 << b;
                }
            }
            Band {
                wave: [length, blend.weight, blend.shape, blend.setup],
                flow: [uv.x, uv.y, flow.x, flow.y],
            }
        });
        Self {
            bands,
            clock: [
                (time - epoch) as f32,
                dt,
                if previous.is_some() { 1.0 } else { 0.0 },
                c.whitecaps,
            ],
            weather: [wind.x, wind.y, c.storm, resample as f32],
            break_gain,
        }
    }
}

/// Stable texture views for an entire play session. Use a trilinear sampler
/// with repeat addressing and UV = undeformed local XZ / `LENGTHS[layer]`.
/// Both current and [`Ocean::origin`] are already included in the phase.
/// Add the current tide once, after summing displacement. A four-layer array
/// has nine mip levels, 256² to 1², all in RGBA16Float.
pub struct GpuOcean {
    displacement: wgpu::TextureView,
    surface: wgpu::TextureView,
    coefficients: wgpu::Buffer,
    parameters: wgpu::Buffer,
    warming: wgpu::Buffer,
    horizontal: wgpu::ComputePipeline,
    vertical: wgpu::ComputePipeline,
    reduce: wgpu::ComputePipeline,
    rows: wgpu::BindGroup,
    columns: [wgpu::BindGroup; 2],
    mip_groups: Vec<wgpu::BindGroup>,
    ping: usize,
    revision: Arc<()>,
    epoch: f64,
    history: [Option<History>; 2],
}

impl GpuOcean {
    pub fn new(device: &wgpu::Device, ocean: &Ocean) -> Self {
        use wgpu::BufferUsages as B;
        use wgpu::TextureUsages as T;
        let create_map = |name| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(name),
                size: wgpu::Extent3d {
                    width: SIZE,
                    height: SIZE,
                    depth_or_array_layers: LAYERS,
                },
                mip_level_count: MIPS,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: T::STORAGE_BINDING | T::TEXTURE_BINDING | T::COPY_SRC,
                view_formats: &[],
            })
        };
        let d = create_map("Ocean displacement and breaking crests");
        let s = create_map("Ocean gradient, foam and compression");
        let level = |texture: &wgpu::Texture, mip| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: mip,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Ocean mip reduction"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let coefficients = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Directional Fourier coefficients"),
            contents: bytemuck::cast_slice(&ocean.spectrum.coefficients),
            usage: B::STORAGE | B::COPY_DST,
        });
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let parameters = buffer("Ocean state", FRAME_BYTES, B::UNIFORM | B::COPY_DST);
        let warming = buffer(
            "Ocean history reconstruction",
            FRAME_BYTES * WARM_FRAMES as u64,
            B::COPY_SRC | B::COPY_DST,
        );
        let packed = buffer("Ocean transpose", PIXELS * 32, B::STORAGE);
        let history = [
            buffer("Whitecaps A", PIXELS * 8, B::STORAGE),
            buffer("Whitecaps B", PIXELS * 8, B::STORAGE),
        ];

        let fft = device.create_shader_module(wgpu::include_wgsl!("fft.wgsl"));
        let mips = device.create_shader_module(wgpu::include_wgsl!("mips.wgsl"));
        let pipeline = |module: &wgpu::ShaderModule, name| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: None,
                module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let horizontal = pipeline(&fft, "horizontal");
        let vertical = pipeline(&fft, "vertical");
        let reduce = pipeline(&mips, "reduce");
        let bind = |pipeline: &wgpu::ComputePipeline, resources: &[(u32, Resource<'_>)]| {
            let entries = resources
                .iter()
                .map(|(binding, resource)| wgpu::BindGroupEntry {
                    binding: *binding,
                    resource: resource.clone(),
                })
                .collect::<Vec<_>>();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Ocean compute"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        let rows = bind(
            &horizontal,
            &[
                (0, parameters.as_entire_binding()),
                (1, coefficients.as_entire_binding()),
                (2, packed.as_entire_binding()),
            ],
        );
        let columns = std::array::from_fn(|i| {
            bind(
                &vertical,
                &[
                    (0, parameters.as_entire_binding()),
                    (2, packed.as_entire_binding()),
                    (3, history[i].as_entire_binding()),
                    (4, history[i ^ 1].as_entire_binding()),
                    (5, Resource::TextureView(&level(&d, 0))),
                    (6, Resource::TextureView(&level(&s, 0))),
                ],
            )
        });
        let mip_groups = (1..MIPS)
            .map(|mip| {
                bind(
                    &reduce,
                    &[
                        (0, Resource::TextureView(&level(&d, mip - 1))),
                        (1, Resource::TextureView(&level(&s, mip - 1))),
                        (2, Resource::Sampler(&sampler)),
                        (3, Resource::TextureView(&level(&d, mip))),
                        (4, Resource::TextureView(&level(&s, mip))),
                    ],
                )
            })
            .collect();

        Self {
            displacement: d.create_view(&Default::default()),
            surface: s.create_view(&Default::default()),
            coefficients,
            parameters,
            warming,
            horizontal,
            vertical,
            reduce,
            rows,
            columns,
            mip_groups,
            ping: 0,
            revision: ocean.spectrum.revision.clone(),
            epoch: 0.0,
            history: [None; 2],
        }
    }

    /// XYZ displacement in metres, W active breaking signal in `[0,1]`.
    pub fn displacement(&self) -> &wgpu::TextureView {
        &self.displacement
    }

    /// XY are displacement-corrected height slopes (X,Z). Z is accumulated
    /// whitecap coverage, W is 1 minus the horizontal Jacobian determinant.
    pub fn surface(&self) -> &wgpu::TextureView {
        &self.surface
    }

    /// Encode once before drawing the sea. The same GPU resources can be
    /// used for newly created oceans, e.g. after a scenario change. A skipped
    /// render interval advances wave phase exactly. Call this even if only
    /// the origin moved. After large time jumps we reconstruct a short
    /// foam history instead of showing an empty sea.
    pub fn update(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        ocean: &Ocean,
    ) {
        self.present(queue, encoder, ocean, 0.);
    }

    /// Evaluate the spectra and transport at a fractional display offset
    /// after the latest fixed tick. Keep presentation time monotonic for
    /// foam advection. A backwards seek reconstructs the recent history.
    pub fn present(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        ocean: &Ocean,
        seconds: f32,
    ) {
        assert!(seconds >= 0. && seconds.is_finite());
        let clock = ocean.time + f64::from(seconds);
        let changed = !Arc::ptr_eq(&self.revision, &ocean.spectrum.revision);
        let last = self.history[self.ping];
        let elapsed = last.map(|frame| clock - frame.time);
        if !changed && last.is_some_and(|h| h.time == clock && h.origin == ocean.origin) {
            return;
        }
        let reset = elapsed.is_none_or(|dt| !(0.0..=0.45).contains(&dt))
            || (changed && ocean.spectrum.bands[0].is_cut());

        // Keep shader phases precise over long voyages. Rebasing coefficients
        // preserves the physical dispersion relation without looping time.
        let epoch = (clock / 512.0).floor() * 512.0;
        if changed || self.epoch != epoch {
            if epoch == 0.0 {
                queue.write_buffer(
                    &self.coefficients,
                    0,
                    bytemuck::cast_slice(&ocean.spectrum.coefficients),
                );
            } else {
                let mut data = ocean.spectrum.coefficients.clone();
                rebase(&mut data, epoch);
                queue.write_buffer(&self.coefficients, 0, bytemuck::cast_slice(&data));
            }
            self.epoch = epoch;
            self.revision = ocean.spectrum.revision.clone();
        }
        if reset {
            self.history = [None; 2];
        } else if elapsed == Some(0.0) {
            // Re-render the last step from its original source. Repeated
            // paused rebases must not repeatedly filter or age the foam.
            self.ping ^= 1;
        }
        if reset && ocean.conditions.whitecaps > 0.01 {
            let snapshots: [History; WARM_FRAMES] = std::array::from_fn(|i| {
                // Resolve recent, short-lived foam at close to playback
                // cadence while retaining the old wake of a long roller.
                let age = 7.6 * (1.0 - i as f64 / (WARM_FRAMES - 1) as f64).powi(2);
                History::at(ocean, clock - age)
            });
            let mut previous = None;
            let warm = snapshots.map(|now| Frame::new(ocean, epoch, now, previous.replace(now)));
            queue.write_buffer(&self.warming, 0, bytemuck::cast_slice(&warm));
            for (i, now) in snapshots.into_iter().enumerate() {
                encoder.copy_buffer_to_buffer(
                    &self.warming,
                    i as u64 * FRAME_BYTES,
                    &self.parameters,
                    0,
                    FRAME_BYTES,
                );
                self.transform(encoder, now);
            }
        } else {
            let now = History::at(ocean, clock);
            let frame = Frame::new(ocean, epoch, now, self.history[self.ping]);
            queue.write_buffer(&self.parameters, 0, bytemuck::bytes_of(&frame));
            self.transform(encoder, now);
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Ocean mip chain"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.reduce);
        for (i, group) in self.mip_groups.iter().enumerate() {
            pass.set_bind_group(0, group, &[]);
            let groups = (SIZE >> (i + 1)).div_ceil(8);
            pass.dispatch_workgroups(groups, groups, LAYERS);
        }
    }

    fn transform(&mut self, encoder: &mut wgpu::CommandEncoder, now: History) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Ocean spectra and breaking waves"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.horizontal);
        pass.set_bind_group(0, &self.rows, &[]);
        pass.dispatch_workgroups(SIZE, LAYERS, 1);
        pass.set_pipeline(&self.vertical);
        pass.set_bind_group(0, &self.columns[self.ping], &[]);
        pass.dispatch_workgroups(SIZE, LAYERS, 1);
        self.ping ^= 1;
        self.history[self.ping] = Some(now);
    }
}

fn rebase(data: &mut [Vec4], epoch: f64) {
    for (i, coefficient) in data.iter_mut().enumerate() {
        if *coefficient == Vec4::ZERO {
            continue;
        }
        let frequency = |n: usize| ((n + N / 2) % N) as f32 - (N / 2) as f32;
        let ij = Vec2::new(frequency(i), frequency(i / N));
        let k = ij * (std::f32::consts::TAU / LENGTHS[i / (N * N)]);
        let (s, c) = (-epoch * f64::from(spectrum::omega(k.length()))).sin_cos();
        let rot = Vec2::new(c as f32, s as f32);
        let a = rot.rotate(coefficient.xy());
        let b = rot.rotate(coefficient.zw());
        *coefficient = Vec4::new(a.x, a.y, b.x, b.y);
    }
}
