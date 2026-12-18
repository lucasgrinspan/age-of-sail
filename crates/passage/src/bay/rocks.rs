//! The charted rocks have homothetic horizontal sections. This gives the
//! mesh, the ebb line and hull contact exactly the same six planar sides
//! at any height, including the submerged footing.
use super::{ISLANDS, Ship, Vec2, Vec3};
use std::{f32::consts::TAU, sync::LazyLock};

const BEACHES: usize = 6;
const BINS: usize = 128;
const STEP: f32 = 16.;
const FOOT: f32 = 1.09;
const LIP: f32 = 0.61;

/// Convex, faceted shoulder emerging from a broader submerged base.
pub struct Rock {
    center: Vec2,
    base: f32,
    height: f32,
    outline: [Vec2; 6],
    normals: [Vec2; 6],
    radius: f32,
}

impl Rock {
    /// Apex, then three rings from the smallest to the widest. Indices
    /// run counter-clockwise in the chart plane, starting along the same
    /// edge of each ring.
    pub fn faces(&self) -> (Vec3, [[Vec3; 6]; 3]) {
        let lift = |p: Vec2, h: f32| Vec3::new(p.x, h, p.y);
        (
            lift(self.center, self.base + self.height),
            [LIP, 1., FOOT].map(|scale| {
                self.outline
                    .map(|p| lift(self.center + p * scale, self.level(scale)))
            }),
        )
    }

    fn level(&self, s: f32) -> f32 {
        let y = if s < LIP {
            1. - 0.34 * s / LIP
        } else if s < 1. {
            0.66 - 0.85 * ((s - LIP) / (1. - LIP))
        } else {
            -0.19 - 1.87 * ((s - 1.) / (FOOT - 1.))
        };
        self.base + self.height * y
    }

    fn extent(&self, level: f32) -> f32 {
        let h = (level - self.base) / self.height;
        if h > 0.66 {
            LIP * (1. - h) / 0.34
        } else if h > -0.19 {
            LIP + (1. - LIP) * (0.66 - h) / 0.85
        } else {
            (1. + (FOOT - 1.) * (-0.19 - h) / 1.87).min(FOOT)
        }
    }

    fn elevation(&self, p: Vec2) -> f32 {
        let d = p - self.center;
        if d.length_squared() > self.radius * self.radius {
            return f32::NEG_INFINITY;
        }
        let t = self.normals.iter().map(|n| n.dot(d)).fold(0., f32::max);
        if t > FOOT {
            f32::NEG_INFINITY
        } else {
            self.level(t)
        }
    }
}

struct Chart {
    objects: [Vec<Rock>; BEACHES],
    bins: Vec<Vec<(u8, u16)>>,
}
fn tile(p: Vec2) -> usize {
    let b = (p / STEP).floor().as_ivec2() + glam::IVec2::splat(BINS as i32 / 2);
    if b.min_element() < 0 || b.max_element() >= BINS as i32 {
        BINS * BINS
    } else {
        b.x as usize + BINS * b.y as usize
    }
}

static CHART: LazyLock<Chart> = LazyLock::new(|| {
    // Independent random streams keep outlines and contact stable if
    // the terrain tessellation, tree density or stone palette changes.
    let seeds = [
        0x85695b77u32,
        0x1a4620be,
        0xaf22e605,
        0x43ffab4c,
        0xd8dc7093,
        0x5f3982da,
    ];
    let mut bins = vec![Vec::new(); BINS * BINS + 1];
    let objects = std::array::from_fn(|id| {
        let island = ISLANDS[id];
        let mut seed = seeds[id];
        let count = if id < 3 { 310 } else { 164 };
        (0..count)
            .map(|index| {
                let u: [f32; 32] = std::array::from_fn(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    ((seed >> 8) as f32) * (1. / 16777216.)
                });
                let pivot = island.along(u[0] * TAU, 0.88 + 0.181 * u[1]);
                let radius = 0.5 + 0.7 * u[2] + u[3].powi(3) * 4.;
                let base = island.height(pivot);
                let height = radius * (0.78 + u[4] * 0.54);
                let turn = Vec2::from_angle(TAU * u[5]);
                let shape = Vec2::new(1.13 + 0.74 * u[6], 0.93 + 0.49 * u[7]) * radius;
                let tip = Vec2::new(u[8] - 0.5, u[9] - 0.5) * 0.47;
                let center = pivot + turn.rotate(tip * shape);
                let outline: [Vec2; 6] = std::array::from_fn(|j| {
                    let theta = TAU * (j as f32 + (u[10 + j] - 0.5) * 0.53) / 6.;
                    turn.rotate((Vec2::from_angle(theta) - tip) * shape)
                });
                // n·(p-centre)=1 at each of the six edges. Their maximum
                // is the exact scale where a section first touches p.
                let normals = std::array::from_fn(|i| {
                    let axis = (outline[(i + 1) % 6] - outline[i]).perp();
                    axis / axis.dot(outline[i])
                });
                let radius = outline.iter().map(|v| v.length()).fold(0., f32::max) * FOOT;
                let lo = tile(center - radius);
                let hi = tile(center + radius);
                for z in lo / BINS..=hi / BINS {
                    for x in lo % BINS..=hi % BINS {
                        bins[z * BINS + x].push((id as u8, index as u16));
                    }
                }
                Rock {
                    center,
                    base,
                    height,
                    outline,
                    normals,
                    radius,
                }
            })
            .collect()
    });
    Chart { objects, bins }
});

/// Deterministic rocks used by sounding, grounding and the shoreline solver.
pub fn rocks(island: usize) -> &'static [Rock] {
    CHART.objects.get(island).map_or(&[], Vec::as_slice)
}

pub(super) fn elevation(p: Vec2) -> f32 {
    let chart = &*CHART;
    chart.bins[tile(p)]
        .iter()
        .map(|&(group, i)| chart.objects[group as usize][i as usize].elevation(p))
        .fold(f32::NEG_INFINITY, f32::max)
}

const STATIONS: usize = 17;
type Lines = [Vec2; 2 * STATIONS];

/// Use the wider of the deck and waterline offsets to leave room for the
/// transom and the flare of the bow. Coordinates relative to the keel.
fn outline(ship: &Ship, forward: Vec2) -> Lines {
    let spec = &ship.spec;
    std::array::from_fn(|i| {
        let (fraction, sign) = if i < STATIONS {
            (i, 1.)
        } else {
            (2 * STATIONS - 1 - i, -1.)
        };
        let s = fraction as f32 / (STATIONS - 1) as f32;
        let (a, b) = spec.hull_offsets(s);
        forward * (spec.length * (0.5 - s)) + forward.perp() * (0.5 * spec.beam * sign * a.max(b))
    })
}

pub(super) struct Contact {
    pub gap: f32,
    pub normal: Vec2,
    pub arm: Vec2,
    pub top: f32,
    pub below_keel: bool,
    pub under_bottom: bool,
}

/// The rock and waterline overlap iff no edge normal separates them.
/// Along each normal solve for the first section of stone that touches
/// the hull. This also gives the shallowest point *under* the outline.
fn contact(hull: &Lines, p: Vec2, rock: &Rock, scale: f32) -> Option<Contact> {
    let delta = p - rock.center;
    let mut normal = Vec2::ZERO;
    let mut gap = f32::NEG_INFINITY;
    let mut first = 0_f32;
    let axes = rock
        .normals
        .iter()
        .copied()
        .chain((0..hull.len()).map(|i| (hull[(i + 1) % hull.len()] - hull[i]).perp()));
    for axis in axes {
        let Some(a) = axis.try_normalize() else {
            continue;
        };
        for n in [a, -a] {
            let near = delta.dot(n) + hull.iter().map(|q| q.dot(n)).fold(f32::INFINITY, f32::min);
            let extent = rock.outline.iter().map(|r| r.dot(n)).fold(0., f32::max);
            let separation = near - scale * extent;
            if separation > 0.85 && near > extent * FOOT {
                return None;
            }
            first = first.max(near / extent);
            if separation > gap {
                gap = separation;
                normal = n;
            }
        }
    }
    // Centre the reaction on the common part of the opposing support
    // edges. A point meeting a flat flank uses the point's own lever arm.
    let side = normal.perp();
    let span = |points: &[Vec2], n: Vec2| {
        let best = points
            .iter()
            .map(|q| q.dot(n))
            .fold(f32::NEG_INFINITY, f32::max);
        points
            .iter()
            .filter(|q| q.dot(n) > best - 0.015)
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), q| {
                (a.min(q.dot(side)), b.max(q.dot(side)))
            })
    };
    let (a, b) = span(hull, -normal);
    let (c, d) = span(&rock.outline, normal);
    let center = delta.dot(side);
    let t = 0.5 * (a.max(scale * c - center) + b.min(scale * d - center));
    let top = if first > FOOT {
        f32::NEG_INFINITY
    } else {
        rock.level(first)
    };
    Some(Contact {
        gap,
        normal,
        arm: side * t.clamp(a, b),
        top,
        below_keel: scale == 0.,
        under_bottom: first <= 1e-6,
    })
}

pub(super) fn nearby(
    ship: &Ship,
    p: Vec2,
    dir: Vec2,
    level: f32,
) -> impl Iterator<Item = Contact> + use<> {
    let hull = outline(ship, dir);
    let length = ship.spec.length * 0.6;
    CHART.objects.iter().flatten().filter_map(move |r| {
        let limit = length + r.radius + 1.;
        if r.center.distance_squared(p) > limit * limit {
            return None;
        }
        contact(&hull, p, r, r.extent(level).max(0.))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3Swizzles;

    #[test]
    fn soundings_and_contact_reconstruct_the_visible_facets() {
        let mut facets = 0;
        let mut delta = 0_f32;
        let mut radial = 0_f32;
        for group in 0..BEACHES {
            for r in rocks(group) {
                let (apex, rings) = r.faces();
                let mut previous = [apex; 6];
                for (k, ring) in rings.into_iter().enumerate() {
                    for i in 0..6 {
                        let j = (i + 1) % 6;
                        let a = (previous[i] + ring[i] + ring[j]) / 3.;
                        let b = (previous[i] + previous[j] + ring[j]) / 3.;
                        for p in [a, b].into_iter().take(1 + usize::from(k > 0)) {
                            let h = r.elevation(p.xz());
                            assert!(h.is_finite());
                            delta = delta.max((p.y - h).abs());
                            let s = r.extent(p.y);
                            let scale = r.normals[i].dot(p.xz() - r.center);
                            radial = radial.max((s - scale).abs() * r.radius);
                            assert!(elevation(p.xz()) >= h);
                            facets += 1;
                        }
                    }
                    previous = ring;
                }
            }
        }
        eprintln!(
            "Rocks, {facets} facets, maximum vertical error {delta:.6} m, radial error {radial:.6} m"
        );
        assert!(facets > 40000 && delta < 0.003 && radial < 0.0005);
    }
}
