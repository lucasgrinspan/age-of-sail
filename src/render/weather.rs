//! White water is on the wave field, airborne drops are drawn separately.
//! These particles are visual only, and never need a GPU readback.
mod lighting;
mod mist;
#[cfg(test)]
mod tests;
use super::breakers::{Breakers, Spray};
use super::{
    gpu::*,
    sky::{COMMON, World},
};
use mist::Mist;
use ocean::GpuOcean;
use wgpu::{BindingResource::TextureView as View, *};

const COUNT: u32 = 128 * 1248;
const TOTAL: u32 = COUNT + 98_304;

/// Deterministic distant sheet lightning. The sound cue crosses the same
/// event several seconds later. Returns light intensity and bolt azimuth.
pub fn lightning(seconds: f64, storm: f32) -> (f32, f32) {
    let slot = ((seconds + 6.) / 13.7).floor();
    let fraction = |x: f64| (x.sin() * 43768.216).rem_euclid(1.) as f32;
    let offset = 2.7 * fraction(slot * 171. + 0.19);
    let age = (seconds + 6. - slot * 13.7) as f32 - 8.44 - offset;
    if !(0.0..1.25).contains(&age) || storm < 0.64 {
        return (0., 0.);
    }
    let flash = (-age * 7.7).exp() + 0.52 * (-(age - 0.26).abs() * 24.).exp();
    let azimuth = if slot == 0. {
        1.265
    } else {
        fraction(slot * 117. + 0.21) * std::f32::consts::TAU - 1.67
    };
    (flash * ((storm - 0.64) / 0.36).clamp(0., 1.), azimuth)
}

pub struct WeatherFx {
    seeds: ComputePipeline,
    emitters: BindGroup,
    drops: Buffer,
    crests: Spray,
    light: lighting::Light,
    spray: RenderPipeline,
    rain: RenderPipeline,
    mist: Mist,
}

impl WeatherFx {
    pub fn new(
        device: &Device,
        world: &World,
        waves: &GpuOcean,
        depth: &TextureView,
        points: &Buffer,
        breakers: &Breakers,
    ) -> Self {
        let drops = device.create_buffer(&BufferDescriptor {
            label: Some("Airborne spindrift"),
            size: u64::from(TOTAL) * 48,
            usage: BufferUsages::STORAGE
                | BufferUsages::VERTEX
                | BufferUsages::COPY_DST
                | BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let crests = Spray::new(device, world, breakers, &drops);
        let light = lighting::Light::new(device, world, &drops, &crests.arguments);
        let array = float_tex(TextureViewDimension::D2Array);
        let layout = layout(
            device,
            "Breaking wave sources",
            ShaderStages::COMPUTE,
            &[
                array,
                array,
                BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ],
        );
        let emitters = bind(
            device,
            &layout,
            "Spindrift",
            &[
                View(waves.displacement()),
                View(waves.surface()),
                drops.as_entire_binding(),
                points.as_entire_binding(),
            ],
        );
        let seed = shader(
            device,
            "Surface emission",
            &[&COMMON, include_str!("shaders/seeds.wgsl")],
        );
        let seeds = compute(
            device,
            "Crest & bow spray",
            &[&world.layout, &layout],
            &seed,
            "birth",
        );
        let module = shader(
            device,
            "Rain & spray",
            &[
                &COMMON,
                &lighting::SPRAY,
                include_str!("shaders/weather.wgsl"),
            ],
        );
        let blend = BlendState {
            color: BlendState::ALPHA_BLENDING.color,
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        };
        let buffers = [Some(VertexBufferLayout {
            array_stride: 48,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4],
        })];
        let mut descriptor = Draw {
            name: "Flying spray",
            groups: &[&world.layout, &light.layout],
            shader: &module,
            vs: "spray",
            fs: Some("spume"),
            buffers: &buffers,
            format: HDR,
            samples: SAMPLES,
            depth: Some(false),
            blend: Some(blend),
        };
        let spray = descriptor.build(device);
        let mist = Mist::new(device, world, depth, &module, &descriptor);
        descriptor.name = "Driving rain";
        descriptor.vs = "rain";
        descriptor.fs = Some("droplet");
        descriptor.buffers = &[];
        let rain = descriptor.build(device);
        Self {
            seeds,
            emitters,
            drops,
            crests,
            light,
            mist,
            spray,
            rain,
        }
    }

    pub fn resize(&mut self, device: &Device, depth: &TextureView) {
        self.mist.resize(device, depth);
    }

    pub fn scatter(&self, encoder: &mut CommandEncoder, world: &World, out: &TextureView) {
        self.mist.draw(
            encoder,
            world,
            &self.drops,
            &self.crests.arguments,
            &self.light.sample,
            out,
        );
    }

    pub fn update(&self, gpu: &Gpu, encoder: &mut CommandEncoder, world: &World, reset: bool) {
        // A relaunch clears the active generations. Lighting changes and
        // camera cuts re-draw the sky, but leave every flight intact.
        if reset {
            encoder.clear_buffer(&self.drops, 0, Some(u64::from(COUNT) * 48));
        }
        dispatch(
            encoder,
            "Emit spray",
            &self.seeds,
            &[&world.bind, &self.emitters],
            [COUNT / 128, 1, 1],
        );
        self.crests.update(gpu, encoder, world, COUNT);
        self.light.update(encoder, world, TOTAL);
    }

    pub fn draw(&self, pass: &mut RenderPass<'_>, world: &World, rain: f32) {
        pass.set_pipeline(&self.spray);
        pass.set_bind_group(0, &world.bind, &[]);
        pass.set_bind_group(1, &self.light.sample, &[]);
        pass.set_vertex_buffer(0, self.drops.slice(..));
        pass.draw_indirect(&self.crests.arguments, 0);
        if rain > 0.001 {
            pass.set_pipeline(&self.rain);
            pass.draw(0..6, 0..(8000. + rain * 38000.) as u32);
        }
    }
}
