//! The head: projecting knee, curved rails, catheads, anchors and a gilded
//! sea bird. The figure is drawn from tapered timber and cut feather planes.

use crate::{Lod, Mesh, hull::Lines, paint::*};
use glam::{Vec3, vec3};
use vessel::HullClass;

pub(super) fn build(m: &mut Mesh, hull: &Lines<'_>, lod: Lod) {
    if lod >= Lod::Far {
        return;
    }
    let spec = hull.spec;
    let beam = spec.beam;
    let stem = hull.rail_at(0., 0.);
    let size = if spec.class == HullClass::Cutter {
        0.70
    } else {
        1.
    };
    let beak = stem + vec3(0., -0.062, -0.235) * beam * size;
    let heel = vec3(0., 1., 1.) * hull.side(0., 0.32);
    let middle = heel.lerp(beak, 0.62) - Vec3::Y * beam * 0.046;
    let dark = hull.colors.hull;
    for sign in [-1., 1.] {
        let out = Vec3::X * sign;
        let face = out * beam * 0.018;
        m.quad(heel + face, middle + face, beak + face, stem + face, dark);
        m.beam(heel + face, middle + face, beam * 0.019, beam * 0.024, PINE);
        m.beam(middle + face, beak + face, beam * 0.019, beam * 0.024, PINE);
        let start = hull.rail_at(0.085, sign);
        let at = |t: f32, u: f32| {
            let sag = vec3(0.038 * sign, -0.065, 0.) * beam * 4. * t * (1. - t);
            let a = start - Vec3::Y * (beam * 0.19 * u);
            let b = beak + out * (beam * 0.026) - Vec3::Y * (beam * 0.060 * u);
            a.lerp(b, t) + sag
        };
        for i in 0..7 {
            let (s, t) = (i as f32 / 7., (i + 1) as f32 / 7.);
            let w = beam * 0.021;
            m.beam(at(s, 0.), at(t, 0.), w, w, PINE);
            m.beam(at(s, 1.), at(t, 1.), w, w, dark);
            if lod == Lod::Close {
                m.beam(at(s, 0.52), at(t, 0.52), w * 0.6, w * 0.6, GILT);
                m.rod(at(s, 0.), at(t, 1.), 0.39 * w, BRASS);
            }
        }
        anchor(m, hull, sign, lod);
    }
    m.beam(stem, beak, beam * 0.063, beam * 0.035, TAR);
    figurehead(m, beak, beam * size, lod);
}

fn figurehead(m: &mut Mesh, root: Vec3, b: f32, lod: Lod) {
    let breast = root + b * vec3(0., 0.021, -0.046);
    let crown = root + b * vec3(0., 0.074, -0.069);
    let bill = root + b * vec3(0., 0.052, -0.128);
    m.spar(
        root,
        breast.lerp(crown, 0.25),
        b * 0.061,
        b * 0.034,
        6,
        BRASS,
    );
    m.spar(breast, crown, b * 0.052, b * 0.029, 6, GILT);
    m.spar(crown, bill, b * 0.029, b * 0.003, 5, BRASS);
    if lod == Lod::Mid {
        return;
    }
    for sign in [-1., 1.] {
        let shoulder = breast + b * vec3(sign * 0.026, 0.016, 0.);
        let elbow = root + b * vec3(sign * 0.102, 0.054, 0.026);
        let p = root + b * vec3(sign * 0.026, -0.031, 0.019);
        m.tri(shoulder, p, elbow, GILT);
        for i in 0..3 {
            let t = i as f32 / 3.;
            let quill = elbow.lerp(p, t);
            let tip = root
                + b * vec3(
                    sign * (0.148 - 0.045 * t),
                    0.088 - 0.16 * t,
                    0.163 - 0.07 * t,
                );
            m.tri(quill, elbow.lerp(p, t + 0.36), tip, BRASS);
            m.tri(quill, shoulder, tip, GILT);
        }
        let eye = crown + b * vec3(sign * 0.026, -0.005, -0.006);
        m.disc(eye, Vec3::X * sign, b * 0.006, 5, INK);
    }
}

fn anchor(m: &mut Mesh, hull: &Lines<'_>, sign: f32, lod: Lod) {
    let beam = hull.spec.beam;
    let root = hull.rail_at(0.093, sign);
    let tip = root + beam * vec3(sign * 0.137, 0.058, -0.142);
    let stock = tip + beam * vec3(0., -0.105, 0.021);
    let crown = stock + beam * vec3(0., -0.199, 0.116);
    let timber = beam * 0.043;
    let r = beam * 0.016;
    let out = sign * Vec3::X;
    let inward = (root - tip).normalize();
    let width = Vec3::Y.cross(inward).normalize() * timber * 0.5;
    let height = width.cross(inward);
    m.slab(
        root.lerp(tip, 0.39),
        width,
        height,
        (tip - root) * 0.63,
        OAK,
    );
    m.slab(
        root.lerp(tip, 0.965),
        width * 1.06,
        height * 1.06,
        (tip - root) * 0.051,
        TAR,
    );
    m.line(tip, stock, r * 0.86, HEMP);
    m.rod(stock, crown, r, IRON);
    let arm = (crown - stock).normalize();
    let cross = arm.cross(Vec3::X);
    m.rod(
        stock - out * beam * 0.138,
        stock + out * beam * 0.074,
        1.19 * r,
        WALNUT,
    );
    for side in [-1., 1.] {
        let outer = crown + beam * (cross * side * 0.093 - arm * 0.047);
        let claw = outer - beam * arm * 0.071;
        m.rod(crown, outer, r * 0.91, IRON);
        m.rod(outer, outer.lerp(claw, 0.54), r * 0.86, IRON);
        let blade = cross * r * 2.22;
        m.tri(outer - blade, outer + blade, claw, IRON);
    }
    if lod == Lod::Close {
        // Cable bends through a lined hawse hole.
        let round = |s: f32| {
            let p = hull.side(s, 0.66);
            vec3(sign * p.x, p.y, p.z)
        };
        let normal = Vec3::Y.cross(round(0.066) - round(0.053)).normalize() * sign;
        let hole = round(0.06) + normal * r * 0.50;
        m.rod(hole - normal * r, hole, 2.12 * r, WALNUT);
        m.disc(hole, normal, 2.1 * r, 8, BRASS);
        m.disc(hole + normal * r * 0.06, normal, 1.64 * r, 8, INK);
        let bend = hole.lerp(stock, 0.56) - Vec3::Y * beam * 0.055;
        m.rod(hole, bend, r * 0.82, HEMP);
        m.rod(bend, stock, r * 0.82, HEMP);
        m.rod(tip, root - Vec3::Y * beam * 0.106, r * 0.79, STAY);
    }
}
