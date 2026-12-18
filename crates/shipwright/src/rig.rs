//! Moving spars, sails and running rigging, posed from the physical rig.

use crate::{Lod, Mesh, deck, hull::Lines, paint::*, sails::Canvas, standing};
use glam::{Quat, Vec3, vec3};
use vessel::{SailKind, Ship};

pub(super) fn build(m: &mut Mesh, ship: &Ship, lod: Lod, time: f64) {
    let spec = &ship.spec;
    let hull = Lines::new(spec);
    let phase = ((time * 4.1) % (20. * std::f64::consts::PI)) as f32;
    for (i, (sail, state)) in spec.sails.iter().zip(&ship.sails).enumerate() {
        // At a few pixels per hull there is no resolved camber, but the
        // outline of independently braced and reefed canvas still matters.
        if lod == Lod::Horizon {
            if state.set > 0.003 {
                let corners = sail.posed_corners(state.angle, state.set);
                Canvas::silhouette(m, corners, hull.colors.cloth);
            }
            continue;
        }
        let start = m.indices.len();
        let canvas = Canvas::new(ship, i, phase + 2.46 * i as f32);
        if state.set > 0.003 {
            let shade = 0.945 + 0.055 * ((i * 19 % 7) as f32 / 6.);
            canvas.draw(m, lod, hull.colors.cloth.shade(shade));
        } else if lod == Lod::Close {
            m.canvas.push(None);
        }
        let [a, b, c, d] = canvas.corners;
        let radius = (spec.beam * 0.0165).clamp(0.072, 0.172);
        match sail.kind {
            SailKind::Square => {
                let r = radius * (1.25 - 0.66 * a.y / spec.masts[sail.mast].height);
                let l = (a - b) * 0.056;
                let yard = [a + l, b - l];
                spar(m, yard, r, lod);
                furl(m, [a, b], r, state.set, lod, sail.kind);
                if lod <= Lod::Mid {
                    square_lines(m, &hull, ship, i, yard, [d, c], lod);
                }
            }
            SailKind::Gaff => {
                spar(m, [d, c + (c - d) * 0.046], radius, lod);
                if state.set > 0.025 {
                    spar(m, [a, b + (b - a) * 0.060], radius * 0.82, lod);
                }
                furl(m, [d, c], radius, state.set, lod, sail.kind);
                if lod <= Lod::Mid {
                    let mast = spec.masts[sail.mast];
                    let neck = mast.at(sail.corners[0].y + 0.25 * spec.freeboard);
                    let throat = mast.at((sail.corners[1].y + spec.freeboard).min(mast.height));
                    let r = radius * 0.20;
                    m.line(neck, a, r, HEMP);
                    m.line(throat, a.lerp(b, 0.65), r, HEMP);
                    let peak = b + (b - a) * 0.06;
                    m.line(throat, peak, r, HEMP);
                    let sheet = deck::traveller(&hull, (2.25 * state.angle).tanh());
                    if lod == Lod::Close {
                        purchase(m, sheet, c, r);
                        // Hoops slide down the mast as the gaff is lowered.
                        let n = ((sail.corners[0].y - d.y) / 1.28).ceil().max(1.) as u32;
                        let mast_r = mast.heel_radius(spec.beam);
                        for j in 0..=n {
                            let mut p = d.lerp(a, j as f32 / n as f32);
                            let stack_height = d.y + j as f32 * 0.054;
                            if stack_height > p.y {
                                p += mast.at(stack_height) - mast.at(p.y);
                            }
                            let z = mast.at(p.y);
                            let h = mast_r * (1.11 - 0.32 * p.y / mast.height);
                            m.spar(z, z + Vec3::Y * 0.046, h, h, 8, HEMP);
                            m.line(z, p, r, HEMP);
                        }
                    } else {
                        m.line(sheet, c, r * 1.4, HEMP);
                    }
                }
            }
            SailKind::Jib => {
                furl(m, [a, d], radius * 0.64, state.set, lod, sail.kind);
                if lod <= Lod::Mid {
                    for s in [-1., 1.] {
                        let block = if d.z < -0.62 * spec.length {
                            standing::jib_block(&hull, s)
                        } else {
                            let fairlead = (0.68 + d.z / spec.length).clamp(0.082, 0.32);
                            hull.rail_at(fairlead, s)
                        };
                        m.line(c, block, radius * 0.22, HEMP);
                    }
                }
            }
        }
        if lod == Lod::Close {
            m.sail_ranges.push(start..m.indices.len());
        }
    }
    if lod <= Lod::Mid {
        rudder(m, ship);
    }
}

/// Taper from the sling toward the tips, bind in contrasting tarred bands.
fn spar(m: &mut Mesh, [a, b]: [Vec3; 2], r: f32, lod: Lod) {
    if lod >= Lod::Far {
        m.line(a, b, r * 1.35, TAR);
        return;
    }
    let mid = (a + b) * 0.5;
    for tip in [a, b] {
        m.spar(mid, tip, r * 1.25, r * 0.65, lod.pick(6, 4, 3, 3), WALNUT);
        if lod == Lod::Close {
            m.spar(tip.lerp(mid, 0.18), tip, r * 0.84, r * 0.73, 6, TAR);
            m.disc(tip, tip - mid, r * 0.73, 6, PINE);
            m.spar(tip.lerp(mid, 0.76), mid, r * 1.19, r * 1.33, 6, TAR);
        }
    }
}

/// A doubled sheet between the traveller and the clew. Sliding the lower
/// block to leeward keeps the running parts well clear of the helmsman.
fn purchase(m: &mut Mesh, a: Vec3, b: Vec3, r: f32) {
    let axis = (b - a).normalize_or(Vec3::Y);
    let side = axis.cross(Vec3::Z).normalize_or(Vec3::X);
    let radius = (4.8 * r).min(0.18 * a.distance(b));
    let p = a + axis * radius;
    let q = b - axis * radius;
    for c in [p, q] {
        let end = c + axis * radius;
        m.spar(
            c - axis * radius,
            end,
            radius * 0.73,
            radius * 0.73,
            6,
            WALNUT,
        );
        m.disc(c - axis * radius, -axis, radius * 0.73, 6, BRASS);
        m.disc(end, axis, radius * 0.73, 6, BRASS);
    }
    for offset in [-side, side] {
        let d = offset * radius * 0.42;
        m.line(p + d, q + d, r * 0.82, HEMP);
    }
}

/// Bundles of canvas gathered around the yard, with the gaskets drawn in.
fn furl(m: &mut Mesh, [a, b]: [Vec3; 2], r: f32, set: f32, lod: Lod, kind: SailKind) {
    if set >= 0.999 {
        return;
    }
    // A roll's cross section is proportional to the amount of stowed
    // fabric. Tie positions stay fixed as it shrinks into the spar.
    // The gaff sail sits on top of the boom to leave headroom below.
    let atop = kind == SailKind::Gaff;
    let size = r * (1. - set).sqrt() * if atop { 2.5 } else { 3.28 };
    let rise = Vec3::Y
        * size
        * match kind {
            SailKind::Gaff => 0.89,
            SailKind::Square => 0.67 * set * set,
            SailKind::Jib => 0.,
        };
    let (a, b) = (a + rise, b + rise);
    // A wrapped bundle is effectively opaque even in strong backlight.
    let cloth = BUNDLE;
    if lod != Lod::Close {
        m.rod(a, b, size, cloth);
        return;
    }
    let count = (a.distance(b) / 1.68).round().clamp(4., 12.) as u32;
    let waist = 0.85 * size;
    for i in 0..count {
        let p = a.lerp(b, i as f32 / count as f32);
        let q = a.lerp(b, (i + 1) as f32 / count as f32);
        let mid = p.lerp(q, 0.49);
        let cord = p.lerp(q, 0.073);
        let wad = size * (1. + (i * 11 % 5) as f32 * 0.021);
        let edge = if atop { 0.76 * size } else { 0.10 * size };
        let start = if i == 0 { edge } else { waist };
        let end = if i + 1 == count { edge } else { waist };
        m.spar(p, cord, start, waist, 7, HEMP);
        m.spar(cord, mid, waist, wad, 7, cloth);
        m.spar(mid, q, wad, end, 7, cloth.shade(0.92));
        if atop && i > 0 {
            let away = (p - a).normalize_or(Vec3::Z);
            let taper = (2. * i as f32 / count as f32 - 1.).abs();
            let radius = r.min(1.86 * size) * (1.34 - 0.57 * taper);
            m.spar(p - rise, cord - rise, radius, radius, 6, HEMP);
            for side in [-1., 1.] {
                let out = away.cross(Vec3::Y) * side;
                m.rod(p + out * waist, p - rise + out * radius, 0.023, HEMP);
            }
        }
    }
    if atop {
        m.disc(a, a - b, 0.76 * size, 7, cloth);
        m.disc(b, b - a, 0.76 * size, 7, cloth);
    }
}

fn square_lines(
    m: &mut Mesh,
    hull: &Lines<'_>,
    ship: &Ship,
    index: usize,
    yard: [Vec3; 2],
    clews: [Vec3; 2],
    lod: Lod,
) {
    let spec = &ship.spec;
    let sail = &spec.sails[index];
    let mast = spec.masts[sail.mast];
    let r = spec.beam * lod.pick(0.0031, 0.0041, 0., 0.);
    let lower = spec
        .sails
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            s.kind == SailKind::Square && s.mast == sail.mast && s.corners[0].y < sail.corners[0].y
        })
        .max_by(|(_, a), (_, b)| a.corners[0].y.total_cmp(&b.corners[0].y));
    let attachment = if let Some((j, below)) = lower {
        let [a, b, ..] = below.corners_at(ship.sails[j].angle);
        [a, b]
    } else if sail.corners[3].y > 0.38 * mast.height {
        // Crossjack below a mizzen topsail or a cutter's square topsail.
        let [_, _, c, d] = sail.corners_at(ship.sails[index].angle);
        let rest = Vec3::NEG_Y * spec.beam * 0.045;
        spar(m, [d + rest, c + rest], r * 3.65, lod);
        [d + rest, c + rest]
    } else {
        let station = (0.66 + mast.z / spec.length).min(0.93);
        [hull.rail_at(station, -1.), hull.rail_at(station, 1.)]
    };
    let upper = spec
        .sails
        .iter()
        .filter(|s| {
            s.kind == SailKind::Square && s.mast == sail.mast && s.corners[0].y > sail.corners[0].y
        })
        .map(|s| s.corners[3].y)
        .min_by(f32::total_cmp);
    let h = upper.map_or(mast.height, |y| y - 0.008 * spec.beam);
    let lift = mast.at(h.min(yard[0].y + 0.11 * mast.height));
    if lod == Lod::Close {
        let center = yard[0].lerp(yard[1], 0.5);
        let strap = mast.at(center.y);
        m.rod(center, strap, 2.7 * r, TAR);
        m.rod(
            center + Vec3::Y * r,
            strap + Vec3::Y * r * 6.,
            1.14 * r,
            HEMP,
        );
    }
    let lead = spec
        .masts
        .get(sail.mast + 1)
        .and_then(|next| {
            let y = yard[0].y;
            let target = y.min(next.height * 0.99);
            let upper = spec
                .sails
                .iter()
                .filter(|s| s.kind == SailKind::Square && s.mast == sail.mast + 1)
                .min_by(|a, b| {
                    (a.corners[0].y - target)
                        .abs()
                        .total_cmp(&(b.corners[0].y - target).abs())
                })?;
            let y_next = upper.corners[0].y;
            let level = if y_next - y > 0.26 * spec.beam {
                upper.corners[3].y - spec.beam * 0.10
            } else {
                y_next + 0.046 * spec.beam
            };
            Some(next.at(level))
        })
        .or_else(|| {
            if sail.mast > 0 && upper.is_none() {
                let previous = spec.masts[sail.mast - 1];
                let head = spec
                    .sails
                    .iter()
                    .filter(|s| s.mast == sail.mast - 1 && s.kind == SailKind::Square)
                    .map(|s| s.corners[0].y)
                    .max_by(f32::total_cmp);
                return Some(
                    previous.at(head.unwrap_or(previous.height * 0.83) + 0.039 * spec.beam),
                );
            }
            let (gaff, state) = spec
                .sails
                .iter()
                .zip(&ship.sails)
                .find(|(s, _)| s.kind == SailKind::Gaff && s.mast == sail.mast)?;
            let [a, b, ..] = gaff.posed_corners(state.angle, state.set);
            Some(b + (b - a) * 0.060)
        });
    for i in 0..2 {
        m.line(attachment[i], clews[i], r, HEMP);
        m.line(yard[i], lift, r * 0.85, STAY);
        if lod == Lod::Close {
            let sign = if i == 0 { -1. } else { 1. };
            let brace = lead.unwrap_or_else(|| hull.rail_at(0.517 + mast.z / spec.length, sign));
            m.line(yard[i], brace, r * 0.79, HEMP);
        }
    }
}

fn rudder(m: &mut Mesh, ship: &Ship) {
    let d = ship.spec.draft;
    let center = vec3(0., 0., ship.spec.length * 0.433);
    let turn = Quat::from_rotation_y(ship.rudder);
    let aft = turn * Vec3::Z;
    let top = center + Vec3::Y * 0.32 * d;
    let bottom = center - Vec3::Y * 0.92 * d;
    m.spar(top, bottom, 0.074 * d, 0.048 * d, 6, TAR);
    let stock = [
        center + Vec3::Y * 0.194 * d,
        center + Vec3::Y * 0.109 * d + aft * 0.258 * d,
        center - Vec3::Y * 0.784 * d + aft * 0.463 * d,
        bottom + aft * 0.368 * d,
        bottom,
    ];
    let thickness = turn * Vec3::X * d * 0.036;
    for shift in [-thickness, thickness] {
        m.quad(
            stock[0] + shift,
            stock[1] + shift,
            stock[2] + shift,
            stock[4] + shift,
            WALNUT,
        );
        m.tri(stock[2] + shift, stock[3] + shift, stock[4] + shift, WALNUT);
    }
    for pair in stock.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        m.quad(
            a - thickness,
            a + thickness,
            b + thickness,
            b - thickness,
            OAK,
        );
    }
    for t in [0.12, -0.19, -0.54, -0.77] {
        let rise = center + Vec3::Y * t * d;
        let span = aft * d * (0.14 - t * 0.117);
        m.slab(
            rise + span * 0.5,
            span * 0.5,
            thickness * 1.16,
            Vec3::Y * d * 0.021,
            HOOP,
        );
    }
}
