//! Stepped masts, channels, deadeyes and the standing rigging. The location
//! of the tops follows each rig's actual yard heights, including a cutter's
//! square topsail with no course under it.

use crate::{Lod, Mesh, hull::Lines, paint::*};
use glam::{Vec3, vec3};
use vessel::{HullClass, MastSpec, SailKind};

pub(super) fn build(m: &mut Mesh, hull: &Lines<'_>, lod: Lod) {
    let spec = hull.spec;
    for (i, &mast) in spec.masts.iter().enumerate() {
        let mut lower = mast.height;
        let mut upper = mast.height;
        for panel in spec
            .sails
            .iter()
            .filter(|s| s.mast == i && s.kind == SailKind::Square)
        {
            for y in [panel.corners[0].y, panel.corners[3].y] {
                if y > 0.38 * mast.height && y < 0.64 * mast.height {
                    lower = lower.min(y);
                }
                if y > 0.67 * mast.height {
                    upper = upper.min(y);
                }
            }
        }
        let lower = (lower + 0.086 * spec.beam).min(0.685 * mast.height);
        let upper = (upper + 0.059 * spec.beam).min(0.83 * mast.height);
        mast_and_caps(m, hull, lod, mast, lower, upper);
        if lod == Lod::Horizon {
            continue;
        }
        if lod == Lod::Far {
            let station = (0.555 + mast.z / spec.length).min(0.97);
            for side in [-1., 1.] {
                m.line(
                    hull.rail_at(station, side),
                    mast.at(lower),
                    spec.beam * 0.011,
                    STAY,
                );
            }
        }

        if i > 0 {
            let previous = spec.masts[i - 1];
            let r = spec.beam * lod.pick(0.0048, 0.006, 0.009, 0.);
            let target = |h: f32| {
                let gap = spec
                    .sails
                    .iter()
                    .filter(|s| s.mast == i && s.kind == SailKind::Square)
                    .flat_map(|s| {
                        [
                            s.corners[0].y + 0.062 * spec.beam,
                            s.corners[3].y - 0.09 * spec.beam,
                        ]
                    })
                    .min_by(|a, b| (a - h).abs().total_cmp(&(b - h).abs()));
                mast.at(gap.unwrap_or(h))
            };
            m.line(target(lower), previous.at(lower * 0.56), r, STAY);
            if lod <= Lod::Mid {
                m.line(
                    target(upper),
                    previous.at(upper - spec.beam * 0.68),
                    0.74 * r,
                    STAY,
                );
                m.line(
                    target(mast.height),
                    previous.at((mast.height - spec.beam * 0.52).min(previous.height * 0.88)),
                    0.65 * r,
                    STAY,
                );
            }
        }
        if lod <= Lod::Mid {
            shrouds(m, hull, lod, mast, lower, upper);
        }
    }

    for sail in spec.sails.iter().filter(|s| s.kind == SailKind::Jib) {
        if lod == Lod::Horizon {
            break;
        }
        let [a, _, _, d] = sail.corners;
        let mast = spec.masts[sail.mast];
        let r = spec.beam * lod.pick(0.0036, 0.005, 0.007, 0.);
        m.line(mast.at(a.y + 0.045 * spec.beam), a, r, STAY);
        m.line(a, d, r, STAY);
    }
    bowsprit(m, hull, lod);
}

fn mast_and_caps(m: &mut Mesh, hull: &Lines<'_>, lod: Lod, mast: MastSpec, lower: f32, upper: f32) {
    let spec = hull.spec;
    let base = 0.5 + mast.z / spec.length;
    let heel = hull.sheer(base);
    let r = mast.heel_radius(spec.beam);
    let tip = mast.at(mast.height);
    if lod >= Lod::Far {
        m.spar(mast.at(heel), tip, r * 1.24, r * 0.5, 3, TAR);
        return;
    }
    let n = lod.pick(8, 5, 3, 3);
    let (top, trees) = (mast.at(lower), mast.at(upper));
    m.spar(mast.at(heel), top, r, 0.77 * r, n, PINE);
    m.spar(top, trees, r * 0.68, 0.48 * r, n, OAK);
    m.spar(trees, tip, r * 0.48, 0.25 * r, n, PINE);
    m.spar(
        mast.at(lower - 3.4 * r),
        mast.at(lower + 2.5 * r),
        r * 0.88,
        r * 0.81,
        n,
        TAR,
    );
    m.spar(
        mast.at(upper - r),
        mast.at(upper + 1.7 * r),
        r * 0.59,
        r * 0.54,
        n,
        TAR,
    );
    m.spar(
        mast.at(heel),
        mast.at(heel + 2.4 * r),
        r * 1.33,
        r * 1.14,
        n,
        TAR,
    );
    if lod == Lod::Close {
        // Iron hoops on the lower mast and a gilded truck at the head.
        for j in 1..=8 {
            let u = j as f32 / 9.;
            let y = heel + (lower - heel) * u;
            let hoop = r * (1.065 - 0.23 * u);
            m.spar(
                mast.at(y - 0.21 * r),
                mast.at(y + 0.21 * r),
                hoop,
                hoop,
                n,
                TAR,
            );
        }
        m.spar(tip - Vec3::Y * r * 0.55, tip, r * 0.48, r * 0.48, 6, BRASS);
        m.disc(tip, Vec3::Y, r * 0.48, 6, BRASS);
    }
    // Keep the square fighting top clear of the yard forward of the mast.
    let width = spec.beam * 0.182;
    let front = top - Vec3::Z * (0.043 * spec.beam);
    let aft = top + Vec3::Z * (0.127 * spec.beam);
    let center = (front + aft) * 0.5;
    m.block(center, vec3(2. * width, 0.52 * r, aft.z - front.z), TAR);
    if lod == Lod::Close {
        m.block(
            center + Vec3::Y * (0.23 * r),
            vec3(2.03 * width, 0.17 * r, aft.z - front.z),
            PINE,
        );
        let rail = Vec3::Y * (2.4 * r);
        for x in [-1., -0.5, 0., 0.5, 1.] {
            let foot = aft + Vec3::X * (x * width);
            m.line(foot, foot + rail, r * 0.13, TAR);
        }
        let edge = Vec3::X * width;
        m.rod(aft + rail - edge, aft + rail + edge, r * 0.12, GILT);
        for side in [-1., 1.] {
            let foot = mast.at(lower - 4.2 * r);
            for z in [front, aft] {
                m.beam(foot, z + side * edge, r * 0.47, r * 0.47, TAR);
            }
            m.block(
                trees + Vec3::Z * (side * 0.63 * r),
                vec3(1.17 * width, 0.39 * r, 0.36 * r),
                TAR,
            );
        }
    }
}

fn shrouds(m: &mut Mesh, hull: &Lines<'_>, lod: Lod, mast: MastSpec, lower: f32, upper: f32) {
    let spec = hull.spec;
    let beam = spec.beam;
    let station = 0.5 + mast.at(spec.freeboard).z / spec.length;
    let gaff = spec
        .sails
        .iter()
        .any(|s| s.kind == SailKind::Gaff && spec.masts[s.mast].z == mast.z);
    let station = station - if gaff { 0.024 } else { 0. };
    let end = (station + if gaff { 0.036 } else { 0.118 }).min(0.975);
    let thick = beam * lod.pick(0.0044, 0.006, 0., 0.);
    let low = match spec.class {
        HullClass::Cutter => 4,
        HullClass::Brig => 6,
        HullClass::Frigate => 7,
    };
    for sign in [-1., 1.] {
        let out = sign * Vec3::X;
        let depth = 0.055 * beam;
        let seat = |s| {
            let p = hull.side(s, 0.96);
            vec3(sign * (p.x + depth), p.y, p.z)
        };
        let start = seat(station);
        let stop = seat(end);
        let shift = out * (0.44 * depth);
        m.beam(start - shift, stop - shift, 1.36 * depth, 0.36 * depth, TAR);
        let count = if lod == Lod::Close { low } else { 3 };
        let shroud = |t| {
            let from = start.lerp(stop, t) + Vec3::Y * (0.87 * depth);
            let to = mast.at(lower + 0.19 * depth)
                + out * (0.018 * beam)
                + Vec3::Z * ((t - if gaff { 0.04 } else { 0. }) * 0.035 * beam);
            (from, to)
        };
        for i in 0..count {
            let t = i as f32 / (count - 1) as f32;
            let (from, to) = shroud(t);
            m.line(from, to, thick, STAY);
            if lod == Lod::Close {
                let plate = hull.side(station + (end - station) * t, 0.772);
                m.line(
                    from,
                    vec3(sign * plate.x, plate.y, plate.z),
                    thick * 1.36,
                    TAR,
                );
                let deadeye = from + out * 0.013;
                m.rod(from - out * 0.18 * depth, deadeye, depth * 0.29, WALNUT);
                m.disc(deadeye, out, depth * 0.29, 6, TAR);
            } else {
                m.line(from, from - Vec3::Y * depth, thick, STAY);
            }
        }
        let (a, b) = shroud(0.);
        let (d, c) = shroud(1.);
        let steps = if lod == Lod::Close {
            ((b.y - a.y) / 0.49) as u32
        } else {
            8
        };
        for i in 1..steps {
            let t = i as f32 / steps as f32;
            m.line(a.lerp(b, t), d.lerp(c, t), thick * 0.51, STAY);
        }

        let cap = mast.at(upper) + out * (0.023 * beam);
        let first = mast.at(lower) + out * (0.175 * beam);
        let last = first + Vec3::Z * 0.12 * beam;
        m.line(first, cap, thick * 0.84, STAY);
        m.line(last, cap, thick * 0.84, STAY);
        if lod == Lod::Close {
            m.line(first.lerp(last, 0.5), cap, thick * 0.78, STAY);
            for j in 1..11 {
                let t = j as f32 / 11.;
                m.line(first.lerp(cap, t), last.lerp(cap, t), thick * 0.42, STAY);
            }
            m.line(
                mast.at(upper) + out * (0.097 * beam),
                mast.at(mast.height * 0.94),
                thick * 0.79,
                STAY,
            );
            if !gaff {
                let fall = hull.rail_at((end + 0.035).min(0.984), sign);
                m.line(fall, cap, thick, STAY);
            }
        }
        // Lead the upper backstay from the after end of the fighting top.
        // A direct lead down to the channel cuts across a close-hauled yard.
        m.line(last, mast.at(mast.height * 0.948), thick * 0.88, STAY);
    }
}

/// A pair of blocks just abaft the outer jib, forward of the staysail tack.
/// The lazy sheet can run outside the staysail as the clew sweeps across.
pub(super) fn jib_block(hull: &Lines<'_>, side: f32) -> Vec3 {
    let beam = hull.spec.beam;
    let root = hull.rail_at(0., 0.) + Vec3::Y * 0.0124 * beam;
    root.lerp(hull.spec.bowsprit, 0.237) + Vec3::X * side * 0.075 * beam
}

fn bowsprit(m: &mut Mesh, hull: &Lines<'_>, lod: Lod) {
    let spec = hull.spec;
    let r = spec.beam * 0.031;
    let tip = spec.bowsprit;
    let stem = hull.rail_at(0., 0.) + Vec3::Y * 0.4 * r;
    let base = stem + (stem - tip) * (0.063 * spec.length / (stem.z - tip.z).max(0.1));
    let end = base.lerp(tip, 0.64);
    if lod >= Lod::Far {
        m.spar(base, tip, r * 1.31, r * 0.58, 4, OAK);
        return;
    }
    m.spar(base, end, r, r * 0.74, 7, PINE);
    m.spar(end, tip, r * 0.64, r * 0.29, 6, OAK);
    m.spar(base, base.lerp(end, 0.43), r * 1.04, r * 0.91, 7, TAR);
    m.spar(end.lerp(base, 0.14), end, r * 0.86, r * 0.82, 6, TAR);
    let heel = Vec3::new(0., 1., 1.) * hull.side(0., 0.26);
    let knee = if spec.class == HullClass::Cutter {
        end
    } else {
        end - Vec3::Y * spec.beam * 0.31
    };
    if knee != end {
        m.spar(end, knee, r * 0.41, r * 0.18, 5, TAR);
    }
    if knee != end {
        m.line(heel, end, r * 0.16, STAY);
    }
    m.line(heel, knee, r * 0.15, STAY);
    m.line(knee, tip, r * 0.14, STAY);
    for s in [-1., 1.] {
        let anchor = hull.rail_at(0.135, s);
        m.line(anchor, tip, r * 0.13, STAY);
        m.line(anchor, end, r * 0.17, STAY);
    }
    if lod == Lod::Close {
        // Heel of the bowsprit is wedged between bitts bolted to the deck.
        let aft = (base - end).normalize();
        m.disc(base, aft, r * 1.04, 7, TAR);
        m.disc(base + aft * 0.011, aft, r * 0.83, 7, OAK);
        m.disc(base + aft * 0.022, aft, r * 0.19, 7, BRASS);
        let station = 0.5 + base.z / spec.length;
        for side in [-1., 1.] {
            let heel = hull.deck(station, side * r * 1.21) - Vec3::Y * 0.048;
            let top = heel.with_y(base.y + r * 1.33);
            m.beam(heel, top, 0.77 * r, 1.51 * r, WALNUT);
            m.block(top, vec3(0.96, 0.27, 1.65) * r, PINE);
            m.block(top - Vec3::Y * 0.48 * r, vec3(0.84, 0.18, 1.58) * r, TAR);
            let pin = base + vec3(1.216 * side, 0., 0.762) * r;
            m.rod(pin, pin + Vec3::Z * 0.05, r * 0.20, IRON);
            m.disc(pin + Vec3::Z * 0.05, Vec3::Z, 0.2 * r, 6, BRASS);
        }
        for t in [0.21, 0.26, 0.63, 0.75, 0.98] {
            let p = base.lerp(end, t);
            let radius = r * (1.1 - 0.19 * t);
            m.spar(p, p + (end - base) * 0.027, radius, radius, 7, HEMP);
        }
    }
    if spec
        .sails
        .iter()
        .any(|s| s.kind == SailKind::Jib && s.corners[3].z < -0.62 * spec.length)
    {
        m.rod(jib_block(hull, -1.), jib_block(hull, 1.), r * 0.41, TAR);
        for side in [-1., 1.] {
            let c = jib_block(hull, side);
            m.spar(
                c - Vec3::Y * r * 0.56,
                c + Vec3::Y * r * 0.56,
                r * 0.39,
                r * 0.44,
                5,
                WALNUT,
            );
            m.line(c, hull.rail_at(0.14, side), r * 0.14, HEMP);
        }
    }
}
