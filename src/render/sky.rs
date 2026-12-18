use super::{gpu::*, lighting::Globals, noise};
use bytemuck::Zeroable;
use wgpu::{
    BindingResource::{Sampler as Samp, TextureView as View},
    *,
};

pub static COMMON: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    [
        ocean::WIND_WGSL,
        include_str!("shaders/common.wgsl"),
        include_str!("shaders/shore.wgsl"),
    ]
    .join("\n")
});
pub const LIGHTING: &str = include_str!("shaders/lighting.wgsl");

pub struct World {
    pub layout: BindGroupLayout,
    pub bind: BindGroup,
    pub globals: Buffer,
    runup: Buffer,
    packed: Vec<[u32; 4]>,
    noise: TextureView,
    volume: TextureView,
}

impl World {
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let globals = buffer(
            device,
            "Scene",
            &[Globals::zeroed()],
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        let (noise, volume) = noise::bake(gpu);
        // The volumetric cloud noise is consumed only by compute. This
        // leaves the sixteenth fragment slot for the four coastal layers.
        let all = ShaderStages::VERTEX_FRAGMENT | ShaderStages::COMPUTE;
        let entries = [
            UNIFORM,
            SAMPLER,
            SAMPLER,
            TEX,
            float_tex(TextureViewDimension::D3),
            float_tex(TextureViewDimension::D2Array),
            BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        ]
        .into_iter()
        .enumerate()
        .map(|(i, ty)| BindGroupLayoutEntry {
            binding: i as u32,
            ty,
            visibility: if i == 4 { ShaderStages::COMPUTE } else { all },
            count: None,
        })
        .collect::<Vec<_>>();
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Scene"),
            entries: &entries,
        });
        let coast = ocean::GpuCoast::placeholder(device);
        let runup = device.create_buffer(&BufferDescriptor {
            label: Some("Shoreline water and wet stone"),
            // The packed surface, an impact header and at most one
            // spray source per cell.
            size: ((2 * passage::surf::SIZE.pow(2) + 1) * 16) as u64,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = Self::group(device, &layout, &globals, &noise, &volume, &coast, &runup);
        Self {
            layout,
            bind,
            globals,
            runup,
            packed: Vec::new(),
            noise,
            volume,
        }
    }

    fn group(
        device: &Device,
        layout: &BindGroupLayout,
        globals: &Buffer,
        noise: &TextureView,
        volume: &TextureView,
        coast: &TextureView,
        runup: &Buffer,
    ) -> BindGroup {
        bind(
            device,
            layout,
            "Scene",
            &[
                globals.as_entire_binding(),
                Samp(&sampler(device, true, true)),
                Samp(&sampler(device, false, false)),
                View(noise),
                View(volume),
                View(coast),
                runup.as_entire_binding(),
            ],
        )
    }

    /// Four packed half pairs keep the fragment texture count within
    /// the portable limit of sixteen. No copy back to the host.
    pub fn upload_surf(&mut self, queue: &Queue, patch: &passage::surf::Surf, offset: f32) {
        use half::f16;
        const { assert!(passage::surf::SIZE == 256) }
        if patch.cells().len() == 0 {
            return;
        }
        let values = &mut self.packed;
        let header = passage::surf::SIZE.pow(2);
        values.resize(header + 1, [0; 4]);
        values.fill([0; 4]);
        for (i, w) in patch.cells() {
            let surface = w.height + w.rise * offset;
            values[i] = bytemuck::cast(
                [
                    surface,
                    w.foam,
                    w.stain,
                    1.,
                    w.slope.x,
                    w.slope.y,
                    w.velocity.x,
                    w.velocity.y,
                ]
                .map(|v| f16::from_f32(v * w.weight).to_bits()),
            );
        }
        // Inverse-transform sampling apportions airborne spray by the
        // local incident power. Positions are relative to the grid centre
        // to keep half-precision placement accurate across a rebase.
        let mut energy = 0.;
        let center = patch.center();
        let pair =
            |x: f32, y: f32| -> u32 { bytemuck::cast([x, y].map(|v| f16::from_f32(v).to_bits())) };
        for hit in patch.impacts() {
            energy += hit.power();
            let p = hit.position;
            values.push([
                energy.to_bits(),
                pair(p.x - center.x, p.z - center.y),
                pair(p.y + offset * hit.rise, hit.rise),
                pair(hit.toward.x * hit.speed, hit.toward.y * hit.speed),
            ]);
        }
        values[header] = [patch.impacts().len() as u32, energy.to_bits(), 0, 0];
        queue.write_buffer(&self.runup, 0, bytemuck::cast_slice(values));
    }

    pub fn set_coast(&mut self, device: &Device, coast: &TextureView) {
        self.bind = Self::group(
            device,
            &self.layout,
            &self.globals,
            &self.noise,
            &self.volume,
            coast,
            &self.runup,
        );
    }
}

pub struct Sky {
    pub layout: BindGroupLayout,
    pub bind: BindGroup,
    pub shadow: TextureView,
    pub far: TextureView,
    pub mirror: RenderPipeline,
    sun_job: ComputePipeline,
    sun_bind: BindGroup,
    cloud_job: ComputePipeline,
    cloud_bind: BindGroup,
    background: RenderPipeline,
}

pub const PROJECTION: u32 = 384;
const VAPOR: &str = include_str!("shaders/vapor.wgsl");
const SIZE: [u32; 2] = [2560, 640];

impl Sky {
    pub fn new(device: &Device, world: &World) -> Self {
        let map = texture(
            device,
            "Cloud radiance & transmittance",
            SIZE,
            HDR,
            1,
            TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING,
        )
        .create_view(&Default::default());
        let format = TextureFormat::Rgba8Unorm;
        let sunlight = texture(
            device,
            "Light through clouds",
            [PROJECTION; 2],
            format,
            1,
            TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING,
        )
        .create_view(&Default::default());
        let sun_layout = layout(
            device,
            "Light columns",
            ShaderStages::COMPUTE,
            &[storage_tex(format, TextureViewDimension::D2)],
        );
        let sun_bind = bind(device, &sun_layout, "Sun map", &[View(&sunlight)]);
        let sun_shader = shader(
            device,
            "Project cloud shadows",
            &[&COMMON, VAPOR, include_str!("shaders/sunpatch.wgsl")],
        );
        let sun_job = compute(
            device,
            "Trace light",
            &[&world.layout, &sun_layout],
            &sun_shader,
            "project_clouds",
        );
        let cloud_layout = layout(
            device,
            "Cloud target",
            ShaderStages::COMPUTE,
            &[storage_tex(HDR, TextureViewDimension::D2), TEX],
        );
        let cloud_bind = bind(
            device,
            &cloud_layout,
            "Cloud target",
            &[View(&map), View(&sunlight)],
        );
        let cs = shader(
            device,
            "Sky cache",
            &[&COMMON, VAPOR, include_str!("shaders/clouds.wgsl")],
        );
        let cloud_job = compute(
            device,
            "Clouds",
            &[&world.layout, &cloud_layout],
            &cs,
            "sky_job",
        );

        let far = target(device, "Wide shadows", [3072, 3072], DEPTH, 1);
        let shadow = target(device, "Sun visibility", [2048, 2048], DEPTH, 1);
        let layout = layout(
            device,
            "Lighting",
            ShaderStages::VERTEX_FRAGMENT,
            &[
                TEX,
                SAMPLER,
                BindingType::Texture {
                    sample_type: TextureSampleType::Depth,
                    view_dimension: TextureViewDimension::D2,
                    multisampled: false,
                },
                BindingType::Sampler(SamplerBindingType::Comparison),
                BindingType::Texture {
                    sample_type: TextureSampleType::Depth,
                    view_dimension: TextureViewDimension::D2,
                    multisampled: false,
                },
                TEX,
            ],
        );
        let pcf = device.create_sampler(&SamplerDescriptor {
            compare: Some(CompareFunction::GreaterEqual),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let bind = bind(
            device,
            &layout,
            "Lighting",
            &[
                View(&map),
                Samp(&sampler(device, true, false)),
                View(&shadow),
                Samp(&pcf),
                View(&far),
                View(&sunlight),
            ],
        );
        let vs = shader(device, "Upper hemisphere", &[&COMMON, LIGHTING]);
        let mut draw = Draw {
            name: "Sky",
            groups: &[&world.layout, &layout],
            shader: &vs,
            vs: "screen",
            fs: Some("background"),
            buffers: &[],
            format: HDR,
            samples: SAMPLES,
            depth: Some(false),
            blend: None,
        };
        let background = draw.build(device);
        draw.samples = 1;
        draw.fs = Some("mirror_sky");
        let mirror = draw.build(device);
        Self {
            layout,
            bind,
            shadow,
            far,
            mirror,
            sun_job,
            sun_bind,
            cloud_job,
            cloud_bind,
            background,
        }
    }

    pub fn update(&self, encoder: &mut CommandEncoder, world: &World, stride: u32) {
        dispatch(
            encoder,
            "Direct irradiance",
            &self.sun_job,
            &[&world.bind, &self.sun_bind],
            [PROJECTION / 8, PROJECTION / 8, 1],
        );
        dispatch(
            encoder,
            "March clouds",
            &self.cloud_job,
            &[&world.bind, &self.cloud_bind],
            [SIZE[0].div_ceil(8 * stride), SIZE[1].div_ceil(8), 1],
        );
    }

    pub fn draw(&self, pass: &mut RenderPass<'_>, world: &World) {
        pass.set_pipeline(&self.background);
        pass.set_bind_group(0, &world.bind, &[]);
        pass.set_bind_group(1, &self.bind, &[]);
        pass.draw(0..3, 0..1);
    }
}
