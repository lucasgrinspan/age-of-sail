use super::coast::Coast;
use super::{
    film::Film,
    gpu::*,
    lighting::Globals,
    sky::{COMMON, LIGHTING, Sky, World},
    wake::Wake,
};
use glam::{Mat4, Vec2, Vec3, Vec4};
use rayon::prelude::*;
use shipwright::{FleetPaint, Lod, Mesh, Vertex};
use std::{ops::Range, sync::Arc};
use vessel::ShipSpec;
use wgpu::util::DrawIndexedIndirectArgs as RigDraw;
use wgpu::*;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Instance {
    pose: Mat4,
    // Position of the side lights and height of the middle light.
    lamps: Vec4,
    paint: FleetPaint,
}
impl From<Mat4> for Instance {
    fn from(pose: Mat4) -> Self {
        Self {
            pose,
            lamps: Vec4::ZERO,
            paint: FleetPaint::default(),
        }
    }
}

struct Hull {
    spec: Arc<ShipSpec>,
    lod: Lod,
    geometry: StaticMesh,
}

pub struct StaticMesh {
    vertices: Buffer,
    indices: Buffer,
    count: u32,
}

impl StaticMesh {
    pub fn new(device: &Device, mesh: &Mesh) -> Self {
        let vertices = buffer(
            device,
            "Paint & timber",
            &mesh.vertices,
            BufferUsages::VERTEX,
        );
        let indices = buffer(
            device,
            "Model triangles",
            &mesh.indices,
            BufferUsages::INDEX,
        );
        Self {
            vertices,
            indices,
            count: mesh.indices.len() as u32,
        }
    }

    pub fn draw(&self, pass: &mut RenderPass<'_>, instances: Range<u32>) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint32);
        pass.draw_indexed(0..self.count, 0, instances);
    }
}

// A batch is contiguous in all three streams: instance data, individually
// posed rig meshes, and the corresponding draw arguments.
struct Batch {
    hull: usize,
    mask: u8,
    instances: Range<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Visible {
    lod: Lod,
    hull: usize,
    mask: u8,
    ship: usize,
}

const INDIRECT_BATCH: usize = 16;

#[derive(Default)]
struct RigStream {
    transforms: Vec<Instance>,
    meshes: Vec<Mesh>,
    draws: Vec<RigDraw>,
    batches: Vec<Batch>,
}

/// Inward-facing planes in world space for reverse-Z, including the
/// degenerate far plane of an infinite perspective projection.
struct Frustum([Vec4; 6]);

impl Frustum {
    fn new(vp: Mat4) -> Self {
        let [x, y, z, w] = vp.transpose().to_cols_array_2d().map(Vec4::from);
        Self([w + x, w - x, w + y, w - y, w - z, z].map(|p| p / p.truncate().length().max(1e-12)))
    }

    fn intersects(&self, center: Vec3, radius: f32) -> bool {
        let p = center.extend(1.);
        self.0.iter().all(|plane| plane.dot(p) >= -radius)
    }
}

pub struct Models {
    shadow: RenderPipeline,
    wide: RenderPipeline,
    color: RenderPipeline,
    mirror: RenderPipeline,
    hulls: Vec<Hull>,
    stream: RigStream,
    vertices: Stream,
    indices: Stream,
    transforms: Stream,
    visible: Vec<Visible>,
    inv_vp: Mat4,
    commands: Option<Stream>,
    coast: Option<Coast>,
    pub(super) film: Film,
}

#[derive(Clone, Copy)]
pub enum Phase {
    Shadow = 1,
    Wide = 2,
    Color = 4,
    Reflection = 8,
}

impl Models {
    pub fn new(
        device: &Device,
        world: &World,
        sky: &Sky,
        waves: &ocean::GpuOcean,
        wake: &Wake,
        green: &[TextureView; 2],
    ) -> Self {
        let film = Film::new(device, world, waves, wake, green);
        let module = shader(
            device,
            "Naval paint",
            &[&COMMON, LIGHTING, include_str!("shaders/ship.wgsl")],
        );
        let buffers = [
            Some(VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: VertexStepMode::Vertex,
                attributes: &vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3,3=>Float32,4=>Float32x2],
            }),
            Some(VertexBufferLayout {
                array_stride: size_of::<Instance>() as u64,
                step_mode: VertexStepMode::Instance,
                attributes: &vertex_attr_array![
                    5=>Float32x4,6=>Float32x4,7=>Float32x4,8=>Float32x4,9=>Float32x4,
                    10=>Unorm8x4,11=>Unorm8x4,12=>Unorm8x4,13=>Unorm8x4
                ],
            }),
        ];
        let groups = [&world.layout, &sky.layout, &film.layout];
        let mut draw = Draw {
            name: "Rig & hull",
            groups: &groups,
            shader: &module,
            vs: "solid",
            fs: Some("paint"),
            buffers: &buffers,
            format: HDR,
            samples: SAMPLES,
            depth: Some(true),
            blend: None,
        };
        let color = draw.build(device);
        draw.name = "Mirror geometry";
        draw.samples = 1;
        draw.vs = "reflected";
        draw.fs = Some("mirror");
        let mirror = draw.build(device);
        draw.name = "Sun visibility";
        draw.groups = &groups[..1];
        draw.vs = "caster";
        draw.fs = None;
        let shadow = draw.build(device);
        draw.vs = "wide";
        let wide = draw.build(device);
        Self {
            shadow,
            wide,
            color,
            mirror,
            hulls: Vec::new(),
            stream: RigStream::default(),
            vertices: Stream::new(device, "Moving rig", BufferUsages::VERTEX),
            indices: Stream::new(device, "Rig triangles", BufferUsages::INDEX),
            transforms: Stream::new(device, "Ship transforms", BufferUsages::VERTEX),
            visible: Vec::new(),
            inv_vp: Mat4::IDENTITY,
            commands: device
                .features()
                .contains(MULTI_DRAW)
                .then(|| Stream::new(device, "Rig draws", BufferUsages::INDIRECT)),
            coast: None,
            film,
        }
    }

    pub fn reset(&mut self) {
        self.visible.clear();
        self.hulls.clear();
        self.coast = None;
        self.film.reset();
    }

    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        frame: crate::Frame,
        g: &Globals,
        cloth: &mut super::wake::cloth::Cloth,
    ) {
        let sim = frame.sim;
        let ships = sim.ships();
        let time = frame.time;
        self.inv_vp = g.inv_vp;
        self.visible.clear();
        let views = [
            (Phase::Shadow, Frustum::new(g.light_vp)),
            (Phase::Wide, Frustum::new(g.far_vp)),
            (Phase::Color, Frustum::new(g.vp)),
            (Phase::Reflection, Frustum::new(g.mirror_vp)),
        ];
        for (id, ship) in ships.iter().enumerate() {
            let spec = &ship.spec;
            let pose = frame.pose(ship);
            let center = pose.position + pose.orientation * Vec3::Y * (spec.length * 0.4);
            let dist = g.eye.truncate().distance(center);
            let r = spec.length * 1.26;
            let mut mask = 0;
            for (pass, view) in &views {
                if id == 0 || view.intersects(center, r) {
                    mask |= *pass as u8;
                }
            }
            if mask == 0 {
                continue;
            }
            let pixels = spec.length * g.lens.z / dist.max(1.);
            let lod = if id == 0 || pixels > 460. {
                Lod::Close
            } else if pixels > 95. {
                Lod::Mid
            } else if pixels > 39. {
                Lod::Far
            } else {
                Lod::Horizon
            };
            let batch = self
                .hulls
                .iter()
                .position(|h| h.lod == lod && Arc::ptr_eq(&h.spec, spec))
                .unwrap_or_else(|| {
                    let geometry = StaticMesh::new(&gpu.device, &shipwright::hull(spec, lod));
                    self.hulls.push(Hull {
                        spec: spec.clone(),
                        lod,
                        geometry,
                    });
                    self.hulls.len() - 1
                });
            self.visible.push(Visible {
                lod,
                hull: batch,
                mask,
                ship: id,
            });
        }
        // Keep the expensive close-up meshes first, so only a handful
        // of slots ever grow to the size of a hero rig when we turn.
        self.visible.sort_unstable();
        let stream = &mut self.stream;
        let n = self.visible.len();
        if stream.meshes.len() < n {
            stream.meshes.resize_with(n, Mesh::default);
        }
        stream.transforms.resize(n, Mat4::IDENTITY.into());
        let meshes = &mut stream.meshes[..n];
        let build = |((mesh, transform), v): ((&mut Mesh, &mut Instance), &Visible)| {
            let ship = &ships[v.ship];
            let (side, centre) = shipwright::stern_lamps(&ship.spec);
            *transform = Instance {
                pose: frame.pose(ship).matrix(),
                paint: FleetPaint::for_ship(v.ship),
                lamps: side
                    .or(centre)
                    .unwrap_or_default()
                    .extend(centre.map_or(0., |p| p.y)),
            };
            shipwright::rig(mesh, ship, v.lod, time);
        };
        if n >= 16 {
            meshes
                .par_iter_mut()
                .zip(stream.transforms.par_iter_mut())
                .zip(self.visible.par_iter())
                .for_each(build);
        } else {
            meshes
                .iter_mut()
                .zip(&mut stream.transforms)
                .zip(&self.visible)
                .for_each(build);
        }
        if cloth.needed(frame) {
            let hero = self.visible.iter().position(|v| v.ship == 0).unwrap();
            cloth.update(frame, &mut meshes[hero]);
        }
        stream.draws.clear();
        stream.batches.clear();
        let mut first_index = 0;
        let mut base_vertex = 0;
        for (mesh, &Visible { hull, mask, .. }) in meshes.iter().zip(&self.visible) {
            let i = stream.draws.len() as u32;
            if let Some(b) = stream.batches.last_mut()
                && b.hull == hull
                && b.mask == mask
            {
                b.instances.end = i + 1;
            } else {
                stream.batches.push(Batch {
                    hull,
                    mask,
                    instances: i..i + 1,
                });
            }
            let index_count = mesh.indices.len() as u32;
            stream.draws.push(RigDraw {
                index_count,
                instance_count: 1,
                first_index,
                base_vertex,
                first_instance: i,
            });
            first_index += index_count;
            base_vertex += mesh.vertices.len() as i32;
        }
        self.vertices.pieces(
            gpu,
            base_vertex as usize,
            meshes.iter().map(|m| m.vertices.as_slice()),
        );
        self.indices.pieces(
            gpu,
            first_index as usize,
            meshes.iter().map(|m| m.indices.as_slice()),
        );
        if let Some(commands) = &mut self.commands
            && n >= INDIRECT_BATCH
        {
            commands.upload(gpu, &stream.draws);
        }
        if sim.launch.in_bay() {
            self.coast
                .get_or_insert_with(|| Coast::new(&gpu.device))
                .prepare(&mut stream.transforms, sim);
        }
        self.transforms.upload(gpu, &stream.transforms);
    }

    pub(super) fn sail_at(&self, uv: Vec2) -> Option<usize> {
        let id = self.visible.iter().position(|v| v.ship == 0)?;
        let local = self.stream.transforms[id].pose.inverse() * self.inv_vp;
        let ndc = (uv - 0.5) * Vec2::new(2., -2.);
        // Start at the near plane. The far plane is at infinity.
        let eye = local.project_point3(ndc.extend(1.));
        let far = local.project_point3(ndc.extend(0.001));
        self.stream.meshes[id].pick_sail(eye, far - eye)
    }

    pub fn draw(&self, pass: &mut RenderPass<'_>, world: &World, sky: &Sky, phase: Phase) {
        pass.set_pipeline(match phase {
            Phase::Color => &self.color,
            Phase::Shadow => &self.shadow,
            Phase::Wide => &self.wide,
            Phase::Reflection => &self.mirror,
        });
        pass.set_bind_group(0, &world.bind, &[]);
        if !matches!(phase, Phase::Shadow | Phase::Wide) {
            pass.set_bind_group(1, &sky.bind, &[]);
            pass.set_bind_group(2, self.film.sample(), &[]);
        }
        pass.set_vertex_buffer(1, self.transforms.buffer.slice(..));
        if let Some(coast) = &self.coast {
            coast.draw(pass);
        }
        let batches = self
            .stream
            .batches
            .iter()
            .filter(|b| b.mask & phase as u8 != 0);
        for b in batches.clone() {
            self.hulls[b.hull].geometry.draw(pass, b.instances.clone());
        }
        pass.set_vertex_buffer(0, self.vertices.buffer.slice(..));
        pass.set_index_buffer(self.indices.buffer.slice(..), IndexFormat::Uint32);
        for b in batches {
            let range = b.instances.clone();
            if let Some(commands) = &self.commands
                && range.len() >= INDIRECT_BATCH
            {
                pass.multi_draw_indexed_indirect(
                    &commands.buffer,
                    u64::from(range.start) * size_of::<RigDraw>() as u64,
                    range.end - range.start,
                );
            } else {
                for i in range {
                    let draw = self.stream.draws[i as usize];
                    pass.draw_indexed(
                        draw.first_index..draw.first_index + draw.index_count,
                        draw.base_vertex,
                        i..i + 1,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{Camera, CameraMode};
    use crate::render::{
        Look, Renderer, View,
        readback::{Capture, OUTPUT},
    };
    use passage::{Launch, Scenario, Simulation};

    #[test]
    fn culls_conservatively_on_frustum_edges() {
        let f = Frustum::new(
            View {
                eye: Vec3::ZERO,
                target: Vec3::NEG_Z,
                up: Vec3::Y,
                fov_y: std::f32::consts::FRAC_PI_2,
            }
            .vp(2.),
        );
        // At ten metres the horizontal span is forty metres. A sphere
        // just outside the boundary can still overlap the angled plane.
        assert!(f.intersects(Vec3::new(22., 0., -10.), 1.));
        assert!(!f.intersects(Vec3::new(22.4, 0., -10.), 1.));
        assert!(f.intersects(Vec3::new(0., 11.4, -10.), 1.));
        assert!(!f.intersects(Vec3::new(0., 11.5, -10.), 1.));
        assert!(f.intersects(Vec3::NEG_Z * 1e6, 0.));
        assert!(!f.intersects(Vec3::ZERO, 0.11));
    }

    #[test]
    #[ignore = "requires a compute-capable graphics adapter"]
    fn fleet_rigs_match_individual_draws() -> anyhow::Result<()> {
        let gpu = Gpu::new(&Gpu::instance(), None)?;
        let size = [1280, 720];
        let mut launch = Launch::new(Scenario::Fleet);
        launch.ships = 512;
        let mut sim = Simulation::new(launch);
        for _ in 0..40 {
            sim.step();
        }
        let mut renderer = Renderer::new(&gpu, size, OUTPUT, &sim);
        let capture = Capture::new(&gpu.device, size);
        let mut camera = Camera::new(&sim, CameraMode::Survey);
        camera.set_zoom(2.7);
        let mut pixels = Vec::new();
        let mut previous = Vec::new();
        for turn in [0., 0.85] {
            camera.orbit.x = turn;
            let render = |r: &mut Renderer, pixels: &mut Vec<u8>| {
                r.reset();
                r.draw(
                    &gpu,
                    &sim,
                    camera.view(&sim),
                    Look::default(),
                    &capture.view,
                );
                capture.rgba(&gpu, pixels)
            };
            render(&mut renderer, &mut pixels)?;
            assert!(
                renderer
                    .models
                    .stream
                    .batches
                    .iter()
                    .any(|batch| batch.instances.len() >= INDIRECT_BATCH)
            );
            let commands = renderer.models.commands.take();
            if commands.is_none() {
                eprintln!("Native multi-draw unavailable, checked direct rendering only");
                return Ok(());
            }
            render(&mut renderer, &mut previous)?;
            renderer.models.commands = commands;
            let diff = previous
                .iter()
                .zip(&pixels)
                .map(|(&a, &b)| u64::from(a.abs_diff(b)))
                .sum::<u64>() as f64
                / pixels.len() as f64;
            eprintln!("Fleet at {turn:.2} radians: mean display difference {diff:.6}");
            assert!(diff < 0.01);
        }
        Ok(())
    }
}
