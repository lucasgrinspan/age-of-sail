use super::{
    gpu::*,
    lighting::Globals,
    sky::{COMMON, World},
};
use glam::{Mat4, Vec3, vec4};
use wgpu::{BindingResource::TextureView as View, *};

struct History {
    eye: Vec3,
    vp: Mat4,
    ship: Mat4,
    flash: f32,
    time: f32,
    frame: usize,
}
struct Images {
    bloom: [TextureView; 2],
    temporal: [TextureView; 2],
    stages: [[BindGroup; 3]; 2],
}

impl Images {
    fn new(d: &Device, layout: &BindGroupLayout, scene: &TextureView, size: [u32; 2]) -> Self {
        let bloom =
            ["Glare A", "Glare B"].map(|name| target(d, name, size.map(|n| n.div_ceil(4)), HDR, 1));
        let temporal = ["Radiance A", "Radiance B"].map(|name| target(d, name, size, HDR, 1));
        let stages = [0, 1].map(|i| {
            [
                bind(
                    d,
                    layout,
                    "Previous frame",
                    &[View(scene), View(&temporal[1 - i])],
                ),
                bind(
                    d,
                    layout,
                    "Resolved, bloom A",
                    &[View(&temporal[i]), View(&bloom[0])],
                ),
                bind(
                    d,
                    layout,
                    "Resolved, bloom B",
                    &[View(&temporal[i]), View(&bloom[1])],
                ),
            ]
        });
        Self {
            bloom,
            temporal,
            stages,
        }
    }
}

/// Temporal resolve with a moving frame for the flagship, separable highlight
/// bloom, filmic mapping and optional pixel presentation. All history lives
/// on the display side of the fixed-tick simulation boundary.
pub struct Post {
    layout: BindGroupLayout,
    stages: [RenderPipeline; 5],
    images: Images,
    history: Option<History>,
}
impl Post {
    pub fn new(
        d: &Device,
        world: &World,
        scene: &TextureView,
        size: [u32; 2],
        output: TextureFormat,
    ) -> Self {
        let layout = layout(d, "Post", ShaderStages::FRAGMENT, &[TEX, TEX]);
        let module = shader(
            d,
            "Post",
            &[
                &COMMON,
                include_str!("shaders/post.wgsl"),
                include_str!("shaders/temporal.wgsl"),
            ],
        );
        let stages = ["temporal", "bloom_down", "bloom_x", "bloom_y", "composite"].map(|entry| {
            Draw {
                name: entry,
                groups: &[&world.layout, &layout],
                shader: &module,
                vs: "screen",
                fs: Some(entry),
                buffers: &[],
                format: if entry == "composite" { output } else { HDR },
                samples: 1,
                depth: None,
                blend: None,
            }
            .build(d)
        });
        let images = Images::new(d, &layout, scene, size);
        Self {
            layout,
            stages,
            images,
            history: None,
        }
    }
    pub fn resize(&mut self, d: &Device, scene: &TextureView, size: [u32; 2]) {
        self.images = Images::new(d, &self.layout, scene, size);
        self.reset();
    }
    pub fn reset(&mut self) {
        self.history = None;
    }

    pub fn prepare(&mut self, g: &mut Globals, ship: Mat4, enabled: bool) {
        if let Some(h) = &mut self.history
            && (g.chart.z != 0. || g.chart.w != 0.)
        {
            let shift = Vec3::new(g.chart.z, 0., g.chart.w);
            h.eye += shift;
            h.ship.w_axis += shift.extend(0.);
            h.vp *= Mat4::from_translation(-shift);
        }
        let vp = g.vp;
        let eye = g.eye.truncate();
        let mut frame = 0;
        if let Some(previous) = &self.history
            && enabled
        {
            let dt = g.eye.w - previous.time;
            // First sample after a cut or a long seek starts a new history.
            if (0.0..0.12).contains(&dt) && eye.distance(previous.eye) < g.ship.w * 0.32 {
                frame = previous.frame + 1;
                let delta = ship * previous.ship.inverse();
                g.ship_back = delta.inverse();
                g.last_vp = previous.vp;
                g.last_eye = previous.eye.extend(dt);
                let flash_change = (g.modes.w - previous.flash).abs();
                // Zero-mean rotated sub-pixel offsets. Keep history on an
                // unjittered grid even when only the camera is moving.
                const SEQUENCE: [[f32; 2]; 8] = [
                    [0.0625, -0.1875],
                    [-0.0625, 0.1875],
                    [0.3125, 0.0625],
                    [-0.1875, -0.3125],
                    [-0.4375, 0.3125],
                    [0.1875, 0.4375],
                    [0.4375, -0.4375],
                    [-0.3125, -0.0625],
                ];
                let [x, y] = SEQUENCE[frame % 8];
                let jitter = vec4(
                    x / g.lens.x,
                    y / g.lens.y,
                    1. / (1. + 8. * flash_change),
                    1.,
                );
                g.temporal = jitter;
                let transform =
                    Mat4::from_translation(Vec3::new(jitter.x * 2., -jitter.y * 2., 0.));
                g.vp = transform * vp;
                g.inv_vp = g.vp.inverse();
                g.mirror_vp = transform * g.mirror_vp;
            }
        }
        self.history = Some(History {
            eye,
            vp,
            ship,
            flash: g.modes.w,
            time: g.eye.w,
            frame,
        });
    }
    pub fn draw(&self, encoder: &mut CommandEncoder, world: &World, output: &TextureView) {
        let ping = self.history.as_ref().map_or(0, |h| h.frame % 2);
        let images = &self.images;
        let outputs = [
            &images.temporal[ping],
            &images.bloom[0],
            &images.bloom[1],
            &images.bloom[0],
            output,
        ];
        for ((stage, dest), binding) in self.stages.iter().zip(outputs).zip([0, 2, 1, 2, 1]) {
            let mut p = pass(encoder, "Film", Some(dest), None, None, true);
            p.set_pipeline(stage);
            p.set_bind_group(0, &world.bind, &[]);
            p.set_bind_group(1, &images.stages[ping][binding], &[]);
            p.draw(0..3, 0..1);
        }
    }
}
