//! Two-sided picking for the working rig. Keep it on the CPU so even
//! a paused frame can answer a click without scheduling GPU work.

use crate::{Mesh, paint::BUNDLE};
use glam::Vec3;

impl Mesh {
    /// Cast a ray in ship-local coordinates through a [close](crate::Lod::Close)
    /// rig. Return the nearest sail index, including bundled fabric. This
    /// only tests canvas, so masts, ropes and fittings are transparent.
    pub fn pick_sail(&self, origin: Vec3, ray: Vec3) -> Option<usize> {
        let direction = ray.try_normalize()?;
        let mut closest = f32::INFINITY;
        let mut hit = None;
        for (i, span) in self.sail_ranges.iter().enumerate() {
            for tri in self.indices[span.clone()].as_chunks::<3>().0 {
                let vertex = &self.vertices[tri[0] as usize];
                if vertex.material != 1. && vertex.material != BUNDLE.material {
                    continue;
                }
                let a = Vec3::from_array(vertex.position);
                let b = Vec3::from_array(self.vertices[tri[1] as usize].position) - a;
                let c = Vec3::from_array(self.vertices[tri[2] as usize].position) - a;
                let p = direction.cross(c);
                let det = b.dot(p);
                if det.abs() < 1e-8 {
                    continue;
                }
                let d = origin - a;
                let u = d.dot(p) / det;
                if !(0. ..=1.).contains(&u) {
                    continue;
                }
                let q = d.cross(b);
                let v = direction.dot(q) / det;
                if v < 0. || u + v > 1. {
                    continue;
                }
                let t = c.dot(q) / det;
                if t >= 0. && t < closest {
                    hit = Some(i);
                    closest = t;
                }
            }
        }
        hit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Lod, rig};
    use glam::Vec2;
    use vessel::{HullClass, SailKind, Ship, ShipSpec};

    #[test]
    fn two_rows_of_canvas_occlude_each_other_in_both_directions() {
        let mut spec = ShipSpec::new(HullClass::Brig);
        let square = spec
            .sails
            .iter()
            .find(|s| s.kind == SailKind::Square)
            .unwrap()
            .clone();
        spec.sails = vec![square.clone(), square.clone()];
        for p in &mut spec.sails[1].corners {
            p.z += 12.;
        }
        let mut ship = Ship::new(spec.into(), Vec3::ZERO, 0.);
        ship.set_canvas(1.);
        ship.trim(0, Some(0.));
        ship.trim(1, Some(0.));
        ship.prepare(Vec2::NEG_Y * 14.);
        let mut rigging = Mesh::default();
        let mid = square.corners.iter().sum::<Vec3>() * 0.25;
        let test = |mesh: &Mesh, point: Vec3| {
            for (sign, expected) in [(1., 0), (-1., 1)] {
                let z = Vec3::Z * sign;
                let origin = point - 65. * z;
                assert_eq!(mesh.pick_sail(origin, z), Some(expected));
                assert_eq!(mesh.pick_sail(origin, -z), None);
                assert_eq!(mesh.pick_sail(origin, Vec3::ZERO), None);
            }
        };
        rig(&mut rigging, &ship, Lod::Close, 6.);
        test(&rigging, mid + Vec3::X * 0.39);
        ship.set_canvas(0.);
        ship.prepare(Vec2::NEG_Y * 14.);
        rig(&mut rigging, &ship, Lod::Close, 10.);
        assert_eq!(rigging.pick_sail(mid - 65. * Vec3::Z, Vec3::Z), None);
        test(&rigging, square.corners[0].lerp(square.corners[1], 0.48));
        rig(&mut rigging, &ship, Lod::Far, 12.);
        assert!(rigging.sail_ranges.is_empty());
    }
}
