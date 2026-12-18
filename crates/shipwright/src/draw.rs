//! Low-poly primitives. Planar faces use one normal per face. Long thin
//! objects share vertices around a ring to minimize rig buffer traffic.

use crate::{Mesh, Vertex, paint::Paint};
use glam::Vec3;

impl Vertex {
    pub(super) fn new(position: Vec3, normal: Vec3, paint: Paint, uv: [f32; 2]) -> Self {
        Self {
            position: position.to_array(),
            normal: normal.to_array(),
            color: paint.rgb.to_array(),
            material: paint.material,
            uv,
        }
    }
}

impl Mesh {
    pub(super) fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, paint: Paint) {
        let Some(n) = (b - a).cross(c - a).try_normalize() else {
            return;
        };
        let first = self.vertices.len() as u32;
        for p in [a, b, c] {
            self.vertices.push(Vertex::new(p, n, paint, [p.z, p.y]));
        }
        self.indices
            .extend_from_slice(&[first, first + 1, first + 2]);
    }

    pub(super) fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, paint: Paint) {
        let Some(n) = (c - a).cross(d - b).try_normalize() else {
            return;
        };
        let first = self.vertices.len() as u32;
        let grain = if n.z.abs() > 0.85 { Vec3::X } else { Vec3::Z };
        let across = if n.y.abs() > 0.65 { Vec3::X } else { Vec3::Y };
        for p in [a, b, c, d] {
            self.vertices
                .push(Vertex::new(p, n, paint, [p.dot(grain), p.dot(across)]));
        }
        self.indices
            .extend_from_slice(&[first, first + 1, first + 2, first, first + 2, first + 3]);
    }

    /// Box from its centre and three half-edge vectors.
    pub(super) fn slab(&mut self, c: Vec3, x: Vec3, y: Vec3, z: Vec3, paint: Paint) {
        let z = if x.cross(y).dot(z) < 0. { -z } else { z };
        for (p, u, v) in [(x, y, z), (y, z, x), (z, x, y)] {
            self.quad(
                c + p - u - v,
                c + p + u - v,
                c + p + u + v,
                c + p - u + v,
                paint,
            );
            self.quad(
                c - p - u - v,
                c - p - u + v,
                c - p + u + v,
                c - p + u - v,
                paint,
            );
        }
    }

    pub(super) fn block(&mut self, c: Vec3, size: Vec3, paint: Paint) {
        let h = size * 0.5;
        self.slab(c, Vec3::X * h.x, Vec3::Y * h.y, Vec3::Z * h.z, paint);
    }

    /// A tapered spar, muzzle, mast or rope. Open ends allow snug overlapping
    /// pieces and hollow ironwork. For visible end grain add a separate disc.
    pub(super) fn spar(&mut self, a: Vec3, b: Vec3, ra: f32, rb: f32, sides: u32, paint: Paint) {
        let ab = b - a;
        let len = ab.length();
        if len < 0.0001 {
            return;
        }
        let axis = ab / len;
        let (u, v) = axis.any_orthonormal_pair();
        let (sin, cos) = match sides {
            3 => (0.8660254, -0.5),
            4 => (1., 0.),
            5 => (0.95105654, 0.30901697),
            6 => (0.8660254, 0.5),
            8 => (
                std::f32::consts::FRAC_1_SQRT_2,
                std::f32::consts::FRAC_1_SQRT_2,
            ),
            _ => (std::f32::consts::TAU / sides as f32).sin_cos(),
        };
        let mut dir = u;
        let mut tangent = v;
        let first = self.vertices.len() as u32;
        for i in 0..sides {
            let normal = (dir + axis * ((ra - rb) / len)).normalize();
            self.vertices.push(Vertex::new(
                a + ra * dir,
                normal,
                paint,
                [0., ra * i as f32],
            ));
            self.vertices.push(Vertex::new(
                b + rb * dir,
                normal,
                paint,
                [len, rb * i as f32],
            ));
            let j = first + i * 2;
            let k = if i + 1 == sides { first } else { j + 2 };
            self.indices
                .extend_from_slice(&[j, k, k + 1, j, k + 1, j + 1]);
            (dir, tangent) = (dir * cos + tangent * sin, tangent * cos - dir * sin);
        }
    }

    pub(super) fn rod(&mut self, a: Vec3, b: Vec3, r: f32, paint: Paint) {
        self.spar(a, b, r, r, 5, paint);
    }

    pub(super) fn line(&mut self, a: Vec3, b: Vec3, r: f32, paint: Paint) {
        self.spar(a, b, r, r, 3, paint);
    }

    /// Uncapped, square-section batten with one pair of horizontal edges.
    pub(super) fn beam(&mut self, a: Vec3, b: Vec3, width: f32, depth: f32, paint: Paint) {
        let Some(axis) = (b - a).try_normalize() else {
            return;
        };
        let side = Vec3::Y.cross(axis).try_normalize().unwrap_or(Vec3::X);
        let up = axis.cross(side) * (depth * 0.5);
        let side = side * (width * 0.5);
        for (x, y) in [(side, up), (up, -side)] {
            self.quad(a + x - y, a + x + y, b + x + y, b + x - y, paint);
            self.quad(a - x - y, b - x - y, b - x + y, a - x + y, paint);
        }
    }

    pub(super) fn disc(&mut self, center: Vec3, axis: Vec3, radius: f32, n: u32, paint: Paint) {
        let (x, y) = axis.normalize().any_orthonormal_pair();
        let first = self.vertices.len() as u32;
        for i in 0..n {
            let (s, c) = (std::f32::consts::TAU * i as f32 / n as f32).sin_cos();
            let p = center + radius * (x * c + y * s);
            self.vertices.push(Vertex::new(
                p,
                axis.normalize(),
                paint,
                [c * radius, s * radius],
            ));
            if i >= 2 {
                self.indices
                    .extend_from_slice(&[first, first + i - 1, first + i]);
            }
        }
    }
}
