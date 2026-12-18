//! Procedural scenery for the small pilotage course. Terrain is sampled
//! from the physics chart. Stone, scrub, houses and the lantern are indexed
//! once. Only buoy transforms move when a new ocean field arrives.
use super::models::StaticMesh;
use glam::{Mat4, Quat, Vec2, Vec3, vec2, vec3};
use passage::{
    Simulation,
    bay::{CHANNEL, ISLANDS, Island},
};
use shipwright::{Mesh, Vertex};
use std::f32::consts::{PI, TAU};
use wgpu::{Device, RenderPass};

pub struct Coast {
    land: StaticMesh,
    marks: [StaticMesh; 2],
    first: u32,
}
impl Coast {
    pub fn new(device: &Device) -> Self {
        let mut builder = Builder::default();
        for (i, &island) in ISLANDS.iter().enumerate() {
            builder.land(island, i);
        }
        builder.village(ISLANDS[1]);
        builder.lantern(ISLANDS[0]);
        let land = StaticMesh::new(device, &builder.mesh);
        let marks = [true, false].map(|red| {
            let mut b = Builder::default();
            b.buoy(red);
            StaticMesh::new(device, &b.mesh)
        });
        Self {
            land,
            marks,
            first: 0,
        }
    }
    pub fn prepare(&mut self, transforms: &mut Vec<super::models::Instance>, sim: &Simulation) {
        self.first = transforms.len() as u32;
        let offset = sim.chart_offset();
        transforms.push(Mat4::from_translation(vec3(offset.x, 0., offset.y)).into());
        for side in 0..2 {
            for gate in CHANNEL {
                let p = gate.marks()[side] + offset;
                let water = sim.sample_water(0, p);
                let flow = Vec3::new(water.velocity.x, 0., water.velocity.z);
                let drag = flow * (0.015 * flow.length());
                let up =
                    (Vec3::Y.lerp(water.normal, 0.83) + drag.clamp_length_max(0.37)).normalize();
                transforms.push(
                    Mat4::from_rotation_translation(
                        Quat::from_rotation_arc(Vec3::Y, up),
                        vec3(p.x, water.height, p.y),
                    )
                    .into(),
                );
            }
        }
    }
    pub fn draw(&self, p: &mut RenderPass<'_>) {
        self.land.draw(p, self.first..self.first + 1);
        let mut i = self.first + 1;
        for mesh in &self.marks {
            let end = i + CHANNEL.len() as u32;
            mesh.draw(p, i..end);
            i = end;
        }
    }
}

struct Seed(u32);
impl Seed {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        ((self.0 >> 8) as f32) * (1. / 16777216.)
    }
    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.next()
    }
}

#[derive(Default)]
struct Builder {
    mesh: Mesh,
}

const STUCCO: Vec3 = vec3(0.91, 0.804, 0.627);
const TILE: Vec3 = vec3(0.46, 0.092, 0.032);
const BASALT: Vec3 = vec3(0.098, 0.084, 0.064);
const BRONZE: Vec3 = vec3(0.044, 0.17, 0.147);
const WINDOW: Vec3 = vec3(0.018, 0.031, 0.036);
const STONE: Vec3 = vec3(0.386, 0.314, 0.217);
const OAK: Vec3 = vec3(0.156, 0.089, 0.047);

fn lift(p: Vec2, y: f32) -> Vec3 {
    vec3(p.x, y, p.y)
}
fn circle(angle: f32, r: f32) -> Vec3 {
    let (x, z) = angle.sin_cos();
    vec3(x * r, 0., z * r)
}
impl Builder {
    fn face(&mut self, points: &[Vec3], color: Vec3) {
        let n = (points[1] - points[0])
            .cross(points[2] - points[0])
            .normalize_or_zero();
        if n == Vec3::ZERO {
            return;
        }
        let start = self.mesh.vertices.len() as u32;
        let material = if color.max_element() > 2. { 4. } else { 8. };
        for p in points {
            self.mesh.vertices.push(Vertex {
                position: p.to_array(),
                normal: n.to_array(),
                color: color.to_array(),
                material,
                uv: [0., 0.],
            });
        }
        self.mesh.indices.extend([start, start + 1, start + 2]);
        if points.len() == 4 {
            self.mesh.indices.extend([start, start + 2, start + 3]);
        }
    }
    fn box_at(&mut self, p: Vec3, x: Vec3, z: Vec3, h: f32, color: Vec3) {
        let base = [p - x - z, p + x - z, p + x + z, p - x + z];
        let y = Vec3::Y * h;
        for i in 0..4 {
            let (a, b) = (base[i], base[(i + 1) % 4]);
            self.face(&[a, b, b + y, a + y], color);
        }
        self.face(&base.map(|v| v + y), color);
    }
    fn tapered(&mut self, p: Vec3, height: f32, radii: [f32; 2], sides: usize, color: Vec3) {
        let top = p + Vec3::Y * height;
        for i in 0..sides {
            let a = TAU * i as f32 / sides as f32;
            let b = TAU * (i + 1) as f32 / sides as f32;
            let (x, y) = (circle(a, 1.), circle(b, 1.));
            self.face(
                &[
                    p + x * radii[0],
                    p + y * radii[0],
                    top + y * radii[1],
                    top + x * radii[1],
                ],
                color,
            );
            if radii[1] > 0. {
                self.face(&[top, top + x * radii[1], top + y * radii[1]], color);
            }
        }
    }
    fn rock(&mut self, center: Vec3, size: Vec3, tint: Vec3, seed: &mut Seed) {
        let peak = center + size * vec3(seed.between(-0.48, 0.48), 1., seed.between(-0.48, 0.48));
        let mut ring = [Vec3::ZERO; 6];
        for (i, v) in ring.iter_mut().enumerate() {
            let q = circle(
                i as f32 * PI / 3. + seed.between(-0.26, 0.26),
                seed.between(0.73, 1.16),
            );
            *v = center + size * q.with_y(seed.between(-0.28, 0.42));
        }
        let mut last = ring[5];
        for p in ring {
            let color = tint * seed.between(0.81, 1.16);
            self.face(&[peak, last, p], color);
            self.face(&[last, p, center - Vec3::Y * size.y * 1.38], tint * 0.70);
            last = p;
        }
    }
    fn tree(&mut self, p: Vec3, h: f32, cypress: bool, seed: &mut Seed) {
        let hue = vec3(0.038, 0.105, 0.038).lerp(vec3(0.18, 0.205, 0.040), seed.next().powi(2));
        if cypress {
            self.tapered(p, h * 0.42, [h * 0.024, h * 0.011], 4, OAK);
            self.tapered(
                p + Vec3::Y * (h * 0.18),
                h * 0.17,
                [h * 0.047, h * 0.108],
                5,
                hue * 0.56,
            );
            self.tapered(
                p + Vec3::Y * (h * 0.35),
                h * 0.65,
                [h * 0.108, h * 0.009],
                5,
                hue * 0.70,
            );
        } else {
            self.tapered(p, h * 0.75, [h * 0.045, h * 0.023], 4, OAK);
            for j in 0..3 {
                let q =
                    p + Vec3::Y * h * (0.66 + j as f32 * 0.075) + circle(j as f32 * 2., 0.22 * h);
                self.rock(
                    q,
                    vec3(0.37, 0.22, 0.37) * h,
                    hue * seed.between(0.64, 1.08),
                    seed,
                );
            }
        }
    }

    fn land(&mut self, island: Island, id: usize) {
        let mut seed = Seed((id as u32 + 1) * 21767);
        let steps = if id < 5 { 138 } else { 95 };
        let rows = if id < 5 { 33 } else { 21 };
        let mut prev = vec![lift(island.center, island.height(island.center)); steps];
        for j in 1..=rows + 4 {
            let r = if j <= rows {
                j as f32 / rows as f32
            } else {
                [1.016, 1.037, 1.09, 1.29][j - rows - 1]
            };
            let ring: Vec<Vec3> = (0..steps)
                .map(|i| {
                    let a = TAU * (i as f32 + seed.between(-0.14, 0.14) + 0.32 * (j % 2) as f32)
                        / steps as f32;
                    let jitter = if j < rows - 1 {
                        seed.between(-0.25, 0.25) / rows as f32
                    } else {
                        0.
                    };
                    let xz = island.along(a, r + jitter);
                    lift(xz, island.height(xz))
                })
                .collect();
            for i in 0..steps {
                let k = (i + 1) % steps;
                for [a, b, c] in [[prev[i], prev[k], ring[i]], [ring[i], prev[k], ring[k]]] {
                    let n = (b - a).cross(c - a).normalize_or_zero();
                    let y = (a.y + b.y + c.y) / 3.;
                    let slope = n.y.abs();
                    let hue = seed.between(0.91, 1.07);
                    let grass = vec3(0.032, 0.088, 0.053).lerp(
                        vec3(0.241, 0.232, 0.066),
                        (0.5 + 0.34 * (a.x * 0.052).sin() + 0.13 * (c.z * 0.107).cos())
                            .clamp(0.0, 1.),
                    );
                    let stone = STONE.lerp(vec3(0.62, 0.50, 0.322), seed.next());
                    let mut col = if y < 0.5 {
                        vec3(0.65, 0.535, 0.324)
                    } else if y < 2.4 {
                        stone * 0.72
                    } else {
                        stone.lerp(grass, ((slope - 0.59) * 5.6).clamp(0., 1.))
                    };
                    if id >= 6 {
                        col = col.lerp(vec3(0.029, 0.089, 0.115), 0.82);
                    }
                    self.face(&[a, b, c], col * hue);
                }
            }
            prev = ring;
        }
        if id < 6 {
            let mut stone = Seed((id as u32 + 47) * 8033);
            for rock in passage::bay::rocks(id) {
                let tint = STONE.lerp(BASALT, stone.next()) * stone.between(0.82, 1.35);
                let (top, [shoulder, base, foot]) = rock.faces();
                for i in 0..6 {
                    let j = (i + 1) % 6;
                    let hue = tint * stone.between(0.81, 1.16);
                    self.face(&[top, shoulder[j], shoulder[i]], hue);
                    self.face(&[shoulder[i], shoulder[j], base[j], base[i]], hue * 0.83);
                    self.face(&[base[i], base[j], foot[j], foot[i]], hue * 0.68);
                }
            }
            // The tree line is independent of the number of shore rocks.
            seed = Seed(
                [
                    0x98f5b237, 0xe6d0247e, 0x34aa96c5, 0xd52439cc, 0xf42bdd13, 0x54bdcd5a,
                ][id],
            );
        }
        if id < 7 {
            for grove in 0..if id < 4 { 76 } else { 29 } {
                let angle = seed.next() * TAU;
                let mid = island.along(angle, seed.between(0.22, 0.88));
                let cypress = grove % 5 == 0;
                for _ in 0..seed.between(3., 12.) as u32 {
                    let p = mid + vec2(seed.between(-14., 14.), seed.between(-9., 9.));
                    let y = island.height(p);
                    if y < 2. {
                        continue;
                    }
                    let h = seed.between(4.1, 9.7);
                    self.tree(lift(p, y - 1.2), h, cypress, &mut seed);
                }
            }
        }
    }
    fn house(&mut self, p: Vec3, angle: f32, dimensions: Vec3, paint: Vec3, roof: Vec3) {
        let a = circle(angle, 1.);
        let b = circle(angle + PI * 0.5, 1.);
        let x = a * dimensions.x;
        let z = b * dimensions.z;
        let top = p + Vec3::Y * dimensions.y;
        let y = Vec3::Y * dimensions.z * 0.76;
        self.box_at(p - Vec3::Y * 6., x, z, 6. + dimensions.y, paint);
        for d in [-1., 1.] {
            let edge = top + x * d;
            self.face(&[edge + z, edge - z, edge + y], paint);
            let start = top + z * d * 1.15;
            self.face(
                &[
                    start + x * 1.09,
                    start - x * 1.09,
                    top - x * 1.09 + y,
                    top + x * 1.09 + y,
                ],
                roof,
            );
            let base = top + z * d * 1.011;
            for v in [-0.62, 0.0, 0.62] {
                let ledge = base + x * v - Vec3::Y * 2.4;
                self.face(
                    &[
                        ledge - a * 0.42,
                        ledge + a * 0.42,
                        ledge + a * 0.42 + Vec3::Y * 1.4,
                        ledge - a * 0.42 + Vec3::Y * 1.4,
                    ],
                    WINDOW,
                );
            }
            let edge = edge + x * d * 0.013 - Vec3::Y * 2.6;
            self.face(
                &[
                    edge - b * 0.47,
                    edge + b * 0.47,
                    edge + b * 0.47 + Vec3::Y * 1.5,
                    edge - b * 0.47 + Vec3::Y * 1.5,
                ],
                BRONZE * 0.45,
            );
            for s in [-1., 1.] {
                let lower = edge + b * s * dimensions.z * 0.42 - Vec3::Y * 2.85;
                self.face(
                    &[
                        lower - b * 0.43,
                        lower + b * 0.43,
                        lower + b * 0.43 + Vec3::Y * 1.5,
                        lower - b * 0.43 + Vec3::Y * 1.5,
                    ],
                    WINDOW,
                );
                let low = base + x * s * 0.54 - Vec3::Y * 5.3;
                self.face(
                    &[
                        low - a * 0.54,
                        low + a * 0.54,
                        low + a * 0.54 + Vec3::Y * 1.77,
                        low - a * 0.54 + Vec3::Y * 1.77,
                    ],
                    BRONZE * 0.5,
                );
            }
        }
        self.box_at(
            top + x * 0.6 + z * 0.3,
            a * 0.25,
            b * 0.32,
            dimensions.z * 0.63,
            paint * 0.74,
        );
    }
    fn village(&mut self, island: Island) {
        let mut seed = Seed(86485);
        // Terraced roofs climb the near side of the hill, with gaps for
        // alleys and a small bell tower overlooking the anchorage.
        for row in 0..7 {
            let r = 0.881 - row as f32 * 0.092;
            for col in -8..=9 {
                let a = 0.57 + col as f32 * 0.108 + seed.between(-0.04, 0.04);
                if seed.next() > 0.79 || (row > 1 && col == 1) {
                    continue;
                }
                let p = island.along(a, r + seed.between(-0.022, 0.022));
                let y = island.height(p);
                if y < 1.7 {
                    continue;
                }
                let paint = STUCCO.lerp(vec3(0.84, 0.423, 0.184), seed.next().powi(2));
                let roof = TILE.lerp(vec3(0.235, 0.072, 0.046), seed.next());
                let x = seed.between(3.05, 5.82);
                let z = seed.between(2.6, 4.03);
                self.house(
                    lift(p, y),
                    a + seed.between(-1.2, 1.2),
                    vec3(x, seed.between(3.2, 7.2), z),
                    paint,
                    roof,
                );
                if seed.next() < 0.24 {
                    self.tree(
                        lift(p, y) + circle(a, x + 1.),
                        seed.between(6., 13.),
                        true,
                        &mut seed,
                    );
                }
            }
        }
        let p = island.along(0.79, 0.46);
        let top = lift(p, island.height(p) + 15.);
        let a = circle(0.161, 2.6);
        let b = circle(0.161 + PI * 0.5, 2.6);
        self.box_at(top - Vec3::Y * 24., a, b, 24., STUCCO);
        self.box_at(top, a * 1.12, b * 1.12, 0.63, STONE);
        self.box_at(top + Vec3::Y * 0.63, a * 0.97, b * 0.97, 3.1, WINDOW);
        for s in [-1., 1.] {
            for t in [-1., 1.] {
                self.box_at(top + a * s + b * t, a * 0.13, b * 0.13, 3.9, STUCCO);
            }
        }
        self.box_at(top + Vec3::Y * 3.9, a * 1.16, b * 1.16, 0.48, STONE);
        self.tapered(top + Vec3::Y * 4.38, 2., [3., 2.71], 12, BRONZE);
        self.tapered(top + Vec3::Y * 6.38, 1.49, [2.72, 0.3], 12, BRONZE);
        self.tapered(top + Vec3::Y * 7.87, 1.9, [0.23, 0.12], 6, TILE);
        // Short timber jetties stay within the conservative grounding line.
        for n in 0..4 {
            let a = 0.43 + n as f32 * 0.17;
            let p = lift(island.along(a, 0.983), 2.);
            let arm = lift(Vec2::from_angle(a), 0.);
            let side = vec3(-arm.z, 0., arm.x);
            self.box_at(p + arm * 2., arm * 4.45, side * 1.18, 0.26, OAK);
            for i in 0..4 {
                for d in [-1., 1.] {
                    let post = p + arm * (i as f32 * 2.) + side * d * 1.1;
                    self.tapered(post - Vec3::Y * 9., 9.69, [0.17, 0.18], 6, OAK * 0.59);
                }
            }
        }
    }
    fn lantern(&mut self, island: Island) {
        let q = island.along(-0.575, 0.71);
        let p = lift(q, island.height(q) + 1.4);
        let base = |h: f32| p + Vec3::Y * h;
        self.tapered(base(-13.), 13.5, [7.1, 6.3], 14, STONE * 0.89);
        self.tapered(base(0.5), 0.8, [6.5, 6.5], 14, STUCCO * 0.81);
        self.tapered(base(1.3), 5.4, [4.7, 3.85], 18, STUCCO);
        self.tapered(base(6.7), 3.2, [3.85, 3.48], 18, TILE);
        self.tapered(base(9.9), 7.6, [3.48, 2.85], 18, STUCCO);
        self.tapered(base(17.5), 0.8, [2.85, 3.65], 18, STONE);
        self.tapered(base(18.3), 0.39, [3.8, 3.8], 18, STUCCO);
        self.tapered(base(18.69), 0.82, [2.42, 2.41], 14, BASALT);
        self.tapered(base(19.51), 2.96, [2.23, 2.23], 14, vec3(3.91, 1.68, 0.31));
        for i in 0..14 {
            let angle = i as f32 * TAU / 14.;
            self.tapered(
                base(19.4) + circle(angle, 2.25),
                3.27,
                [0.105, 0.105],
                5,
                WINDOW,
            );
            self.tapered(
                base(18.69) + circle(angle, 3.52),
                0.94,
                [0.073, 0.073],
                4,
                WINDOW,
            );
            let start = base(19.63) + circle(angle, 3.52);
            let end = base(19.63) + circle(angle + TAU / 14., 3.52);
            self.face(
                &[start, end, end + Vec3::Y * 0.12, start + Vec3::Y * 0.12],
                WINDOW,
            );
        }
        self.tapered(base(22.47), 0.28, [2.78, 2.78], 16, BASALT);
        self.tapered(base(22.75), 2.11, [2.87, 0.38], 16, BRONZE);
        self.tapered(base(24.86), 2.17, [0.13, 0.087], 7, WINDOW);
        for j in 0..4 {
            let angle = 1.45 + j as f32 * 0.745;
            let y = 3.2 + 3.51 * j as f32;
            let w = base(y) + circle(angle, 4.45 - j as f32 * 0.40);
            self.box_at(
                w,
                circle(angle, 0.19),
                circle(angle + PI * 0.5, 0.37),
                1.48,
                WINDOW,
            );
        }
        self.house(
            base(-1.3) + vec3(-5., 0., 7.),
            0.6,
            vec3(5.9, 4.7, 3.5),
            STUCCO,
            TILE,
        );
        let mut seed = Seed(16787);
        for j in 0..7 {
            let q = island.along(-0.466 + 0.074 * j as f32, 0.775);
            self.tree(
                lift(q, island.height(q) - 1.),
                seed.between(6., 10.4),
                true,
                &mut seed,
            );
        }
    }

    fn buoy(&mut self, red: bool) {
        let color = if red {
            vec3(0.89, 0.049, 0.012)
        } else {
            vec3(0.014, 0.398, 0.152)
        };
        let base = |h: f32| Vec3::Y * h;
        self.tapered(base(-0.64), 0.69, [0.52, 0.84], 12, BASALT);
        self.tapered(base(0.05), 0.28, [0.84, 0.79], 12, color);
        self.tapered(base(0.33), 0.26, [0.79, 0.64], 12, STUCCO);
        self.tapered(base(0.59), 0.36, [0.64, 0.44], 12, color);
        self.tapered(base(0.91), 1.7, [0.13, 0.099], 8, OAK);
        for i in 0..4 {
            let a = i as f32 * PI * 0.5;
            let b = circle(a, 0.43);
            self.face(
                &[
                    base(0.89) + b,
                    base(0.89) + b * 0.58,
                    base(2.2) + b * 0.14,
                    base(2.2) + b * 0.36,
                ],
                color,
            );
        }
        self.tapered(base(2.2), 0.11, [0.49, 0.49], 8, WINDOW);
        self.tapered(
            base(2.31),
            0.93,
            [0.54, if red { 0.51 } else { 0.05 }],
            9,
            color,
        );
        self.tapered(base(3.24), 0.13, [0.14, 0.14], 6, STUCCO);
    }
}

/// A tide-independent depth tile of the navigable part of the chart.
/// Generate it only on first entry. R8 represents depths from -3.5 to
/// +22 m in decimetres. CPU grounding keeps the full analytic contours.
pub(super) struct Shelf {
    pub view: wgpu::TextureView,
    ready: bool,
}

impl Shelf {
    const SIDE: u32 = 2048;
    const WIDTH: f32 = passage::bay::WIDTH;
    const CENTER: Vec2 = passage::bay::CENTER;

    pub fn coordinates(sim: &Simulation) -> glam::Vec4 {
        let center = Self::CENTER + sim.chart_offset();
        glam::vec4(center.x, center.y, 1. / Self::WIDTH, 1.)
    }

    pub fn new(device: &Device) -> Self {
        let chart = super::gpu::texture(
            device,
            "Chart soundings",
            [Self::SIDE; 2],
            wgpu::TextureFormat::R8Unorm,
            1,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        Self {
            view: chart.create_view(&Default::default()),
            ready: false,
        }
    }

    pub fn prepare(&mut self, gpu: &super::gpu::Gpu) {
        if self.ready {
            return;
        }
        use rayon::prelude::*;
        let size = Self::SIDE as usize;
        let mut data = vec![255_u8; size * size];
        let step = Self::WIDTH / Self::SIDE as f32;
        let corner = Self::CENTER - 0.5 * (Self::WIDTH - step);
        data.par_chunks_mut(size).enumerate().for_each(|(z, row)| {
            for (x, val) in row.iter_mut().enumerate() {
                let q = corner + vec2(x as f32, z as f32) * step;
                let depth = passage::bay::sounding(q);
                *val = ((depth + 3.5) * 10.).round() as u8;
            }
        });
        gpu.queue.write_texture(
            self.view.texture().as_image_copy(),
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(Self::SIDE),
                rows_per_image: Some(Self::SIDE),
            },
            self.view.texture().size(),
        );
        self.ready = true;
    }
}
