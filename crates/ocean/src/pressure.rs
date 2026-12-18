//! Deep-water response to moving pressure, independent of surface foam.
//!
//! The pressure head p is positive down, free surface h positive up. In
//! Fourier space each gravity wave obeys h'' + 2γ h' + g |k| (h + p) = 0.
//! See [A Fourier Galerkin method for ship waves](https://www.sciencedirect.com/science/article/pii/S0029801823001804).
//! A local patch uses a sponge around its edges to absorb outgoing waves.

use glam::Vec2;
use wgpu::{BindingResource as Resource, *};

// A row of 1,024 packed pairs fits the default 16 KiB workgroup limit.
// At 320 m this resolves eight samples per transverse wave at 2 m/s.
const N: u32 = 1024;
const BYTES: u64 = (N * N * 16) as u64;

struct Stage {
    pipeline: ComputePipeline,
    bind: BindGroup,
}

impl Stage {
    fn new(
        device: &Device,
        module: &ShaderModule,
        name: &str,
        bindings: &[(u32, Resource<'_>)],
    ) -> Self {
        let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some(name),
            layout: None,
            module,
            entry_point: Some(name),
            compilation_options: Default::default(),
            cache: None,
        });
        let entries: Vec<_> = bindings
            .iter()
            .map(|(binding, resource)| BindGroupEntry {
                binding: *binding,
                resource: resource.clone(),
            })
            .collect();
        let bind = device.create_bind_group(&BindGroupDescriptor {
            label: Some(name),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Self { pipeline, bind }
    }
}

/// A square, current-relative ship-wave patch with a moving origin. One
/// instance covers all ship footprints in range. This visual field never
/// feeds back into the shared CPU buoyancy grid.
pub struct GpuPressure {
    meters: f32,
    field: TextureView,
    params: Buffer,
    stages: [Stage; 3],
    initialized: bool,
}

impl GpuPressure {
    /// `footprint` is the current frame's filterable, square, single-sample
    /// texture. Red contains pressure head in metres, positive downwards.
    /// The input and output cover the same square of side `meters`.
    pub fn new(device: &Device, footprint: &TextureView, meters: f32) -> Self {
        assert!(meters.is_finite() && meters > 0.);
        let field = device
            .create_texture(&TextureDescriptor {
                label: Some("Dispersive ship waves"),
                size: Extent3d {
                    width: N,
                    height: N,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba16Float,
                usage: TextureUsages::TEXTURE_BINDING
                    | TextureUsages::RENDER_ATTACHMENT
                    | TextureUsages::STORAGE_BINDING
                    | TextureUsages::COPY_SRC,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("Pressure footprint"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let buffer = |label, size, usage| {
            device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let params = buffer(
            "Ship-wave step",
            32,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        // A holds unquantized elevation, upward speed and the last pressure
        // between frames. B holds the row transforms. Each pair of mirrored
        // columns evolves in place without storing a full Fourier spectrum.
        let a = buffer("Ship-wave history", BYTES, BufferUsages::STORAGE);
        let b = buffer("Ship-wave transform", BYTES, BufferUsages::STORAGE);
        let shader = format!("const N: u32 = {N}u;\n{}", include_str!("pressure.wgsl"));
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Moving pressure spectrum"),
            source: ShaderSource::Wgsl(shader.into()),
        });
        let stage =
            |name, entries: &[(u32, Resource<'_>)]| Stage::new(device, &module, name, entries);
        let stages = [
            stage(
                "pressure_rows",
                &[
                    (0, params.as_entire_binding()),
                    (1, a.as_entire_binding()),
                    (2, b.as_entire_binding()),
                    (3, Resource::TextureView(footprint)),
                    (4, Resource::Sampler(&sampler)),
                ],
            ),
            stage(
                "gravity_waves",
                &[(0, params.as_entire_binding()), (2, b.as_entire_binding())],
            ),
            stage(
                "pressure_surface",
                &[
                    (0, params.as_entire_binding()),
                    (1, b.as_entire_binding()),
                    (2, a.as_entire_binding()),
                    (3, Resource::TextureView(footprint)),
                    (4, Resource::Sampler(&sampler)),
                    (5, Resource::TextureView(&field)),
                ],
            ),
        ];
        Self {
            meters,
            field,
            params,
            stages,
            initialized: false,
        }
    }

    /// Stable 1024² RGBA16Float texture. X is elevation in metres, Y is upward
    /// velocity in m/s and ZW is the spectral height gradient in X and Z.
    /// A host may composite non-propagating local displacement here after
    /// each update. The next step uses separate persistent spectral state.
    pub fn field(&self) -> &TextureView {
        &self.field
    }

    /// Encode once per submission after drawing the footprint. The centre
    /// delta is new minus old, in metres, after subtracting integrated current.
    /// Pass `reset` on a seek or discontinuity to seed a resting depression.
    /// Gaps over 0.1 s and moves beyond the absorber also reset the field.
    pub fn update(
        &mut self,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        delta_center_meters: Vec2,
        dt: f32,
        reset: bool,
    ) {
        assert!(dt.is_finite() && dt >= 0. && delta_center_meters.is_finite());
        let reset = reset
            || !self.initialized
            || dt > 0.1
            || delta_center_meters.abs().max_element() >= self.meters * 0.15;
        if dt == 0. && delta_center_meters == Vec2::ZERO && !reset {
            return;
        }
        let shift = if reset {
            Vec2::ZERO
        } else {
            delta_center_meters
        };
        let params = [
            shift.x,
            shift.y,
            dt,
            self.meters,
            if reset { 1. } else { 0. },
            0.,
            0.,
            0.,
        ];
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&params));
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Dispersive wake"),
            timestamp_writes: None,
        });
        // The middle pass owns two opposite columns per workgroup.
        for (stage, groups) in self.stages.iter().zip([N, N / 2, N]) {
            pass.set_pipeline(&stage.pipeline);
            pass.set_bind_group(0, &stage.bind, &[]);
            pass.dispatch_workgroups(groups, 1, 1);
        }
        self.initialized = true;
    }
}
