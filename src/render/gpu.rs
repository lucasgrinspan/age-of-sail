//! A few deliberately small wgpu helpers. All render passes use the same
//! handedness, reverse-Z depth test and scene-linear RGB.
use anyhow::{Context, Result};
use wgpu::util::DeviceExt;
use wgpu::*;

pub const HDR: TextureFormat = TextureFormat::Rgba16Float;
pub const DEPTH: TextureFormat = TextureFormat::Depth32Float;
pub const SAMPLES: u32 = 4;
pub(super) const MULTI_DRAW: Features =
    Features::MULTI_DRAW_INDIRECT_COUNT.union(Features::INDIRECT_FIRST_INSTANCE);

pub struct Gpu {
    pub device: Device,
    pub queue: Queue,
    pub adapter: Adapter,
}

impl Gpu {
    pub fn instance() -> Instance {
        Instance::new(InstanceDescriptor::new_without_display_handle_from_env())
    }

    pub fn new(instance: &Instance, surface: Option<&Surface<'_>>) -> Result<Self> {
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference: PowerPreference::HighPerformance,
            compatible_surface: surface,
            ..Default::default()
        }))
        .context("No compatible GPU found")?;
        let info = adapter.get_info();
        eprintln!("{} · {:?} · {}", info.name, info.backend, info.driver_info);
        // Use native multi-draw for large fleets where supported. The same
        // draw list also works on adapters with only standard direct draws.
        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            required_features: if adapter.features().contains(MULTI_DRAW) {
                MULTI_DRAW
            } else {
                Features::empty()
            },
            label: Some("Age of Sail"),
            ..Default::default()
        }))
        .context("Creating graphics device")?;
        Ok(Self {
            device,
            queue,
            adapter,
        })
    }

    pub fn wait(&self) -> Result<()> {
        self.device.poll(PollType::wait_indefinitely())?;
        Ok(())
    }
}

pub fn buffer<T: bytemuck::Pod>(
    device: &Device,
    name: &str,
    data: &[T],
    usage: BufferUsages,
) -> Buffer {
    device.create_buffer_init(&util::BufferInitDescriptor {
        label: Some(name),
        contents: bytemuck::cast_slice(data),
        usage,
    })
}

/// Grow-only buffer for streamed meshes. An empty batch just draws zero elements.
pub struct Stream {
    pub buffer: Buffer,
    label: &'static str,
}

impl Stream {
    pub fn new(device: &Device, label: &'static str, usage: BufferUsages) -> Self {
        let buffer = device.create_buffer(&BufferDescriptor {
            label: Some(label),
            size: 256,
            usage: usage | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { buffer, label }
    }

    pub fn upload<T: bytemuck::Pod>(&mut self, gpu: &Gpu, items: &[T]) {
        if items.is_empty() {
            return;
        }
        let bytes = bytemuck::cast_slice(items);
        self.reserve(&gpu.device, bytes.len());
        gpu.queue.write_buffer(&self.buffer, 0, bytes);
    }

    /// Concatenate separately generated meshes directly in one mapped
    /// staging region. Skip the second, frame-sized allocation on the CPU.
    pub fn pieces<'a, T: bytemuck::Pod>(
        &mut self,
        gpu: &Gpu,
        count: usize,
        slices: impl Iterator<Item = &'a [T]>,
    ) {
        let bytes = count * size_of::<T>();
        let Some(size) = BufferSize::new(bytes as u64) else {
            return;
        };
        self.reserve(&gpu.device, bytes);
        let mut dst = gpu
            .queue
            .write_buffer_with(&self.buffer, 0, size)
            .expect("Mapped staging region");
        let mut offset = 0;
        for slice in slices {
            let part = bytemuck::cast_slice(slice);
            dst.slice(offset..offset + part.len()).copy_from_slice(part);
            offset += part.len();
        }
        debug_assert_eq!(offset, bytes);
    }

    fn reserve(&mut self, device: &Device, bytes: usize) {
        if self.buffer.size() < bytes as u64 {
            self.buffer = device.create_buffer(&BufferDescriptor {
                label: Some(self.label),
                size: bytes.next_power_of_two() as u64,
                usage: self.buffer.usage(),
                mapped_at_creation: false,
            });
        }
    }
}

pub fn texture(
    device: &Device,
    name: &str,
    [width, height]: [u32; 2],
    format: TextureFormat,
    samples: u32,
    usage: TextureUsages,
) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some(name),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: samples,
        dimension: TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

pub fn target(
    device: &Device,
    name: &str,
    size: [u32; 2],
    format: TextureFormat,
    samples: u32,
) -> TextureView {
    texture(
        device,
        name,
        size,
        format,
        samples,
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
    )
    .create_view(&Default::default())
}

pub fn sampler(device: &Device, repeat_u: bool, repeat_v: bool) -> Sampler {
    let addr = |repeat| {
        if repeat {
            AddressMode::Repeat
        } else {
            AddressMode::ClampToEdge
        }
    };
    device.create_sampler(&SamplerDescriptor {
        address_mode_u: addr(repeat_u),
        address_mode_v: addr(repeat_v),
        address_mode_w: addr(repeat_v),
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        mipmap_filter: MipmapFilterMode::Linear,
        ..Default::default()
    })
}

pub fn float_tex(view_dimension: TextureViewDimension) -> BindingType {
    BindingType::Texture {
        sample_type: TextureSampleType::Float { filterable: true },
        view_dimension,
        multisampled: false,
    }
}

pub fn storage_tex(format: TextureFormat, view_dimension: TextureViewDimension) -> BindingType {
    BindingType::StorageTexture {
        access: StorageTextureAccess::WriteOnly,
        format,
        view_dimension,
    }
}

pub const TEX: BindingType = BindingType::Texture {
    sample_type: TextureSampleType::Float { filterable: true },
    view_dimension: TextureViewDimension::D2,
    multisampled: false,
};

pub const SAMPLER: BindingType = BindingType::Sampler(SamplerBindingType::Filtering);
pub const UNIFORM: BindingType = BindingType::Buffer {
    ty: BufferBindingType::Uniform,
    has_dynamic_offset: false,
    min_binding_size: None,
};

pub fn layout(
    device: &Device,
    name: &str,
    stages: ShaderStages,
    types: &[BindingType],
) -> BindGroupLayout {
    let entries: Vec<_> = types
        .iter()
        .enumerate()
        .map(|(i, ty)| BindGroupLayoutEntry {
            binding: i as u32,
            visibility: stages,
            ty: *ty,
            count: None,
        })
        .collect();
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some(name),
        entries: &entries,
    })
}

pub fn bind(
    device: &Device,
    layout: &BindGroupLayout,
    name: &str,
    items: &[BindingResource<'_>],
) -> BindGroup {
    let entries: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(i, r)| BindGroupEntry {
            binding: i as u32,
            resource: r.clone(),
        })
        .collect();
    device.create_bind_group(&BindGroupDescriptor {
        label: Some(name),
        layout,
        entries: &entries,
    })
}

pub fn shader(device: &Device, name: &str, source: &[&str]) -> ShaderModule {
    device.create_shader_module(ShaderModuleDescriptor {
        label: Some(name),
        source: ShaderSource::Wgsl(source.join("\n").into()),
    })
}

fn pipeline_layout(device: &Device, name: &str, groups: &[&BindGroupLayout]) -> PipelineLayout {
    let layouts: Vec<_> = groups.iter().copied().map(Some).collect();
    device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some(name),
        bind_group_layouts: &layouts,
        ..Default::default()
    })
}

pub fn compute(
    device: &Device,
    name: &str,
    groups: &[&BindGroupLayout],
    module: &ShaderModule,
    entry: &str,
) -> ComputePipeline {
    device.create_compute_pipeline(&ComputePipelineDescriptor {
        label: Some(name),
        layout: Some(&pipeline_layout(device, name, groups)),
        module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

pub fn dispatch(
    encoder: &mut CommandEncoder,
    label: &str,
    pipeline: &ComputePipeline,
    groups: &[&BindGroup],
    grid: [u32; 3],
) {
    let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
        label: Some(label),
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    for (i, group) in groups.iter().enumerate() {
        pass.set_bind_group(i as u32, *group, &[]);
    }
    pass.dispatch_workgroups(grid[0], grid[1], grid[2]);
}

pub struct Draw<'a> {
    pub name: &'a str,
    pub groups: &'a [&'a BindGroupLayout],
    pub shader: &'a ShaderModule,
    pub vs: &'a str,
    pub fs: Option<&'a str>,
    pub buffers: &'a [Option<VertexBufferLayout<'a>>],
    pub format: TextureFormat,
    pub samples: u32,
    pub depth: Option<bool>,
    pub blend: Option<BlendState>,
}

impl Draw<'_> {
    pub fn build(&self, device: &Device) -> RenderPipeline {
        let color = [Some(ColorTargetState {
            format: self.format,
            blend: self.blend,
            write_mask: ColorWrites::ALL,
        })];
        device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some(self.name),
            layout: Some(&pipeline_layout(device, self.name, self.groups)),
            vertex: VertexState {
                module: self.shader,
                entry_point: Some(self.vs),
                buffers: self.buffers,
                compilation_options: Default::default(),
            },
            primitive: PrimitiveState::default(),
            depth_stencil: self.depth.map(|write| DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(write),
                depth_compare: Some(CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: MultisampleState {
                count: self.samples,
                ..Default::default()
            },
            fragment: self.fs.map(|entry| FragmentState {
                module: self.shader,
                entry_point: Some(entry),
                targets: &color,
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

pub fn pass<'a>(
    encoder: &'a mut CommandEncoder,
    name: &str,
    color: Option<&TextureView>,
    resolve: Option<&TextureView>,
    depth: Option<&TextureView>,
    clear: bool,
) -> RenderPass<'a> {
    let colors = [color.map(|view| RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: resolve,
        ops: Operations {
            load: if clear {
                LoadOp::Clear(Color::TRANSPARENT)
            } else {
                LoadOp::Load
            },
            store: StoreOp::Store,
        },
    })];
    encoder.begin_render_pass(&RenderPassDescriptor {
        label: Some(name),
        color_attachments: if color.is_some() { &colors } else { &[] },
        depth_stencil_attachment: depth.map(|view| RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(Operations {
                load: if clear {
                    LoadOp::Clear(0.)
                } else {
                    LoadOp::Load
                },
                store: StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}
