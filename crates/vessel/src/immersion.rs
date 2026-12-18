//! Rig in the sea. Work in hull axes so the inertia and the geometry of
//! each yard stay simple even when the masts point straight down.
mod cloth;
use crate::{
    Loads, Ship, WaterSample,
    loading::{Inertia, SEA_DENSITY},
};
use glam::{DMat3, DVec3, Mat3, Vec2, Vec3, Vec3Swizzles};

fn dyad(n: Vec3) -> Mat3 {
    Mat3::from_cols(n * n.x, n * n.y, n * n.z)
}

/// Accumulate one linearized drag system over **all** wet surfaces. They
/// share a single six-dimensional velocity, even at the tops of the spars.
/// The generalized reaction is f - K Δv. K is positive semidefinite.
/// Double precision keeps the rotational Schur complement well conditioned
/// for concentrated forces high on a long lever arm.
#[derive(Clone, Copy)]
struct Drag {
    a: DMat3,
    b: DMat3,
    d: DMat3,
    force: DVec3,
    moment: DVec3,
}

impl Drag {
    const ZERO: Self = Self {
        a: DMat3::ZERO,
        b: DMat3::ZERO,
        d: DMat3::ZERO,
        force: DVec3::ZERO,
        moment: DVec3::ZERO,
    };

    fn add(&mut self, from_cg: Vec3, relative: Vec3, resistance: Mat3) {
        // A maps a change of body velocity to motion at the patch:
        // A [v, ω] = v - r × ω. Accumulate Aᵀ R A and -Aᵀ R u_rel.
        let r = from_cg.as_dvec3();
        let cross = DMat3::from_cols(r.cross(DVec3::X), r.cross(DVec3::Y), r.cross(DVec3::Z));
        let drag = resistance.as_dmat3();
        let b = drag * (-cross);
        let f = drag * (-relative.as_dvec3());
        self.a += drag;
        self.b += b;
        self.d += cross * b;
        self.force += f;
        self.moment += r.cross(f);
    }

    fn solve(self, inertia: Inertia, dt: f32) -> (DVec3, DVec3) {
        let rate = f64::from(dt).recip();
        // Backward Euler on the current resistance, including the full
        // inertia of offset cargo. A single quadratic drag direction gives
        // the exact v(t) = v0 / (1 + k |v0| t / m_eff) over one step.
        let a_inv = (self.a + DMat3::IDENTITY * (rate * f64::from(inertia.mass))).inverse();
        let d = self.d + inertia.tensor.as_dmat3() * rate;
        let left = self.b.transpose() * a_inv;
        let spin = (d - left * self.b).inverse() * (self.moment - left * self.force);
        let speed = a_inv * (self.force - self.b * spin);
        (speed, spin)
    }

    fn reaction(self, (v, w): (DVec3, DVec3)) -> (Vec3, Vec3) {
        let force = self.force - self.a * v - self.b * w;
        let torque = self.moment - self.b.transpose() * v - self.d * w;
        (force.as_vec3(), torque.as_vec3())
    }
}

impl Ship {
    pub(super) fn wet_rig(
        &mut self,
        dt: f32,
        weight: f32,
        water: &mut dyn FnMut(Vec2) -> WaterSample,
        loads: &mut Loads,
    ) {
        let sails = self.wet_canvas(weight, water);
        let mut total = sails;
        self.masts(weight, water, loads, &mut total);
        let change = total.solve(self.inertia, dt);
        let (force, moment) = total.reaction(change);
        loads.apply(
            self.orientation * self.inertia.center,
            self.orientation * force,
        );
        loads.torque += self.orientation * moment;
        if let Some(log) = &mut self.trace {
            let (force, moment) = sails.reaction(change);
            log.canvas_water = self.orientation * force;
            log.canvas_water_moment = self.orientation * moment;
        }
    }

    fn masts(
        &self,
        weight: f32,
        water: &mut dyn FnMut(Vec2) -> WaterSample,
        loads: &mut Loads,
        drag: &mut Drag,
    ) {
        const SEGMENTS: usize = 4;
        let inv = self.orientation.conjugate();
        for mast in &self.spec.masts {
            let base = self.spec.freeboard;
            let dy = (mast.height - base) / SEGMENTS as f32;
            if dy <= 0. {
                continue;
            }
            let radius = (mast.height * 0.0092).min(self.spec.beam * 0.038);
            let axis = Vec3::new(0., 1., mast.rake).normalize();
            let normal_plane = Mat3::IDENTITY - dyad(axis);
            for i in 0..SEGMENTS {
                let t = (i as f32 + 0.5) / SEGMENTS as f32;
                let r = radius * (1. - 0.37 * t - 0.38 * t * t);
                let center = mast.at(base + dy * (i as f32 + 0.5));
                let arm = self.orientation * center;
                let p = self.position + arm;
                let wave = water(p.xz());
                let span = wave.normal.dot(self.orientation * axis).abs() * dy + 2. * r;
                let depth = (wave.height - p.y) * wave.normal.y;
                let wet = weight * (0.5 + depth / span).clamp(0., 1.);
                if wet < 1e-6 {
                    continue;
                }
                let length = dy * wet;
                let relative =
                    inv * (self.velocity + self.angular_velocity.cross(arm) - wave.velocity);
                let crossflow = normal_plane * relative;
                let gain = SEA_DENSITY * r * length * 1.1 * crossflow.length();
                drag.add(center - self.inertia.center, relative, normal_plane * gain);
                let buoyancy = 9.81 * SEA_DENSITY * std::f32::consts::PI * r * r * length;
                loads.apply(arm, Vec3::Y * buoyancy);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HullClass, ShipSpec};

    #[test]
    fn coupled_drag_is_passive_and_independent_of_patch_order() {
        for class in HullClass::ALL {
            let hull = ShipSpec::new(class);
            let l = hull.length;
            let load = hull.mass * 0.21;
            let inertia = hull
                .with_load(load, l * Vec3::new(0.055, -0.03, 0.21))
                .compile_inertia();
            let m = f64::from(inertia.mass);
            let tensor = inertia.tensor.as_dmat3();
            let energy = |u: DVec3, w: DVec3| m * u.length_squared() + w.dot(tensor * w);
            for dt in [1. / 120., 1. / 60., 1. / 20.] {
                for (speed, spin) in [
                    (Vec3::new(20., -2., 1.), Vec3::ZERO),
                    (Vec3::ZERO, Vec3::new(-1.8, 0.4, 1.7)),
                    (Vec3::new(-4.5, 20.5, -16.), Vec3::new(0.85, -0.1, -2.8)),
                ] {
                    let accumulate = |mut drag: Drag, i: usize| {
                        let k = i as f32;
                        let r =
                            l * Vec3::new(0.09 * k.cos(), 0.18 + 0.05 * k, (k * 0.71).sin() * 0.32)
                                - inertia.center;
                        let n = Vec3::new(k.cos(), (k * 2.14).sin() * 0.2, k.sin()).normalize();
                        let v = speed + spin.cross(r);
                        let resistance =
                            (dyad(n) + Mat3::IDENTITY * 0.015) * (v.length() * l * l * 17.);
                        drag.add(r, v, resistance);
                        drag
                    };
                    let first = (0..18).fold(Drag::ZERO, accumulate);
                    let last = (0..18).rev().fold(Drag::ZERO, accumulate);
                    let (u, w) = (speed.as_dvec3(), spin.as_dvec3());
                    let (v, a) = first.solve(inertia, dt);
                    let swapped = last.solve(inertia, dt);
                    assert!(v.distance(swapped.0) < 1e-9 && a.distance(swapped.1) < 1e-9);
                    assert!(energy(u + v, w + a) < energy(u, w));
                    let (f, tau) = first.reaction((v, a));
                    let dt = f64::from(dt);
                    let momentum = m * v;
                    let angular = tensor * a;
                    assert!((f.as_dvec3() * dt).distance(momentum) < 1e-6 * momentum.length());
                    assert!((tau.as_dvec3() * dt).distance(angular) < 1e-6 * angular.length());
                }
            }
        }
    }
}
