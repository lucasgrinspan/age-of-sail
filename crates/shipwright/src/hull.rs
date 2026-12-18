//! Loft the hull from half-breadths. Stations run bow (0) to fashion piece
//! (1). Vertical ordinates run from keel (-1) to waterline (0) to deck (1).
//! The same lines locate the gunports, chain plates, furniture and helmsman.

use crate::{Lod, Mesh, paint::*};
use glam::{Vec3, vec3};
use vessel::{HullClass, ShipSpec, lines::Gunports};

pub(super) struct Lines<'a> {
    pub spec: &'a ShipSpec,
    pub colors: Livery,
    /// Height above the deck of the main timber rail.
    pub rail: f32,
}

const WATER_EDGE: f32 = 0.035;

/// Continuous coordinates on the actual triangles of a close hull.
/// Ignores attached trim and bridges the gunports, suitable for finding
/// contact with a wave even when the ship heels or the stem lifts clear.
pub struct Shell {
    stations: Vec<f32>,
    levels: Vec<f32>,
    offsets: Vec<Vec3>,
}

impl Shell {
    pub fn new(spec: &ShipSpec) -> Self {
        let lines = Lines::new(spec);
        let ports = spec.gunports();
        let stations = lines.stations(Lod::Close, ports);
        let levels: Vec<_> = std::iter::once(-1.)
            .chain(lines.strakes(Lod::Close, ports).into_iter().map(|(h, _)| h))
            .collect();
        let mut offsets = Vec::with_capacity(stations.len() * levels.len());
        for &s in &stations {
            offsets.extend(levels.iter().map(|&h| lines.side(s, h)));
        }
        Self {
            stations,
            levels,
            offsets,
        }
    }

    /// Side in local metres. Negate X for port. Station runs 0 at the
    /// stem to 1 at the stern. Ordinate is -1 at the keel, 0 at the
    /// moulded waterline and 1 at the weather deck.
    pub fn starboard(&self, station: f32, ordinate: f32) -> Vec3 {
        let span = |a: &[f32], p: f32| {
            let i = a.partition_point(|&v| v < p).clamp(1, a.len() - 1) - 1;
            (i, ((p - a[i]) / (a[i + 1] - a[i])).clamp(0., 1.))
        };
        let (i, s) = span(&self.stations, station);
        let (j, h) = span(&self.levels, ordinate);
        let stride = self.levels.len();
        let a = &self.offsets[i * stride + j..];
        // The quad is split from low/forward to high/aft.
        a[0] * (1. - s.max(h))
            + a[stride + 1] * s.min(h)
            + if h > s {
                a[1] * (h - s)
            } else {
                a[stride] * (s - h)
            }
    }
}

impl<'a> Lines<'a> {
    pub fn new(spec: &'a ShipSpec) -> Self {
        Self {
            spec,
            colors: Livery::for_class(spec.class),
            rail: spec.rail_height(),
        }
    }

    pub fn eye(&self) -> Vec3 {
        let (station, x, height) = match self.spec.class {
            HullClass::Cutter => (0.937, 0.119, 1.62),
            HullClass::Brig => (0.951, 0.217, 1.59),
            HullClass::Frigate => (0.955, 0.217, 1.56),
        };
        self.deck(station, self.spec.beam * x) + Vec3::Y * height
    }

    pub fn sheer(&self, s: f32) -> f32 {
        self.spec.deck_sheer(s)
    }

    pub fn half_width(&self, s: f32) -> f32 {
        self.spec.deck_half_width(s)
    }

    pub fn side(&self, s: f32, h: f32) -> Vec3 {
        self.spec.starboard(s, h)
    }

    /// Deck position with the crown of the transverse camber included.
    pub fn deck(&self, s: f32, x: f32) -> Vec3 {
        self.spec.deck_point(s, x)
    }

    pub fn rail_at(&self, s: f32, sign: f32) -> Vec3 {
        self.deck(s, sign * self.half_width(s)) + Vec3::Y * self.rail
    }

    fn wale(&self) -> f32 {
        if self.spec.class == HullClass::Frigate {
            0.368
        } else {
            0.48
        }
    }

    /// Points on the flat counter below the stern galleries, following
    /// the actual lofted face between strakes rather than a smooth curve.
    pub fn counter(&self, height: f32, side: f32) -> Vec3 {
        let a = self.side(1., WATER_EDGE);
        let b = self.side(1., self.wale());
        let p = a.lerp(b, (height - WATER_EDGE) / (self.wale() - WATER_EDGE));
        p.with_x(side * p.x)
    }

    fn stations(&self, lod: Lod, ports: Gunports) -> Vec<f32> {
        let count = lod.pick(30, 17, 10, 5);
        let mut out: Vec<_> = (0..=count).map(|i| i as f32 / count as f32).collect();
        if lod <= Lod::Mid {
            for c in ports.centers() {
                let left = c - ports.half_width;
                let right = c + ports.half_width;
                out.retain(|&s| s < left - 0.003 || s > right + 0.003);
                out.extend([left, right]);
            }
            out.sort_unstable_by(f32::total_cmp);
        }
        out
    }

    fn strakes(&self, lod: Lod, ports: Gunports) -> Vec<(f32, Paint)> {
        let rail = 1. + self.rail / self.spec.freeboard;
        let p = self.colors;
        if lod == Lod::Horizon {
            return vec![(0.13, WALE), (0.94, p.stripe), (rail, p.hull)];
        }
        let mut bands = match lod {
            Lod::Far => vec![(0.01, WET_COPPER)],
            Lod::Mid => vec![(-0.58, WET_COPPER), (0.03, COPPER)],
            _ => vec![
                (-0.95, WET_COPPER.shade(0.7)),
                (-0.78, WET_COPPER),
                (-0.51, COPPER.shade(0.68)),
                (-0.24, COPPER.shade(0.81)),
                (WATER_EDGE, COPPER),
            ],
        };
        bands.push((self.wale(), WALE));
        if self.spec.class == HullClass::Frigate {
            if lod <= Lod::Mid {
                bands.extend([(ports.low, p.stripe.shade(0.9)), (ports.high, p.stripe)]);
            }
            bands.extend([(0.795, p.stripe), (1., WALE), (rail, p.hull)]);
        } else {
            bands.push((0.78, p.hull));
            if lod <= Lod::Mid {
                bands.extend([
                    (1., p.stripe),
                    (ports.low, p.stripe),
                    (ports.high, p.stripe),
                ]);
            }
            bands.extend([(rail - 0.04, p.stripe), (rail, p.hull)]);
        }
        bands
    }

    pub fn build(&self, m: &mut Mesh, lod: Lod) {
        let ports = self.spec.gunports();
        let stations = self.stations(lod, ports);
        let bands = self.strakes(lod, ports);
        let bottom = lod.pick(-1., -1., -0.78, -0.6);
        let lip = self.spec.beam * 0.018;

        for pair in stations.windows(2) {
            let (s, t) = (pair[0], pair[1]);
            let gun = ports.inside(0.5 * (s + t));
            let mut a = self.side(s, bottom);
            let mut b = self.side(t, bottom);
            if lod <= Lod::Mid {
                m.quad(mirror(a), a, b, mirror(b), TAR);
            }
            let mut lower = bottom;
            for &(upper, paint) in &bands {
                let (c, d) = (self.side(t, upper), self.side(s, upper));
                let open = gun && lower == ports.low && lod <= Lod::Mid;
                if !open {
                    m.quad(a, d, c, b, paint);
                    m.quad(mirror(b), mirror(c), mirror(d), mirror(a), paint);
                }
                // The inside of the bulwarks, visible from a deck camera.
                if lower >= 1. && lod <= Lod::Mid && !open {
                    let inset = Vec3::X * lip.min(a.x.min(b.x) * 0.9);
                    m.quad(a - inset, b - inset, c - inset, d - inset, OXIDE);
                    m.quad(
                        mirror(d - inset),
                        mirror(c - inset),
                        mirror(b - inset),
                        mirror(a - inset),
                        OXIDE,
                    );
                }
                (a, b, lower) = (d, c, upper);
            }
            self.deck_span(m, lod, s, t);
            if lod <= Lod::Mid {
                let inset = Vec3::X * lip.min(a.x.min(b.x) * 0.9);
                m.quad(a, b, b - inset, a - inset, PINE);
                m.quad(
                    mirror(a - inset),
                    mirror(b - inset),
                    mirror(b),
                    mirror(a),
                    PINE,
                );
            }
        }
        // Close the stem and the square, overhanging transom.
        for s in [0., 1.] {
            let mut a = self.side(s, bottom);
            for &(h, paint) in &bands {
                let b = self.side(s, h);
                let paint = if h > 0.35 { self.colors.hull } else { paint };
                if s > 0.5 {
                    m.quad(mirror(a), a, b, mirror(b), paint);
                } else {
                    m.quad(a, mirror(a), mirror(b), b, paint);
                }
                a = b;
            }
        }
        if lod <= Lod::Mid {
            self.rubbing_strakes(m, lod);
            self.battery(m, lod, ports);
        } else if lod == Lod::Far {
            // Preserve the distinctive rhythm of the battery from a distance.
            for s in ports.centers() {
                let point = |u: f32, h: f32| self.side(u, h) + Vec3::X * (self.spec.beam * 0.008);
                let (left, right) = (s - ports.half_width, s + ports.half_width);
                let (a, b) = (point(left, ports.low), point(left, ports.high));
                let (c, d) = (point(right, ports.high), point(right, ports.low));
                m.quad(a, b, c, d, INK);
                m.quad(mirror(a), mirror(b), mirror(c), mirror(d), INK);
            }
        }
    }

    fn deck_span(&self, m: &mut Mesh, lod: Lod, s: f32, t: f32) {
        let lanes = lod.pick(8, 2, 1, 1);
        for i in 0..lanes {
            let x = (2 * i) as f32 / lanes as f32 - 1.;
            let y = (2 * i + 2) as f32 / lanes as f32 - 1.;
            let at = |s: f32, u: f32| self.deck(s, self.half_width(s) * u);
            let f = if lod == Lod::Close {
                [0.62, 0.93, 1., 0.96, 1.02, 0.98, 0.93, 0.62][i]
            } else {
                1.
            };
            m.quad(at(s, x), at(t, x), at(t, y), at(s, y), DECK.shade(f));
        }
    }

    fn rubbing_strakes(&self, m: &mut Mesh, lod: Lod) {
        let n = lod.pick(29, 16, 0, 0);
        let w = self.spec.beam * 0.017;
        let is_frigate = self.spec.class == HullClass::Frigate;
        for (h, scale, paint) in [
            (if is_frigate { 0.355 } else { 0.47 }, 1.18, TAR),
            (if is_frigate { 0.806 } else { 0.78 }, 0.59, GILT),
            (1. + self.rail / self.spec.freeboard, 0.92, PINE),
        ] {
            if lod == Lod::Mid && scale != 0.92 {
                continue;
            }
            for i in 0..n {
                let at = |i: u32| self.side(i as f32 / n as f32, h);
                let (mut a, mut b) = (at(i), at(i + 1));
                // Let individual strakes overlap at the mitres.
                let d = (b - a).normalize() * 0.14 * w;
                a -= d;
                b += d;
                let x = Vec3::X * w * 0.22;
                m.beam(a + x, b + x, w * 1.32 * scale, w * scale, paint);
                m.beam(
                    mirror(a + x),
                    mirror(b + x),
                    w * 1.32 * scale,
                    w * scale,
                    paint,
                );
            }
        }
    }

    fn battery(&self, m: &mut Mesh, lod: Lod, ports: Gunports) {
        for sign in [-1., 1.] {
            let outward = sign * Vec3::X;
            for s in ports.centers() {
                let hull = |s: f32, h: f32| {
                    let p = self.side(s, h);
                    vec3(sign * p.x, p.y, p.z)
                };
                let corners = [
                    hull(s - ports.half_width, ports.low),
                    hull(s - ports.half_width, ports.high),
                    hull(s + ports.half_width, ports.high),
                    hull(s + ports.half_width, ports.low),
                ];
                let [a, b, c, d] = corners;
                let breadth = (a - d).length();
                let inset = outward * (breadth * 0.26);
                if self.spec.class == HullClass::Frigate || lod == Lod::Mid {
                    m.quad(a - inset, b - inset, c - inset, d - inset, INK.shade(0.4));
                }
                for i in 0..4 {
                    let p = corners[i];
                    let q = corners[(i + 1) % 4];
                    m.quad(p, q, q - inset, p - inset, WALNUT);
                }
                if lod == Lod::Mid {
                    continue;
                }
                m.beam(a, d, 0.085 * breadth, 0.081 * breadth, WALNUT);
                m.beam(b, c, 0.095 * breadth, 0.076 * breadth, self.colors.hull);
                let center = 0.25 * (a + b + c + d);
                let tip = center + outward * (0.63 * breadth) + Vec3::Y * (0.03 * breadth);
                let butt = center - outward * (1.26 * breadth);
                let r = breadth * 0.142;
                m.spar(butt, tip, r * 1.52, r, 8, IRON);
                m.spar(tip - outward * r * 0.52, tip, r * 1.08, r * 1.22, 8, HOOP);
                m.disc(tip, outward, r * 1.23, 8, IRON);
                m.disc(
                    tip + outward * r * 0.02,
                    outward,
                    r * 0.78,
                    8,
                    INK.shade(0.18),
                );
                if self.spec.class == HullClass::Frigate {
                    // Open, red-lined lids over the covered battery.
                    let arm = outward * (0.18 * breadth) + Vec3::Y * (0.14 * breadth);
                    m.slab(
                        (b + c) * 0.5 + arm,
                        0.51 * (c - b),
                        arm,
                        (outward * 0.14 - Vec3::Y * 0.18) * (0.08 * breadth),
                        OXIDE,
                    );
                } else {
                    self.carriage(m, s, center, butt, outward, breadth);
                }
            }
        }
    }

    /// Open battery on the weather deck. A breeching rope runs around the
    /// cascabel, through the carriage and back to the ringbolts at the port.
    fn carriage(&self, m: &mut Mesh, station: f32, c: Vec3, butt: Vec3, out: Vec3, b: f32) {
        let up = Vec3::Y;
        let r = b * 0.142;
        let cascabel = butt - out * r * 0.91;
        m.disc(butt, -out, r * 1.52, 8, IRON);
        m.spar(butt, cascabel, r * 1.42, r * 0.37, 8, IRON);
        m.rod(
            cascabel - out * r * 0.4,
            cascabel + out * r * 0.25,
            r * 0.51,
            HOOP,
        );
        m.disc(cascabel - out * r * 0.4, -out, r * 0.51, 5, IRON);
        for (t, x) in [(0.07, 1.61), (0.32, 1.47), (0.68, 1.34)] {
            let p = butt.lerp(c, t);
            m.spar(p, p + out * r * 0.241, x * r, x * r, 8, HOOP);
        }
        let deck = self.deck(station, butt.x).y;
        let axle = c.with_y(deck + b * 0.116);
        let bed = axle - out * b * 0.72 + up * b * 0.136;
        m.block(bed, vec3(1.06, 0.126, 0.51) * b, WALNUT);
        for sign in [-1., 1.] {
            let lateral = Vec3::Z * sign;
            let base = bed + lateral * b * 0.248;
            m.block(base, vec3(1.11, 0.28, 0.11) * b, OXIDE);
            m.block(
                base + up * b * 0.163 + out * b * 0.14,
                vec3(0.78, 0.104, 0.108) * b,
                OXIDE,
            );
            let cradle = base + up * b * 0.261 + out * b * 0.213;
            m.block(cradle, vec3(0.56, 0.094, 0.11) * b, OXIDE);
            let trunnion = cradle + lateral * 0.081 * b;
            m.rod(trunnion - lateral * 0.19 * b, trunnion, b * 0.084, IRON);
            m.disc(trunnion, lateral, b * 0.084, 5, HOOP);
            for x in [0.315, 1.139] {
                let p = axle - out * x * b + lateral * 0.302 * b;
                let q = p + lateral * 0.136 * b;
                m.spar(p, q, b * 0.121, b * 0.121, 8, WALNUT);
                m.disc(q, lateral, b * 0.12, 8, TAR);
                m.disc(q + lateral * 0.005, lateral, b * 0.051, 6, BRASS);
            }
            let ring = c - out * 0.22 * b + lateral * 0.61 * b;
            let slack = base + lateral * 0.18 * b;
            m.rod(cascabel, slack, b * 0.037, HEMP);
            m.rod(slack, ring, b * 0.037, HEMP);
            m.rod(ring, ring + out * b * 0.25, b * 0.047, IRON);
        }
    }
}

pub(super) fn mirror(p: Vec3) -> Vec3 {
    vec3(-p.x, p.y, p.z)
}
