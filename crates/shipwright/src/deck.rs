//! Deck furniture is positioned in stations, then conformed to the sheer.
//! Smaller fittings are in real metres, so a wheel or a handrail gives the
//! player a scale reference across very different hull lengths.

use crate::{Lod, Mesh, hull::Lines, paint::*};
use glam::{Vec3, vec3};
use vessel::{
    HullClass,
    lines::{DeckLayout, Grating},
};

pub(super) fn build(m: &mut Mesh, hull: &Lines<'_>, lod: Lod) {
    if lod == Lod::Horizon {
        return;
    }
    let spec = hull.spec;
    let small = spec.class == HullClass::Cutter;
    let layout = spec.deck_layout();
    let (ladder, edge) = match spec.class {
        HullClass::Cutter => (0.646, 0.26),
        HullClass::Brig => (0.500, 0.40),
        HullClass::Frigate => (0.463, 0.49),
    };
    let beam = spec.beam;
    if let Some(center) = layout.launch {
        boat(m, center, spec.length * 0.219, lod);
    }
    if lod != Lod::Close {
        let center = layout.grating.center + Vec3::Y * 0.16;
        if lod == Lod::Far {
            let x = Vec3::X * beam * 0.113;
            let z = Vec3::Z * beam * 0.123;
            m.quad(
                center - x - z,
                center + x - z,
                center + x + z,
                center - x + z,
                WALNUT,
            );
        } else {
            nearby_fittings(m, hull, center, &layout, edge);
        }
        return;
    }
    for side in [-1., 1.] {
        rail(m, hull, side, 0.031, 0.207, edge);
        rail(m, hull, side, 0.756, 0.994, edge);
        steps(m, hull, side, ladder);
        for station in [0.145, 0.465, 0.607, 0.92] {
            let p = hull.rail_at(station, side) - Vec3::X * side * 0.07;
            m.block(p + Vec3::Y * 0.053, vec3(0.12, 0.13, 0.14), TAR);
            m.beam(
                p + vec3(0., 0.15, -0.18),
                p + vec3(0., 0.15, 0.18),
                0.093,
                0.070,
                TAR,
            );
        }
    }
    hatch(m, layout.grating);
    capstan_winch(m, layout.capstan, layout.capstan_scale);
    // A curved iron horse carries the spanker's lower sheet block. Mount it
    // on the taffrail, aft of the helm and forward of the stern lights.
    if spec.sails.iter().any(|s| s.kind == vessel::SailKind::Gaff) {
        for side in [-1., 1.] {
            let foot = traveller(hull, side);
            m.rod(foot, foot - Vec3::Y * 0.43, 0.041, IRON);
            m.disc(foot, Vec3::Y, 0.044, 5, BRASS);
            for i in 0..5 {
                let first = side * i as f32 / 5.;
                let second = side * (i + 1) as f32 / 5.;
                m.rod(traveller(hull, first), traveller(hull, second), 0.038, IRON);
            }
        }
    }
    for mast in &spec.masts {
        let s = 0.5 + mast.at(spec.freeboard).z / spec.length;
        fife_rail(m, hull, s);
    }
    let coil_site = if small {
        (0.770, 0.817)
    } else {
        (0.778, beam * 0.188)
    };
    coil(m, hull, coil_site);
    if let Some(foot) = layout.binnacle {
        let w = wheel(hull);
        // Drum, cheeks, and binnacle forward of the wheel.
        let p = w - Vec3::Y * 1.03;
        for side in [-1., 1.] {
            let bottom = p + vec3(side * 0.236, -0.09, -0.37);
            let top = w + vec3(side * 0.08, 0.12, -0.37);
            m.beam(bottom, top, 0.224, 0.169, OAK);
        }
        m.rod(w - Vec3::Z * 0.49, w, 0.13, WALNUT);
        for z in [-0.27, -0.211, -0.152] {
            m.rod(w + Vec3::Z * z, w + Vec3::Z * (z + 0.055), 0.161, HEMP);
        }
        m.block(foot + Vec3::Y * 0.52, vec3(1.08, 1.18, 0.47), WALNUT);
        m.block(
            foot + Vec3::Y * 0.882 + Vec3::Z * 0.244,
            vec3(0.94, 0.38, 0.044),
            TAR,
        );
        for x in [-0.33, 0., 0.33] {
            let glass = foot + vec3(x, 0.90, 0.271);
            m.block(
                glass,
                vec3(0.24, 0.22, 0.032),
                if x == 0. { LAMP } else { BRASS },
            );
        }
        m.block(foot + Vec3::Y * 1.15, vec3(1.18, 0.13, 0.58), OAK);
    }
    companionway(m, layout.companionway, layout.companionway_size);
    if let Some(fore) = layout.fore_grating {
        hatch(m, fore);
    }
    if spec.class == HullClass::Frigate {
        for side in [-1., 1.] {
            let p = hull.deck(0.541, side * 2.69);
            cask(m, p, 0.85);
            cask(m, p + Vec3::Z * 0.72, 0.91);
        }
    }
}

fn nearby_fittings(m: &mut Mesh, hull: &Lines<'_>, center: Vec3, layout: &DeckLayout, edge: f32) {
    let small = hull.spec.class == HullClass::Cutter;
    m.block(
        center,
        vec3(layout.grating.width, 0.33, layout.grating.length),
        WALNUT,
    );
    let base = layout.capstan;
    let scale = layout.capstan_scale;
    let c = base + Vec3::Y * scale;
    m.spar(base, c, 0.43 * scale, 0.32 * scale, 5, OXIDE);
    m.disc(c, Vec3::Y, 0.52 * scale, 5, PINE);
    m.block(
        layout.companionway + Vec3::Y * 0.32,
        vec3(1.24, 0.67, 0.96),
        OAK,
    );
    if !small {
        let hub = wheel(hull);
        m.line(hub - Vec3::Y * 1.08, hub, 0.20, WALNUT);
        m.disc(hub, Vec3::Z, 0.58, 6, PINE);
    }
    for side in [-1., 1.] {
        for (a, b) in [(0.031, 0.207), (0.756, 0.994)] {
            let mut last = None;
            for s in [a, 0.5 * (a + b), b] {
                let p = hull.rail_at(s, side);
                let top = p + Vec3::Y * edge;
                m.line(p, top, 0.079, TAR);
                if let Some(previous) = last {
                    m.line(previous, top, 0.082, OAK);
                }
                last = Some(top);
            }
        }
    }
}

pub(super) fn wheel(hull: &Lines<'_>) -> Vec3 {
    hull.deck(hull.spec.helm_station(), 0.) + Vec3::Y * 1.03
}

pub(super) fn tiller(hull: &Lines<'_>) -> Vec3 {
    hull.deck(hull.spec.helm_station(), 0.) + Vec3::Y * 0.61
}

pub(super) fn traveller(hull: &Lines<'_>, u: f32) -> Vec3 {
    hull.rail_at(0.998, 0.)
        + vec3(
            0.233 * hull.spec.beam * u,
            0.26 + 0.15 * hull.rail * (1. - u * u),
            0.,
        )
}

fn rail(m: &mut Mesh, hull: &Lines<'_>, side: f32, from: f32, to: f32, h: f32) {
    let n = (hull.spec.length * (to - from) / 0.68).ceil() as usize;
    let mut previous = None;
    for i in 0..=n {
        let u = i as f32 / n as f32;
        let p = hull.rail_at(from + (to - from) * u, side) - Vec3::X * side * 0.039;
        let top = p + Vec3::Y * (h * (0.68 + 0.32 * (2. * u - 1.).abs()));
        m.spar(p, top, 0.063, 0.045, 4, TAR);
        if let Some(last) = previous {
            m.beam(last, top, 0.108, 0.088, OAK);
        }
        previous = Some(top);
    }
}

/// Short external entry steps, with the width fixed in metres.
fn steps(m: &mut Mesh, hull: &Lines<'_>, side: f32, s: f32) {
    let count = (hull.spec.freeboard / 0.33).round() as usize;
    let outward = Vec3::X * side;
    let step = |h| {
        let p = hull.side(s, h);
        vec3(side * p.x, p.y, p.z) + outward * 0.061
    };
    for i in 1..=count {
        let p = step(i as f32 / count as f32);
        m.block(p, vec3(0.218, 0.097, 0.75), TAR);
        m.block(p + Vec3::Y * 0.055, vec3(0.232, 0.039, 0.76), PINE);
    }
    for end in [-1., 1.] {
        let shift = Vec3::Z * 0.355 * end;
        m.rod(
            step(1. / count as f32) + shift,
            hull.rail_at(s, side) + shift,
            0.026,
            HEMP,
        );
    }
}

fn fife_rail(m: &mut Mesh, hull: &Lines<'_>, s: f32) {
    let beam = hull.spec.beam;
    let r = (beam * 0.100).clamp(0.58, 0.98);
    for side in [-1., 1.] {
        let p = hull.deck(s, r * side);
        for j in [-1., 1.] {
            m.block(
                p + vec3(0., 0.35, j * r * 0.84),
                vec3(0.126, 0.926, 0.126),
                OXIDE,
            );
        }
        m.block(p + Vec3::Y * 0.833, vec3(0.197, 0.099, r * 2.12), OAK);
        for i in 0..7 {
            let root = p + vec3(0., 0.69, r * (i as f32 / 4. - 0.75));
            m.spar(root, root + Vec3::Y * 0.36, 0.015, 0.036, 4, PINE);
        }
    }
}

fn hatch(m: &mut Mesh, grating: Grating) {
    let Grating {
        center: c,
        length,
        width,
    } = grating;
    let rim = c + Vec3::Y * 0.20;
    m.block(c, vec3(width, 0.30, length), WALNUT);
    m.block(c + Vec3::Y * 0.16, vec3(width, 0.03, length), INK);
    for side in [-1., 1.] {
        m.block(
            rim + Vec3::X * side * width * 0.5,
            vec3(0.156, 0.128, length + 0.16),
            OAK,
        );
        m.block(
            rim + Vec3::Z * side * length * 0.5,
            vec3(width, 0.121, 0.162),
            OAK,
        );
    }
    let n = (length / 0.14) as u32;
    for i in 1..n {
        let t = i as f32 / n as f32 - 0.5;
        m.block(rim + Vec3::Z * length * t, vec3(width, 0.035, 0.064), PINE);
        m.block(rim + Vec3::X * width * t, vec3(0.067, 0.045, length), PINE);
    }
}

fn companionway(m: &mut Mesh, p: Vec3, size: f32) {
    let c = p + Vec3::Y * size * 0.18;
    m.block(c, vec3(1., 0.56, 0.81) * size, OAK);
    m.block(
        c + Vec3::Y * size * 0.281,
        vec3(1.08, 0.08, 0.92) * size,
        WALNUT,
    );
    m.block(
        c - Vec3::Z * size * 0.411,
        vec3(0.80, 0.49, 0.04) * size,
        TAR,
    );
    for i in 0..4 {
        m.block(
            c + vec3(0., 0.078 - i as f32 * 0.082, -0.487) * size,
            vec3(0.77, 0.061, 0.14) * size,
            PINE,
        );
    }
    // Skylight battens, with a pair of brass hinges on the sliding cover.
    m.block(
        c + Vec3::Y * 0.327 * size,
        vec3(0.79, 0.041, 0.61) * size,
        TAR,
    );
    for i in 0..5 {
        let x = i as f32 * 0.203 - 0.406;
        m.block(
            c + vec3(x, 0.356, 0.) * size,
            vec3(0.054, 0.052, 0.641) * size,
            PINE,
        );
    }
    for side in [-1., 1.] {
        m.block(
            c + vec3(0.340 * side, 0.248, 0.415) * size,
            vec3(0.087, 0.154, 0.038) * size,
            BRASS,
        );
        m.block(
            c + vec3(0.482 * side, 0., 0.382) * size,
            vec3(0.078, 0.547, 0.106) * size,
            WALNUT,
        );
    }
}

fn coil(m: &mut Mesh, hull: &Lines<'_>, (s, x): (f32, f32)) {
    let at = |i: f32| {
        let phase = i * std::f32::consts::TAU / 14.;
        let radius = 0.112 + i * 0.0039;
        let u = s + phase.cos() * radius / hull.spec.length;
        hull.deck(u, x + radius * phase.sin()) + Vec3::Y * 0.025
    };
    for i in 0..58 {
        m.rod(at(i as f32), at((i + 1) as f32), 0.0255, HEMP);
    }
}

/// Flared purchases, rope turns and whelps around the capstan barrel.
fn capstan_winch(m: &mut Mesh, p: Vec3, s: f32) {
    let at = |u| p + Vec3::Y * s * u;
    m.spar(at(-0.06), at(0.17), s * 0.48, s * 0.42, 8, TAR);
    m.spar(at(0.17), at(0.94), s * 0.34, s * 0.268, 8, OXIDE);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        let dir = vec3(a.cos(), 0., a.sin());
        m.beam(
            at(0.15) + dir * s * 0.397,
            at(0.954) + dir * s * 0.27,
            s * 0.117,
            s * 0.13,
            WALNUT,
        );
    }
    m.spar(at(0.95), at(1.135), s * 0.49, s * 0.512, 10, PINE);
    m.disc(at(1.135), Vec3::Y, 0.512 * s, 10, OAK);
    m.disc(at(1.139), Vec3::Y, 0.188 * s, 8, TAR);
}

fn cask(m: &mut Mesh, p: Vec3, h: f32) {
    let at = |t| p + Vec3::Y * h * t;
    m.spar(at(-0.044), at(0.5), h * 0.287, h * 0.352, 9, OAK);
    m.spar(at(0.5), at(1.), h * 0.352, h * 0.287, 9, OAK);
    m.disc(at(1.), Vec3::Y, h * 0.287, 9, PINE);
    for t in [0.16, 0.5, 0.85] {
        let rim = h * (0.372 - (t - 0.5_f32).abs() * 0.13);
        m.spar(at(t), at(t + 0.053), rim, rim, 9, IRON);
    }
}

/// Small open boat on two chocks between the foremast and mainmast.
fn boat(m: &mut Mesh, c: Vec3, length: f32, lod: Lod) {
    let breadth = length * 0.158;
    if lod == Lod::Far {
        // Preserve the pale gunwale and shadow inside the launch.
        let fore = c - Vec3::Z * 0.51 * length + Vec3::Y * breadth;
        let aft = c + Vec3::Z * 0.51 * length + Vec3::Y * breadth * 0.84;
        for side in [-1., 1.] {
            let shift = Vec3::X * side * breadth * 0.85;
            let a = fore.lerp(aft, 0.27) + shift;
            let b = fore.lerp(aft, 0.76) + shift;
            let low = c + 0.48 * shift;
            m.tri(fore, a, low, WHITE);
            m.tri(a, b, low, WHITE);
            m.tri(b, aft, low, WHITE);
            m.quad(fore, a, b, aft, WALNUT);
        }
        return;
    }
    let at = |u: f32, v: f32, side: f32| {
        let beam = (1. - u * u).max(0.).sqrt() * (0.84 + 0.14 * u) + 0.052;
        c + vec3(
            side * breadth * beam * (0.23 + 0.77 * v),
            breadth * (0.17 + 0.66 * v + 0.18 * u * u) - 0.027 * length * u,
            length * 0.5 * u,
        )
    };
    let n = lod.pick(12, 6, 0, 0);
    for side in [-1., 1.] {
        let on = c + Vec3::Z * length * 0.249 * side;
        m.block(
            on,
            vec3(breadth * 1.44, breadth * 0.59, breadth * 0.124),
            WALNUT,
        );
        for i in 0..n {
            let a = 2. * i as f32 / n as f32 - 1.;
            let b = 2. * (i + 1) as f32 / n as f32 - 1.;
            let side_at = |u, v| at(u, v, side);
            m.quad(
                side_at(a, 0.),
                side_at(a, 0.71),
                side_at(b, 0.71),
                side_at(b, 0.),
                OAK,
            );
            m.quad(
                side_at(a, 0.71),
                side_at(a, 1.),
                side_at(b, 1.),
                side_at(b, 0.71),
                WHITE,
            );
            m.quad(
                side_at(a, 0.),
                side_at(b, 0.),
                at(b, 0., 0.),
                at(a, 0., 0.),
                WALNUT,
            );
            if lod == Lod::Close {
                m.beam(side_at(a, 1.), side_at(b, 1.), 0.072, 0.078, TAR);
                if side > 0. && i % 2 == 1 {
                    m.beam(side_at(a, 0.79), at(a, 0.79, -side), 0.186, 0.05, PINE);
                }
            }
        }
        m.quad(
            at(side, 0., 1.),
            at(side, 1., 1.),
            at(side, 1., -1.),
            at(side, 0., -1.),
            WALNUT,
        );
    }
}
