//! A curved bank of stern lights, cove, quarter galleries and a gilt
//! compass rose above the windows. All dimensions follow the local sheer.

use crate::{Lod, Mesh, hull::Lines, paint::*};
use glam::{Vec3, vec3};
use vessel::HullClass;

const GLASS: Paint = Paint::new(0x314857, 7.);

fn lamp_mount(lines: &Lines<'_>, u: f32) -> Vec3 {
    let z = lines.spec.length * 0.5 + lines.spec.beam * 0.031;
    let x = lines.half_width(1.) * 1.034 * 1.06 * u;
    let y = lines.sheer(1.) + lines.rail * (1.02 + 0.29 * (1. - u * u));
    vec3(x, y, z)
}

/// Centres of the side and centreline stern lamps in ship coordinates.
/// Mirror the first point about X for the port light. Either can be absent.
pub fn stern_lamps(spec: &vessel::ShipSpec) -> (Option<Vec3>, Option<Vec3>) {
    let lines = Lines::new(spec);
    let post = lines.sheer(1.) * 0.303 * 0.092;
    let lamp = |u, r| lamp_mount(&lines, u) + Vec3::Y * (2.5 * post * r);
    (
        (spec.class != HullClass::Cutter).then(|| lamp(1., 1.38)),
        (spec.class != HullClass::Brig).then(|| lamp(0., 1.64)),
    )
}

pub(super) fn build(m: &mut Mesh, lines: &Lines<'_>, lod: Lod) {
    if lod == Lod::Horizon {
        return;
    }
    let spec = lines.spec;
    let color = lines.colors.hull;
    let beam = spec.beam;
    let deck = lines.sheer(1.);
    let width = lines.half_width(1.) * 1.034;
    let aft = spec.length * 0.5;
    let h = deck * 0.303;
    let n = match spec.class {
        HullClass::Cutter => 3,
        HullClass::Brig => 5,
        HullClass::Frigate => 7,
    };
    let origin = vec3(0., deck + 0.54 * lines.rail, aft + 0.064 * beam);
    if lod == Lod::Close {
        crest(m, origin, lines.rail * 0.65, width);
    } else {
        let r = lines.rail * 0.68;
        m.disc(origin, Vec3::Z, r, 8, GILT);
        for side in [-1., 1.] {
            let tip = origin + Vec3::X * side * width * 0.84;
            let shoulder = origin + Vec3::X * side * r * 0.63;
            let edge = Vec3::Y * 0.47 * r;
            m.tri(shoulder + edge, shoulder - edge, tip + edge, GILT);
        }
    }
    if lod == Lod::Far {
        distant_lights(m, lines, width, h, n);
        return;
    }
    let at = |u: f32, v: f32| {
        let arc = 1. - u * u;
        vec3(
            width * u * (1. + 0.037 * v),
            deck * 0.59 + h * (v + 0.105 * arc),
            aft + beam * (0.023 + 0.017 * v + 0.024 * arc),
        )
    };
    let top = |u: f32| lamp_mount(lines, u);
    let post = h * 0.092;
    for i in 0..n {
        let u = (2 * i) as f32 / n as f32 - 1.;
        let v = (2 * i + 2) as f32 / n as f32 - 1.;
        let (a, b, c, d) = (at(u, 0.), at(v, 0.), at(v, 1.), at(u, 1.));
        let cove = |p: Vec3| vec3(p.x * 0.942, deck * 0.426, aft - beam * 0.011);
        m.quad(cove(a), cove(b), b, a, TAR);
        if lod == Lod::Close {
            // Recessed lower panes and a paler row under the architrave.
            let (e, f) = (a.lerp(d, 0.58), b.lerp(c, 0.58));
            m.quad(a, b, f, e, GLASS);
            m.quad(e, f, c, d, Paint::new(0x506977, 7.));
        } else {
            m.quad(a, b, c, d, GLASS);
        }
        m.quad(d, c, top(v), top(u), color);
        let cap = |p: Vec3| vec3(p.x * 0.91, deck + lines.rail * 0.94, aft - beam * 0.014);
        m.quad(top(u), top(v), cap(top(v)), cap(top(u)), OAK);
        m.beam(a, b, post * 2., post * 1.65, BRASS);
        m.beam(d, c, post * 2., post * 1.58, GILT);
        m.beam(top(u), top(v), post * 2., post, GILT);
        m.rod(a, d, post, PINE);
        if lod == Lod::Close {
            let depth = Vec3::Z * post * 0.27;
            m.beam(
                a.lerp(d, 0.58) + depth,
                b.lerp(c, 0.58) + depth,
                post * 0.41,
                post * 0.54,
                WHITE,
            );
            for f in [0.34, 0.66] {
                m.beam(
                    a.lerp(b, f) + depth,
                    d.lerp(c, f) + depth,
                    post * 0.53,
                    post * 0.37,
                    WHITE,
                );
            }
            m.beam(
                a.lerp(cove(a), 0.35),
                b.lerp(cove(b), 0.35),
                post,
                post * 0.5,
                GILT,
            );
            m.beam(
                a.lerp(d, 0.09),
                b.lerp(c, 0.09),
                post * 1.03,
                post * 0.78,
                OAK,
            );
            m.beam(cove(a), cove(b), 1.47 * post, 0.87 * post, OAK);
            // Pilasters flare at their feet and carry a gilded capital.
            m.spar(a, a.lerp(d, 0.21), post * 1.75, post * 1.12, 5, BRASS);
            m.spar(d.lerp(a, 0.12), d, post * 0.88, post * 1.84, 5, GILT);
            let lower = cove(a) + depth + Vec3::Y * 0.52 * post;
            let brace = a.lerp(lower, 0.57) + Vec3::Z * 0.74 * post;
            m.spar(a, brace, post * 1.22, post * 0.66, 5, BRASS);
            m.spar(brace, lower, post * 0.66, post * 0.39, 5, GILT);
        }
    }
    m.rod(at(1., 0.), at(1., 1.), post, PINE);
    for sign in [-1., 1.] {
        let foot = at(sign, 0.);
        let head = at(sign, 1.);
        let crown = top(sign);
        let front = |p: Vec3| vec3(p.x * 0.917, p.y, aft - 0.012 * beam);
        m.quad(front(foot), foot, head, front(head), color);
        m.quad(front(head), head, crown, front(crown), color);
        m.rod(foot, head, post * 1.5, BRASS);
        m.rod(head, crown, post * 1.22, GILT);
        if spec.class != HullClass::Cutter {
            lantern(m, crown, post * 1.38, lod);
            quarter_gallery(m, lines, lod, sign, foot, head);
        }
        if lod == Lod::Close {
            // Decorative brackets on each side of the tiller stock.
            let base = lines.counter(0.136, 0.19 * sign);
            let turn = lines.counter(0.217, 0.59 * sign);
            let high = lines.counter(0.364, 0.90 * sign);
            m.spar(base, turn, post * 0.74, post, 6, TAR);
            m.spar(turn, high, post, post * 1.21, 6, TAR);
            let trim = Vec3::new(0., -0.64, 0.61) * post;
            m.rod(base + trim, turn + trim, post * 0.26, BRASS);
            m.rod(turn + trim, high + trim, post * 0.26, BRASS);
        }
    }
    if spec.class != HullClass::Brig {
        lantern(m, top(0.), post * 1.64, lod);
    }
}

fn distant_lights(m: &mut Mesh, lines: &Lines<'_>, width: f32, h: f32, n: usize) {
    let spec = lines.spec;
    let beam = spec.beam;
    let deck = lines.sheer(1.);
    let aft = spec.length * 0.5;
    // One inset per light against a shared gold frame. Preserve the
    // transom and the turn of the gallery in a handful of pixels.
    let point = |u: f32, v: f32| vec3(width * u, deck * 0.575 + h * v, aft + beam * 0.029);
    m.quad(
        point(-1., 0.),
        point(1., 0.),
        point(1., 1.),
        point(-1., 1.),
        GILT,
    );
    for i in 0..n {
        let a = 2. * (i as f32 + 0.08) / n as f32 - 1.;
        let b = 2. * (i as f32 + 0.92) / n as f32 - 1.;
        let p = |u, v| point(u, v) + Vec3::Z * beam * 0.006;
        m.quad(p(a, 0.12), p(b, 0.12), p(b, 0.88), p(a, 0.88), GLASS);
    }
    if spec.class != HullClass::Cutter {
        for side in [-1., 1.] {
            let a = point(side, 0.);
            let d = point(side, 1.);
            let b = vec3(
                side * beam * 0.422,
                a.y - 0.14 * h,
                aft - spec.length * 0.092,
            );
            let c = b + Vec3::Y * h;
            m.quad(a, b, c, d, GILT);
            let offset = Vec3::X * side * beam * 0.007;
            m.quad(
                a.lerp(d, 0.16) + offset,
                b.lerp(c, 0.16) + offset,
                b.lerp(c, 0.84) + offset,
                a.lerp(d, 0.84) + offset,
                GLASS,
            );
        }
    }
}

fn lantern(m: &mut Mesh, p: Vec3, r: f32, lod: Lod) {
    let rise = Vec3::Y * r;
    let base = p + rise * 1.5;
    m.rod(p, base, r * 0.34, TAR);
    m.spar(base, base + rise * 2., r * 0.80, r * 1.04, 6, LAMP);
    m.spar(
        base + rise * 2.,
        base + rise * 3.,
        r * 1.34,
        r * 0.24,
        6,
        BRASS,
    );
    if lod == Lod::Close {
        m.spar(base - rise * 0.54, base, r * 0.51, r * 0.98, 6, BRASS);
        m.rod(base + rise * 2.91, base + rise * 3.6, r * 0.19, GILT);
        for i in 0..6 {
            let angle = std::f32::consts::TAU * i as f32 / 6.;
            let radial = vec3(angle.cos(), 0., angle.sin()) * r;
            m.line(
                base + radial * 0.82,
                base + radial * 1.05 + rise * 2.,
                r * 0.13,
                IRON,
            );
        }
    }
}

fn quarter_gallery(m: &mut Mesh, lines: &Lines<'_>, lod: Lod, sign: f32, base: Vec3, top: Vec3) {
    let depth = sign * Vec3::X * lines.spec.beam;
    let rise = top.y - base.y;
    let mut a = base;
    let mut b = top;
    let n = if lines.spec.class == HullClass::Frigate {
        3
    } else {
        2
    };
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let s = 1. - 0.089 * t;
        let p = lines.side(s, 0.62);
        let j = vec3(sign * p.x, p.y, p.z);
        let c = j + depth * (0.039 - 0.018 * t);
        let d = c + Vec3::Y * rise * (1. - 0.14 * t);
        m.quad(a, b, d, c, GLASS);
        m.beam(a, c, 0.17 * rise, 0.1 * rise, GILT);
        m.beam(b, d, 0.19 * rise, 0.14 * rise, GILT);
        m.rod(c, d, 0.087 * rise, GILT);
        let soffit = |p: Vec3| p - depth * 0.064 - Vec3::Y * rise * 0.48;
        let hood = |p: Vec3| p - depth * 0.058 + Vec3::Y * rise * 0.33;
        m.quad(a, c, soffit(c), soffit(a), TAR);
        m.quad(b, d, hood(d), hood(b), lines.colors.hull);
        if lod == Lod::Close {
            m.rod(a.lerp(b, 0.56), c.lerp(d, 0.56), rise * 0.028, WHITE);
            m.rod(a.lerp(c, 0.5), b.lerp(d, 0.5), rise * 0.028, WHITE);
            m.beam(soffit(c), c, rise * 0.1, rise * 0.09, BRASS);
        }
        a = c;
        b = d;
    }
    m.quad(
        a,
        b,
        b - depth * 0.056,
        a - depth * 0.056,
        lines.colors.hull,
    );
}

fn crest(m: &mut Mesh, p: Vec3, r: f32, width: f32) {
    let bezel = p + Vec3::Z * r * 0.18;
    m.spar(p - Vec3::Z * r * 0.56, bezel, r * 0.95, r * 0.84, 12, BRASS);
    m.disc(bezel, Vec3::Z, r * 0.86, 12, BRASS);
    m.disc(bezel + Vec3::Z * r * 0.02, Vec3::Z, r * 0.73, 12, WALE);
    let origin = bezel + Vec3::Z * r * 0.04;
    let center = origin + Vec3::Z * r * 0.21;
    for i in 0..8 {
        let theta = i as f32 * std::f32::consts::FRAC_PI_4;
        let point = |a: f32| vec3(a.cos(), a.sin(), 0.) * r;
        let left = origin + point(theta + std::f32::consts::FRAC_PI_8) * 0.29;
        let right = origin + point(theta - std::f32::consts::FRAC_PI_8) * 0.29;
        let tip = origin + point(theta) * if i % 2 == 0 { 0.95 } else { 0.61 };
        m.tri(center, right, tip, BRASS);
        m.tri(center, tip, left, GILT);
    }
    m.disc(center + Vec3::Z * r * 0.005, Vec3::Z, r * 0.117, 8, GILT);
    // Swept feathers carved in low relief echo the headrails at the bow.
    // Taper the cut into the curved transom toward the ends.
    for sign in [-1., 1.] {
        let position = |u: f32, v: f32, depth: f32| {
            p + vec3(sign * width * u, r * v, r * depth - 0.073 * width * u * u)
        };
        for i in 0..3 {
            let f = i as f32 - 1.;
            let y = f * 0.387;
            let root = position(0.78 * r / width, y * 0.83, 0.);
            let tip = position(0.826 + f * 0.082, y + 0.19, 0.012);
            let arc = 0.518 + 0.052 * f;
            let ridge = position(arc, y - 0.043, 0.123);
            let upper = position(arc + 0.125, y + 0.128, 0.014);
            let lower = position(arc - 0.013, y - 0.216, 0.022);
            m.tri(root, upper, ridge, GILT);
            m.tri(upper, tip, ridge, GILT.shade(0.90));
            m.tri(ridge, tip, lower, BRASS);
            m.tri(root, ridge, lower, BRASS.shade(0.7));
            let back = Vec3::Z * r * 0.148;
            m.quad(lower, tip, tip - back, lower - back, OAK);
            m.quad(root, lower, lower - back, root - back, OAK);
        }
        let scroll = [
            position(0.395, -0.732, 0.),
            position(0.622, -0.691, 0.),
            position(0.794, -0.513, 0.),
            position(0.885, -0.299, 0.),
        ];
        for edge in scroll.windows(2) {
            m.rod(edge[0], edge[1], r * 0.043, BRASS);
        }
        let button = scroll[3] + Vec3::Z * r * 0.05;
        m.rod(scroll[3] - Vec3::Z * r * 0.19, button, r * 0.145, BRASS);
        m.disc(button, Vec3::Z, r * 0.142, 7, GILT);
        m.disc(button + Vec3::Z * r * 0.012, Vec3::Z, r * 0.067, 6, WALE);
    }
}
