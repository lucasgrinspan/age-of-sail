//! A single streamed batch for nautical instruments, lines and type.
//! Cache rasterized glyphs at their final display resolution. UI is never
//! run through the scene's temporal or pixel filters.
use ab_glyph::{Font, FontArc, FontVec, ScaleFont};
use age_of_sail::render::gpu::*;
use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec4, vec2};
use std::collections::HashMap;
use wgpu::*;

const SIDE: u32 = 2048;
const DOT: Vec2 = Vec2::splat(0.5 / SIDE as f32);
#[derive(Copy, Clone, PartialEq, Eq, Hash)]
pub enum Face {
    Body,
    Title,
}
pub const LEFT: f32 = 0.;
pub const CENTER: f32 = 0.5;
pub const RIGHT: f32 = 1.;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct Vertex {
    point: Vec2,
    uv: Vec2,
    color: Vec4,
}
#[derive(Clone, Copy)]
struct Stamp {
    offset: Vec2,
    size: Vec2,
    uv: Vec2,
    width: f32,
}
struct Fonts {
    body: FontArc,
    title: FontArc,
    pixels: Vec<u8>,
    next: [u32; 2],
    bottom: u32,
    map: HashMap<(Face, u16, char), Stamp>,
    dirty: bool,
}
fn typefaces() -> (FontArc, FontArc) {
    use fontdb::{Family::Name, Query};
    let mut library = fontdb::Database::new();
    library.load_system_fonts();
    let family = |list: &[fontdb::Family<'_>]| {
        let id = library.query(&Query {
            families: list,
            ..Default::default()
        })?;
        library.with_face_data(id, |data, index| {
            FontVec::try_from_vec_and_index(data.to_vec(), index)
                .ok()
                .map(FontArc::new)
        })?
    };
    let body = family(&[
        Name("Ubuntu"),
        Name("Segoe UI"),
        Name("Helvetica Neue"),
        Name("DejaVu Sans"),
    ])
    .unwrap_or_else(|| FontArc::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).unwrap());
    let title = family(&[
        Name("Baskerville"),
        Name("Georgia"),
        Name("Liberation Serif"),
        Name("Times New Roman"),
        Name("DejaVu Serif"),
    ])
    .unwrap_or_else(|| body.clone());
    (body, title)
}
impl Fonts {
    fn new() -> Self {
        let (body, title) = typefaces();
        let mut pixels = vec![0; (SIDE * SIDE) as usize];
        pixels[0] = 255;
        Self {
            body,
            title,
            pixels,
            next: [4, 2],
            bottom: 3,
            map: HashMap::new(),
            dirty: true,
        }
    }
    fn stamp(&mut self, face: Face, px: u16, ch: char) -> Stamp {
        let key = (face, px, ch);
        if let Some(stamp) = self.map.get(&key) {
            return *stamp;
        }
        let f = match face {
            Face::Body => &self.body,
            Face::Title => &self.title,
        }
        .as_scaled(f32::from(px));
        let glyph = f.scaled_glyph(ch);
        let width = f.h_advance(glyph.id);
        let mut stamp = Stamp {
            offset: Vec2::ZERO,
            uv: Vec2::ZERO,
            size: Vec2::ZERO,
            width,
        };
        if let Some(g) = f.outline_glyph(glyph) {
            let bb = g.px_bounds();
            stamp.offset = vec2(bb.min.x, bb.min.y);
            stamp.size = vec2(bb.width(), bb.height());
            let (w, h) = (bb.width() as u32, bb.height() as u32);
            if self.next[0] + w + 2 >= SIDE {
                self.next = [2, self.bottom + 3];
            }
            let [x, y] = self.next;
            // Space is reset at frame boundaries. Never evict glyphs that
            // are still referenced by previously batched quads.
            if y + h + 1 >= SIDE {
                return Stamp {
                    size: Vec2::ZERO,
                    ..stamp
                };
            }
            stamp.uv = vec2(x as f32, y as f32) / SIDE as f32;
            g.draw(|dx, dy, a| {
                self.pixels[((y + dy) * SIDE + x + dx) as usize] = (a * 255.).round() as u8;
            });
            self.bottom = self.bottom.max(y + h);
            self.next[0] += w + 3;
            self.dirty = true;
        }
        self.map.insert(key, stamp);
        stamp
    }
}

pub struct Ink {
    glyphs: Texture,
    hydrography: Texture,
    charted: bool,
    fonts: Fonts,
    pipeline: RenderPipeline,
    group: BindGroup,
    data: Stream,
    vertices: Vec<Vertex>,
    factor: Vec2,
    pub scale: f32,
    pub screen: Vec2,
}
impl Ink {
    pub fn new(gpu: &Gpu, format: TextureFormat) -> Self {
        let d = &gpu.device;
        let glyphs = texture(
            d,
            "Letterpress",
            [SIDE; 2],
            TextureFormat::R8Unorm,
            1,
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        );
        let hydrography = texture(
            d,
            "Pilotage chart",
            super::pilot::GRID,
            TextureFormat::R16Float,
            1,
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        );
        let layout = layout(
            d,
            "Letterpress",
            ShaderStages::FRAGMENT,
            &[TEX, SAMPLER, TEX],
        );
        let group = bind(
            d,
            &layout,
            "Letterpress",
            &[
                BindingResource::TextureView(&glyphs.create_view(&Default::default())),
                BindingResource::Sampler(&sampler(d, false, false)),
                BindingResource::TextureView(&hydrography.create_view(&Default::default())),
            ],
        );
        let module = shader(d, "Instruments", &[include_str!("ink.wgsl")]);
        let pipeline = Draw {
            name: "Instruments",
            groups: &[&layout],
            shader: &module,
            vs: "vertex",
            fs: Some("paint"),
            buffers: &[Some(VertexBufferLayout {
                array_stride: 32,
                step_mode: VertexStepMode::Vertex,
                attributes: &vertex_attr_array![0=>Float32x2,1=>Float32x2,2=>Float32x4],
            })],
            format,
            samples: 1,
            depth: None,
            blend: Some(BlendState::ALPHA_BLENDING),
        }
        .build(d);
        Self {
            glyphs,
            hydrography,
            charted: false,
            fonts: Fonts::new(),
            pipeline,
            group,
            data: Stream::new(d, "HUD", BufferUsages::VERTEX),
            vertices: Vec::with_capacity(8192),
            factor: Vec2::ZERO,
            scale: 1.,
            screen: Vec2::ZERO,
        }
    }
    pub fn begin(&mut self, [w, h]: [u32; 2]) {
        self.vertices.clear();
        let physical = vec2(w as f32, h as f32);
        self.scale = (physical.y / 900.)
            .clamp(0.88, 2.5)
            .min(physical.x / 960.)
            .min(physical.y / 580.);
        self.screen = physical / self.scale;
        self.factor = vec2(2., -2.) / self.screen;
        if self.fonts.bottom > SIDE * 3 / 4 {
            self.fonts.pixels[1..].fill(0);
            self.fonts.map.clear();
            self.fonts.next = [4, 2];
            self.fonts.bottom = 3;
            self.fonts.dirty = true;
        }
    }
    pub fn show(&mut self, gpu: &Gpu, out: &TextureView) {
        if self.fonts.dirty {
            gpu.queue.write_texture(
                self.glyphs.as_image_copy(),
                &self.fonts.pixels,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIDE),
                    rows_per_image: Some(SIDE),
                },
                Extent3d {
                    width: SIDE,
                    height: self.fonts.bottom + 1,
                    depth_or_array_layers: 1,
                },
            );
            self.fonts.dirty = false;
        }
        self.data.upload(gpu, &self.vertices);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut p = pass(&mut encoder, "Instruments", Some(out), None, None, false);
            p.set_pipeline(&self.pipeline);
            p.set_bind_group(0, &self.group, &[]);
            p.set_vertex_buffer(0, self.data.buffer.slice(..));
            p.draw(0..self.vertices.len() as u32, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
    fn vertex(&mut self, p: Vec2, uv: Vec2, c: Vec4) {
        let point = p * self.factor + vec2(-1., 1.);
        self.vertices.push(Vertex {
            point,
            uv,
            color: c,
        });
    }
    pub fn chart(&mut self, gpu: &Gpu, at: Vec2, size: Vec2, tide: f32, draft: f32) {
        if !self.charted {
            let data = super::pilot::soundings();
            gpu.queue.write_texture(
                self.hydrography.as_image_copy(),
                bytemuck::cast_slice(&data),
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.hydrography.width() * 2),
                    rows_per_image: None,
                },
                self.hydrography.size(),
            );
            self.charted = true;
        }
        let params = Vec4::new(tide, draft, size.x, size.y);
        for (x, y) in [(0., 0.), (1., 0.), (1., 1.), (1., 1.), (0., 1.), (0., 0.)] {
            self.vertex(at + size * vec2(x, y), vec2(x - 5., y), params);
        }
    }

    pub fn tri(&mut self, a: Vec2, b: Vec2, c: Vec2, tint: Vec4) {
        for p in [a, b, c] {
            self.vertex(p, DOT, tint);
        }
    }
    fn strip(&mut self, a: Vec2, b: Vec2, c: Vec2, d: Vec2, from: Vec4, to: Vec4) {
        for (p, tint) in [(a, from), (b, from), (c, to), (c, to), (d, to), (a, from)] {
            self.vertex(p, DOT, tint);
        }
    }
    pub fn fade(&mut self, p: Vec2, size: Vec2, from: Vec4, to: Vec4) {
        self.strip(
            p,
            p + vec2(size.x, 0.),
            p + size,
            p + vec2(0., size.y),
            from,
            to,
        );
    }
    /// Feather the instruments into a bright sky or a sun path. Negative
    /// texture coordinates select the falloff in the fragment shader.
    pub fn corner(&mut self, p: Vec2, size: Vec2, color: Vec4) {
        let q = Vec2::ZERO;
        for uv in [q, Vec2::X, Vec2::ONE, Vec2::ONE, Vec2::Y, q] {
            self.vertex(p + uv * size, uv - Vec2::X * 2., color);
        }
    }
    pub fn rect(&mut self, p: Vec2, size: Vec2, c: Vec4) {
        self.fade(p, size, c, c);
    }
    pub fn line(&mut self, a: Vec2, b: Vec2, width: f32, c: Vec4) {
        let n = (b - a).normalize_or_zero().perp();
        let half = n * (width * 0.5 - 0.375 / self.scale).max(0.);
        let feather = n * (width * 0.5 + 0.55 / self.scale);
        let tint = c.with_w(c.w * (width * self.scale).min(1.));
        let zero = c.with_w(0.);
        if half != Vec2::ZERO {
            self.strip(a - half, b - half, b + half, a + half, tint, tint);
        }
        self.strip(a - half, b - half, b - feather, a - feather, tint, zero);
        self.strip(a + half, b + half, b + feather, a + feather, tint, zero);
    }
    pub fn disk(&mut self, p: Vec2, r: f32, c: Vec4) {
        let mut last = p + Vec2::X * r;
        for i in 1..=96 {
            let next = p + Vec2::from_angle(std::f32::consts::TAU * i as f32 / 96.) * r;
            self.tri(p, last, next, c);
            last = next;
        }
    }
    pub fn ring(&mut self, p: Vec2, r: f32, width: f32, c: Vec4) {
        let mut last = p + Vec2::X * r;
        for i in 1..=144 {
            let next = p + Vec2::from_angle(std::f32::consts::TAU * i as f32 / 144.) * r;
            self.line(last, next, width, c);
            last = next;
        }
    }
    fn width(&mut self, face: Face, px: u16, text: &str) -> f32 {
        text.chars()
            .map(|ch| self.fonts.stamp(face, px, ch).width)
            .sum()
    }
    pub fn text(
        &mut self,
        face: Face,
        p: Vec2,
        align: f32,
        em: f32,
        color: Vec4,
        text: &str,
    ) -> f32 {
        let px = (em * self.scale).round().max(4.) as u16;
        let width = self.width(face, px, text);
        let mut origin = p * self.scale;
        origin.x -= width * align;
        for ch in text.chars() {
            let s = self.fonts.stamp(face, px, ch);
            if s.size != Vec2::ZERO {
                let pos = origin.round() + s.offset;
                for (x, y) in [(0., 0.), (1., 0.), (0., 1.), (1., 0.), (1., 1.), (0., 1.)] {
                    let d = vec2(x, y) * (s.size + 2.) - 1.;
                    self.vertex((pos + d) / self.scale, s.uv + d / SIDE as f32, color);
                }
            }
            origin.x += s.width;
        }
        width / self.scale
    }
    pub fn body(&mut self, p: Vec2, em: f32, color: Vec4, s: &str) -> f32 {
        self.text(Face::Body, p, LEFT, em, color, s)
    }
}
