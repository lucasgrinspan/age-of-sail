//! Rigid support under a grounded hull. This is a unilateral contact
//! problem, not an extra buoyancy term. Only loaded points can exert
//! friction, and a rising ship is free to leave the bed.
use super::{Ship, ShipSpec};
use glam::{Mat3, Quat, Vec2, Vec3, Vec3Swizzles};

/// Ground reaction during the last step. Impulses are in world space
/// about the loaded centre of gravity, in N s and N m s.
#[derive(Default, Debug, Clone, Copy)]
pub struct GroundReaction {
    pub impulse: Vec3,
    pub angular_impulse: Vec3,
    /// Closest pre-solve gap in metres. Vertical when clear, signed
    /// normal separation at a point in contact.
    pub clearance: f32,
    /// Number of contacts carrying some of the load.
    pub count: usize,
}

/// One vessel's cached contact geometry. World coordinates are metres,
/// Y up. Regenerate after replacing the hull, not for a change of tide.
pub struct Seabed {
    skin: Vec<Vec3>,
    contacts: Vec<Contact>,
}

#[derive(Default, Clone, Copy)]
struct Motion {
    linear: Vec3,
    spin: Vec3,
}

impl Motion {
    fn at(self, arm: Vec3) -> Vec3 {
        self.linear + self.spin.cross(arm)
    }
    fn push(&mut self, torque_gain: Mat3, arm: Vec3, j: Vec3) {
        self.linear += j;
        self.spin += torque_gain * arm.cross(j);
    }
}

struct Contact {
    normal: Vec3,
    arm: Vec3,
    inverse: f32,
    pressure: f32,
    shear: Vec3,
    depth: f32,
    correction: f32,
}

fn mobility(gain: Mat3, r: Vec3, n: Vec3) -> f32 {
    let q = r.cross(n);
    (1. + q.dot(gain * q)).recip()
}

/// A level patch can expose dozens of nearly coincident points along a
/// very narrow keel. Solve their normal load simultaneously before the
/// friction and unilateral iterations. A point on an inclined plane has
/// normal speed `[1, (r × n)·u, (r × n)·v] · [speed, spin_u, spin_v]`.
/// Minimise squared pressure subject to the three required impulses.
/// If any pressure is tensile, leave that solve to the active contacts.
fn support_plane(cells: &mut [Contact], gain: Mat3, motion: &mut Motion, shift: &mut Motion) {
    use glam::{DMat3, DVec3};
    if cells.len() < 3 {
        return;
    }
    let n = cells[0].normal;
    if cells.iter().any(|c| c.normal.dot(n) < 0.99995) {
        return;
    }
    let a = n.any_orthonormal_vector();
    let b = n.cross(a);
    let angular = |w: Vec3| Vec3::new(0., w.dot(a), w.dot(b));
    let column = |c: &Contact| angular(c.arm.cross(n)).with_x(1.).as_dvec3();
    let mobility = Mat3::from_cols(Vec3::X, angular(gain * a), angular(gain * b)).as_dmat3();
    let mut gram = DMat3::ZERO;
    let mut displacement = DVec3::ZERO;
    for c in cells.iter() {
        let s = column(c);
        gram += DMat3::from_cols(s * s.x, s * s.y, s * s.z);
        displacement += s * f64::from(c.depth);
    }
    if gram.determinant() <= 1e-10 * gram.x_axis.x * gram.y_axis.y * gram.z_axis.z {
        return;
    }
    let inverse = gram.inverse();
    let map = inverse * mobility.inverse();
    let dv = angular(-motion.spin).with_x(-motion.linear.dot(n));
    let p = map * dv.as_dvec3();
    let q = map * (inverse * displacement);
    let feasible = |x: DVec3| cells.iter().all(|c| column(c).dot(x) >= 0.);
    let linear = feasible(p);
    let position = feasible(q);
    for c in cells {
        let s = column(c);
        if linear {
            c.pressure = s.dot(p) as f32;
            motion.push(gain, c.arm, c.normal * c.pressure);
        }
        if position {
            c.correction = s.dot(q) as f32;
            shift.push(gain, c.arm, c.normal * c.correction);
        }
    }
}

impl Seabed {
    pub fn new(spec: &ShipSpec) -> Self {
        // Sample both sides of the same loft as the renderer. Crowd
        // stations towards the keel where a small turn matters most.
        let stations = 32;
        let profile = [-1., -0.968, -0.88, -0.716, -0.50, -0.26, 0., 0.51, 1.];
        let mut skin = Vec::with_capacity((stations + 1) * (2 * profile.len() + 1));
        for i in 0..=stations {
            let s = i as f32 / stations as f32;
            skin.push(spec.starboard(s, -1.).with_x(0.));
            for depth in profile {
                let q = spec.starboard(s, depth);
                skin.push(q);
                skin.push(q.with_x(-q.x));
            }
        }
        Self {
            skin,
            contacts: Vec::new(),
        }
    }

    /// Resolve the hull immediately after its free rigid-body step. The
    /// sampler returns bed elevation above chart datum (negative offshore).
    /// A dry berth is valid. The bed is fixed in world space. `friction`
    /// is the maximum ratio of tangential to normal impulse.
    pub fn resolve(
        &mut self,
        ship: &mut Ship,
        friction: f32,
        bed: impl Fn(Vec2) -> f32,
    ) -> GroundReaction {
        assert!(friction >= 0. && friction.is_finite());
        self.contacts.clear();
        let inertia = ship.inertia;
        let world = Mat3::from_quat(ship.orientation);
        let cg = world * inertia.center;
        // Work in impulses per unit mass so the tolerances do not depend
        // on whether the ship is an open boat or a loaded frigate.
        let gain = world * (inertia.inverse * inertia.mass) * world.transpose();
        let mut clearance = f32::INFINITY;
        for &q in &self.skin {
            let offset = world * q;
            let point = ship.position + offset;
            let p = point.xz();
            let gap = point.y - bed(p);
            if gap > 0. {
                clearance = clearance.min(gap);
                continue;
            }
            let h = 0.16;
            let dx = bed(p - Vec2::X * h) - bed(p + Vec2::X * h);
            let dz = bed(p - Vec2::Y * h) - bed(p + Vec2::Y * h);
            let n = Vec3::new(dx, 2. * h, dz).normalize();
            clearance = clearance.min(gap * n.y);
            let r = offset - cg;
            self.contacts.push(Contact {
                normal: n,
                arm: r,
                inverse: mobility(gain, r, n),
                pressure: 0.,
                shear: Vec3::ZERO,
                depth: (-gap * n.y - 0.001).clamp(0., 0.11),
                correction: 0.,
            });
        }
        if self.contacts.is_empty() {
            return GroundReaction {
                clearance,
                ..Default::default()
            };
        }

        // Project each impulse onto compression and a Coulomb disk.
        // Revisit all previous contacts, including those that unload as
        // the hull rocks onto a different plank. Split position correction
        // from the velocity solve so deep initial overlap cannot launch it.
        let mut v = Motion {
            linear: ship.velocity + ship.angular_velocity.cross(cg),
            spin: ship.angular_velocity,
        };
        let mut shift = Motion::default();
        support_plane(&mut self.contacts, gain, &mut v, &mut shift);
        // Scatter the order of the contacts so a scan does not pivot slowly
        // along the length of the keel.
        for i in 1..self.contacts.len() {
            let j = ((u64::from((i as u32).wrapping_mul(0x9e3779b9)) * ((i + 1) as u64)) >> 32)
                as usize;
            self.contacts.swap(i, j);
        }
        for iteration in 0..24 {
            let n = self.contacts.len();
            for k in 0..n {
                let c = &mut self.contacts[if iteration % 2 == 0 { k } else { n - 1 - k }];
                let (r, up) = (c.arm, c.normal);
                let u = v.at(r);
                let normal = (c.pressure - c.inverse * up.dot(u)).max(0.);
                v.push(gain, r, (normal - c.pressure) * up);
                c.pressure = normal;

                let slip = v.at(r);
                let tangent = slip - up * up.dot(slip);
                let drag = mobility(gain, r, tangent.normalize_or_zero());
                let shear = (c.shear - drag * tangent).clamp_length_max(friction * normal);
                v.push(gain, r, shear - c.shear);
                c.shear = shear;

                let correction =
                    (c.correction + c.inverse * (c.depth - shift.at(r).dot(up))).max(0.);
                shift.push(gain, r, up * (correction - c.correction));
                c.correction = correction;
            }
        }
        let mut reaction = GroundReaction {
            clearance,
            ..Default::default()
        };
        for c in &self.contacts {
            if c.pressure > 0. {
                let impulse = (c.normal * c.pressure + c.shear) * inertia.mass;
                reaction.impulse += impulse;
                reaction.angular_impulse += c.arm.cross(impulse);
                reaction.count += 1;
            }
        }
        ship.orientation = (Quat::from_scaled_axis(shift.spin.clamp_length_max(0.035))
            * ship.orientation)
            .normalize();
        let end = ship.orientation * inertia.center;
        ship.position += shift.linear.clamp_length_max(0.14) + cg - end;
        ship.angular_velocity = v.spin;
        ship.velocity = v.linear - v.spin.cross(end);
        reaction
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HullClass, WaterSample};
    const STEP: f32 = 1. / 60.;
    fn ship(class: HullClass) -> Ship {
        let s = ShipSpec::new(class);
        let load = s.mass * 0.18;
        let at = Vec3::new(0., -0.5, s.length * 0.09);
        Ship::new(s.with_load(load, at).into(), Vec3::ZERO, 0.)
    }
    #[test]
    fn the_keel_carries_the_loaded_displacement_on_level_ground() {
        for class in HullClass::ALL {
            let mut s = ship(class);
            s.set_canvas(0.);
            s.prepare(Vec2::ZERO);
            let mut solver = Seabed::new(&s.spec);
            let mut load = 0.;
            let ground = -s.spec.draft;
            for tick in 0..180 {
                s.step(STEP, Vec2::ZERO, |_| WaterSample {
                    height: -30.,
                    ..Default::default()
                });
                let check = solver.resolve(&mut s, 0.54, |_| ground);
                assert!(check.clearance > -0.05);
                if tick >= 120 {
                    load += check.impulse.y;
                }
            }
            let ratio = load / (9.81 * s.spec.displacement());
            eprintln!(
                "Support {class:?}, load ratio {ratio:.6}, residual {:.4} m/s, pitch {:.4}°",
                s.velocity.length(),
                s.pitch().to_degrees()
            );
            assert!((ratio - 1.).abs() < 0.003);
            assert!(s.position.y.abs() < 0.012 && s.velocity.length() < 0.02);
            assert!(s.pitch().abs() < 0.003 && s.roll().abs() < 0.003);
        }
    }
    #[test]
    fn impact_has_no_rebound_or_attraction_and_respects_the_friction_cone() {
        for class in HullClass::ALL {
            let mut s = ship(class);
            let mut solver = Seabed::new(&s.spec);
            let bottom = -s.spec.draft + 0.008;
            let friction = 0.37;
            let hit = Vec3::new(1.2, -2.4, -6.);
            s.velocity = hit;
            let energy = |s: &Ship| {
                let inertia = s.inertia;
                let w = s.orientation.conjugate() * s.angular_velocity;
                let v = s.velocity + s.angular_velocity.cross(s.orientation * inertia.center);
                v.length_squared() + w.dot(inertia.tensor * w) / inertia.mass
            };
            let contact = solver.resolve(&mut s, friction, |_| bottom);
            let mass = s.spec.displacement();
            let p = contact.impulse / mass;
            assert!(contact.count > 0 && p.y > 2.);
            assert!(p.xz().dot(hit.xz()) < 0.);
            assert!(p.xz().length() <= friction * p.y + 0.0001);
            let cog = s.velocity + s.angular_velocity.cross(s.orientation * s.inertia.center);
            assert!(cog.distance(hit + p) < 0.001);
            assert!(energy(&s) < hit.length_squared());
            let expected = s.inertia.inverse * contact.angular_impulse;
            assert!(expected.distance(s.angular_velocity) < 0.001);
            s.angular_velocity = Vec3::ZERO;
            s.velocity = Vec3::Y * 4.;
            let load = solver.resolve(&mut s, friction, |_| bottom);
            assert_eq!(load.impulse, Vec3::ZERO);
            assert_eq!(s.velocity, Vec3::Y * 4.);
        }
    }
}
