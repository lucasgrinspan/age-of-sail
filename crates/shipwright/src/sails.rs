//! Cut and move each piece of canvas independently. Pressure in the vessel
//! solver controls the side and depth of the draft. The cloth is supported
//! at its spars and clews, with freer motion near the belly and leeches.

use crate::{Lod, Mesh, Vertex, paint::*};
use glam::{Quat, Vec3};
use vessel::{SailKind, Ship};

pub(super) struct Canvas {
    pub corners: [Vec3; 4],
    kind: SailKind,
    normal: Vec3,
    fill: f32,
    drop: f32,
    chord: f32,
    phase: f32,
    clearance: f32,
    staysail: Option<Stay>,
}

/// The two edges of the triangular staysail slope forward as they descend.
/// When the fore course is braced hard there may be very little room between
/// these edges and the shrouds. Bound the belly in the normal direction
/// near each edge, letting the cloth curve around it on either side.
struct Stay {
    head: Vec3,
    slopes: [Vec3; 2],
    beam: f32,
}

impl Stay {
    fn bound(&self, p: Vec3, n: Vec3, draft: f32) -> f32 {
        let tangent = Vec3::new(-n.z, 0., n.x);
        self.slopes
            .iter()
            .zip([6.8, 1.8])
            .fold(draft, |free, (slope, stiffness)| {
                let offset = self.head + slope * (p.y - self.head.y) - p;
                let distance = tangent.dot(offset);
                let bound =
                    n.dot(offset) - 0.026 * self.beam + stiffness * distance * distance / self.beam;
                free.min(bound.max(0.))
            })
    }
}

impl Canvas {
    pub fn silhouette(m: &mut Mesh, [a, b, c, d]: [Vec3; 4], paint: Paint) {
        let first = m.vertices.len() as u32;
        let n = (c - a).cross(d - b).normalize_or(Vec3::NEG_Z);
        for (p, uv) in [(a, [0., 0.]), (c, [1., 1.]), (d, [0., 1.])] {
            m.vertices.push(Vertex::new(p, n, paint, uv));
        }
        m.indices.extend_from_slice(&[first, first + 1, first + 2]);
        if a != b {
            m.vertices.push(Vertex::new(b, n, paint, [1., 0.]));
            m.indices.extend_from_slice(&[first, first + 3, first + 1]);
        }
    }

    pub fn new(ship: &Ship, index: usize, phase: f32) -> Self {
        let spec = &ship.spec;
        let sail = &spec.sails[index];
        let state = &ship.sails[index];
        let p = sail.posed_corners(state.angle, state.set);
        let square = sail.kind == SailKind::Square;
        let normal =
            Quat::from_rotation_y(state.angle) * if square { Vec3::NEG_Z } else { Vec3::X };
        let drop = 0.5 * (p[0].y + p[1].y - p[2].y - p[3].y);
        let chord = (p[2] - p[3]).length();
        let foot = sail.corners[3].y / spec.masts[sail.mast].height;
        let span = if foot < 0.38 {
            0.50
        } else if foot < 0.66 {
            0.20
        } else {
            0.127
        };
        let clearance = spec.beam * (span * normal.x.abs() - 0.022) * state.set;
        let staysail = if square && foot < 0.38 {
            spec.sails
                .iter()
                .zip(&ship.sails)
                .filter(|(s, _)| {
                    s.kind == SailKind::Jib && s.mast == sail.mast && s.corners[0].y > p[0].y
                })
                .min_by(|(s, _), (t, _)| s.corners[0].y.total_cmp(&t.corners[0].y))
                .map(|(s, st)| {
                    let [head, _, clew, tack] = s.posed_corners(st.angle, st.set);
                    let slopes = [clew, tack].map(|end| (end - head) / (end.y - head.y).min(-0.1));
                    Stay {
                        head,
                        slopes,
                        beam: spec.beam,
                    }
                })
        } else {
            None
        };
        Self {
            corners: p,
            kind: sail.kind,
            normal,
            fill: state.billow,
            drop,
            chord,
            phase,
            clearance,
            staysail,
        }
    }

    /// The four corners stay fixed. Elliptical sections give volume, the
    /// roach clears the yard below and a small ripple travels down the sail.
    fn sample(&self, u: f32, v: f32, ripple: f32, wrinkle: f32) -> Vec3 {
        let [a, b, c, d] = self.corners;
        let q = 4. * u * (1. - u);
        let r = 4. * v * (1. - v);
        let high = a.lerp(b, u);
        let low = d.lerp(c, u);
        let mut p = high.lerp(low, v);
        let slack = 1. - self.fill.abs();
        let (draft, flutter) = match self.kind {
            SailKind::Square => {
                let round = (0.20 + 0.80 * q) * r + 0.37 * v * v * q;
                let span = self.drop.min(0.84 * self.chord);
                // The windward shrouds press against a sharply braced course.
                // The support widens toward its foot, biasing the belly to
                // one side without pulling the clews off their sheets.
                let clearance = if self.fill < 0. { 1. - 0.83 * q } else { 1. };
                p += (high.lerp(low, v) - a.lerp(d, v).lerp(b.lerp(c, v), 0.5)) * (-0.062 * r);
                p.y += self.drop * q * v * v * (0.102 + 0.014 * ripple);
                let free = self.fill * span * 0.233 * round * clearance;
                let side = (2. * u - 1.) * self.normal.x;
                let contact = self.clearance * q * (1. + 0.83 * side);
                let around = contact * (0.65 * v + 0.35 * v.sqrt()) + 0.50 * r * free.max(0.);
                let influence = (1.3 - 3.4 * (side - 0.185).powi(2)).clamp(0., 1.)
                    * (self.normal.x.abs() * 3.0).min(1.);
                (
                    free + influence * (around - free).max(0.),
                    span * (0.48 * r + v * v * q),
                )
            }
            SailKind::Gaff => {
                let span = self.chord.min(1.24 * self.drop);
                p.y += self.drop * 0.032 * q * v * v;
                let camber = q * (0.17 + 0.83 * q) * (1.10 - 0.25 * u) * r + 0.15 * u * u * r;
                (
                    span * (0.188 - 0.065 * self.normal.z.abs()) * self.fill * camber,
                    span * r * u,
                )
            }
            SailKind::Jib => {
                let span = self.chord * v;
                p.y += self.chord * 0.061 * q * v * v;
                let camber = q * (1.16 - 0.31 * u) * (0.74 + 0.36 * r) + 0.26 * u * u * r;
                (
                    span * 0.176 * self.fill * camber,
                    span * (u * r + q * v * v * 0.5),
                )
            }
        };
        let wave = (0.011 + 0.032 * slack) * ripple;
        let pleat = (0.008 + 0.007 * slack) * wrinkle;
        let free = draft + (wave + pleat) * flutter;
        let pressure = if let Some(stay) = &self.staysail {
            stay.bound(p, self.normal, free)
        } else {
            free
        };
        p + self.normal * pressure
    }

    pub fn draw(&self, m: &mut Mesh, lod: Lod, paint: Paint) {
        let triangle = self.kind == SailKind::Jib;
        let reef_band = if self.kind == SailKind::Square { 4 } else { 9 };
        let pendant = if triangle {
            0.
        } else {
            (self.drop - 3.36).clamp(0., 1.)
        };
        let (nx, ny): (u32, u32) = lod.pick((24, 12), (6, 5), (3, 2), (1, 1));
        let base = m.vertices.len() as u32;
        if lod == Lod::Close {
            m.canvas
                .push(Some((base as usize, [nx as usize + 1, ny as usize + 1])));
        }
        let row = nx + 1;
        let idx = |x, y| base + y * row + x;
        let point = |m: &Mesh, x, y| Vec3::from_array(m.vertices[idx(x, y) as usize].position);
        // The large travelling disturbance and fine creases at the seams
        // respond differently to pressure. Use a different phase per sail.
        let advect = if self.kind == SailKind::Square {
            2.8
        } else {
            7.3
        };
        for j in 0..=ny {
            let v = j as f32 / ny as f32;
            for i in 0..=nx {
                let u = i as f32 / nx as f32;
                let ripple = if lod <= Lod::Mid {
                    0.69 * (self.phase - advect * u - 7.9 * v).sin()
                        + 0.31 * (self.phase * 1.7 - 15.1 * u + 5.3 * v).sin()
                } else {
                    0.
                };
                let wrinkle = if lod == Lod::Close {
                    (35.2 * u + 3.9 * v + 0.78 * ripple).sin()
                        + 0.53 * (56.1 * u - 5.6 * v + 1.34 * ripple).sin()
                } else {
                    0.
                };
                let p = self.sample(u, v, ripple, wrinkle);
                let mut cloth = paint;
                if lod <= Lod::Mid {
                    let bolt = [1., 0.956, 1.046, 1.012, 0.973][(i * 12 / nx) as usize % 5];
                    let edge = if i == 0 || i == nx || j == 0 || j == ny {
                        0.86
                    } else {
                        1.
                    };
                    let patch = ((2. * u - 1.) * (2. * v - 1.)).powi(4);
                    let reef = if lod == Lod::Close && j == reef_band {
                        1. - 0.09 * pendant
                    } else {
                        1.
                    };
                    let light = bolt * edge * (1. + 0.028 * wrinkle) * reef;
                    cloth.rgb *= light * (Vec3::ONE - Vec3::new(0.09, 0.15, 0.22) * patch);
                }
                m.vertices.push(Vertex::new(p, self.normal, cloth, [u, v]));
                if i == 0 || j == 0 {
                    continue;
                }
                let k = idx(i - 1, j - 1);
                if !(triangle && j == 1) {
                    m.indices.extend_from_slice(&[k, k + 1, k + row + 1]);
                }
                m.indices.extend_from_slice(&[k, k + row + 1, k + row]);
            }
        }
        // Central differences make the sun travel smoothly over the cloth
        // during a tack. The yard, hull and furniture remain faceted.
        for j in 0..=ny {
            for i in 0..=nx {
                let jx = if triangle { j.max(1) } else { j };
                let x = point(m, (i + 1).min(nx), jx) - point(m, i.saturating_sub(1), jx);
                let y = point(m, i, (j + 1).min(ny)) - point(m, i, j.saturating_sub(1));
                let n = x.cross(y).normalize_or(self.normal);
                m.vertices[idx(i, j) as usize].normal = n.to_array();
            }
        }
        if lod != Lod::Close {
            return;
        }
        // Rope sewn around the exposed edges, plus short reefing pendants.
        let radius = (self.chord * 0.0017).clamp(0.014, 0.032);
        for j in 0..ny {
            for i in [0, nx] {
                m.line(point(m, i, j), point(m, i, j + 1), radius, HEMP);
            }
        }
        for i in 0..nx {
            m.line(point(m, i, ny), point(m, i + 1, ny), radius, HEMP);
        }
        if pendant <= 0. {
            return;
        }
        let length = self.drop.min(9.) * 0.043 * pendant;
        for i in (2..nx).step_by(2) {
            let p = point(m, i, reef_band);
            let n = Vec3::from_array(m.vertices[idx(i, reef_band) as usize].normal);
            for sign in [-1., 1.] {
                let fall =
                    Vec3::NEG_Y + n * sign * 0.48 + 0.17 * Vec3::X * (self.phase + i as f32).sin();
                m.line(p, p + length * fall, radius * 0.88, HEMP);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vessel::{HullClass, ShipSpec};

    #[test]
    fn trim_reef_and_flutter_preserve_all_fastening_points() {
        for class in HullClass::ALL {
            let mut ship = Ship::new(ShipSpec::new(class).into(), Vec3::ZERO, 0.);
            for (i, sail) in ship.spec.sails.iter().enumerate() {
                for set in [0.11, 0.47, 1.] {
                    for angle in [-sail.limit, 0., sail.limit] {
                        ship.sails[i].set = set;
                        ship.sails[i].angle = angle;
                        ship.sails[i].billow = -0.95;
                        let cloth = Canvas::new(&ship, i, 3.1);
                        let corners = sail.posed_corners(angle, set);
                        for ((u, v), expected) in [(0., 0.), (1., 0.), (1., 1.), (0., 1.)]
                            .into_iter()
                            .zip(corners)
                        {
                            let p = cloth.sample(u, v, 0.86, -0.51);
                            assert!(
                                p.abs_diff_eq(expected, 1e-5),
                                "{} {p} {expected}",
                                sail.name
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn reversing_pressure_moves_the_belly_through_the_neutral_plane() {
        let mut ship = Ship::new(ShipSpec::new(HullClass::Brig).into(), Vec3::ZERO, 0.);
        let spec = ship.spec.clone();
        for (i, sail) in spec.sails.iter().enumerate() {
            let normal = match sail.kind {
                SailKind::Square => Vec3::NEG_Z,
                SailKind::Gaff | SailKind::Jib => Vec3::X,
            };
            let [backed, flat, full] = [-1., 0., 1.].map(|pressure| {
                ship.sails[i].set = 1.;
                ship.sails[i].angle = 0.;
                ship.sails[i].billow = pressure;
                let cloth = Canvas::new(&ship, i, 0.);
                cloth.sample(0.5, 0.5, 0., 0.).dot(normal)
            });
            assert!(backed < flat - 0.08 && flat < full - 0.08, "{}", sail.name);
        }
    }
}
