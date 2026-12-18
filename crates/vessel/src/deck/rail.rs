//! Exterior boundary. A narrow overtopping jet joins the depth-averaged
//! layer at the rail. The sea remains a reservoir, never a second grid.

use super::{DeckCell, Frame, G, LIFT_ENERGY, Ship, ShipSpec, WaterSample, flow::Change};
use glam::{Vec2, Vec3, Vec3Swizzles};

/// Exchange with the sea across a single section of bulwark. Coordinates
/// and velocities are relative to the ship. Rates are tick averages.
#[derive(Debug, Clone, Copy)]
pub struct DeckEdge {
    /// Stable index in this vessel's perimeter data, including dry segments.
    pub id: usize,
    /// Position on the rail or gunport sill in local metres.
    pub lip: Vec3,
    /// Unit normal to the hull outline, pointing outboard in XZ.
    pub outward: Vec2,
    /// Effective length of rail, in metres.
    pub width: f32,
    /// Incoming jet or outgoing layer velocity in XZ, in m/s.
    pub velocity: Vec2,
    /// Water boarding across this edge, in m³/s.
    pub inflow: f32,
    /// Water leaving across this edge including freeing ports, in m³/s.
    pub outflow: f32,
    /// Portion of outflow through low freeing ports, in m³/s.
    pub scupper: f32,
}

#[derive(Clone, Debug)]
pub(super) struct Edge {
    pub index: usize,
    // Cell face normal divided by grid spacing. The solid wall acts over
    // the whole face, while exchange uses the projected true arc length.
    wall: Vec2,
    normal: Vec2,
    length_per_area: f32,
    point: Vec3,
    height: f32,
    sill: f32,
    // One set of exterior states for all CFL substeps of a ship tick.
    pub head: f32,
    sea: f32,
    jet: Vec2,
    fall: f32,
    discharge: f32,
    foam: f32,
    exchange: Vec2,
    scupper: f32,
}

impl Edge {
    pub fn new(spec: &ShipSpec, index: usize, center: Vec3, axis: Vec2, spacing: Vec2) -> Self {
        let half_step = spacing.y * 0.5 / spec.length;
        let s = 0.5 + center.z / spec.length + axis.y * half_step;
        let end = s < half_step || s > 1. - half_step;
        let sign = center.x.signum();
        let slope =
            (spec.deck_half_width(s + half_step) - spec.deck_half_width(s - half_step)) / spacing.y;
        let (normal, x) = if end {
            (axis, center.x)
        } else {
            (
                Vec2::new(sign, -slope).normalize(),
                sign * spec.deck_half_width(s),
            )
        };
        let point = spec.deck_point(s, x);
        let height = spec.bulwark_height(s);
        let wall = axis / spacing;
        Self {
            index,
            wall,
            normal,
            length_per_area: normal.dot(wall).max(0.),
            point,
            height,
            sill: (point.y + height - center.y).max(0.),
            head: 0.,
            sea: 0.,
            jet: Vec2::ZERO,
            fall: 0.,
            discharge: 0.,
            foam: 0.,
            exchange: Vec2::ZERO,
            scupper: 0.,
        }
    }

    pub fn report(&self, id: usize, area: f32, dt: f32, velocity: Vec2) -> Option<DeckEdge> {
        if self.exchange == Vec2::ZERO {
            return None;
        }
        let scale = area / dt;
        Some(DeckEdge {
            id,
            lip: self.point + Vec3::Y * self.height,
            outward: self.normal,
            width: self.length_per_area * area,
            velocity: if self.exchange.x > self.exchange.y {
                self.jet
            } else {
                velocity
            },
            inflow: self.exchange.x * scale,
            outflow: self.exchange.y * scale,
            scupper: self.scupper * scale,
        })
    }

    pub fn sample(&mut self, ship: &Ship, up: f32, water: &mut dyn FnMut(Vec2) -> WaterSample) {
        self.exchange = Vec2::ZERO;
        self.scupper = 0.;
        self.head = 0.;
        self.sea = 0.;
        if up <= 0. {
            return;
        }
        let arm = ship.orientation * self.point;
        let at = ship.position + arm;
        let water = water(at.xz());
        let sea = water.height - at.y;
        self.sea = sea.max(0.);
        let spec = &ship.spec;
        let wet = ((sea + (spec.freeboard + spec.draft) * up) / spec.draft).clamp(0., 1.);
        let rel = water.velocity - ship.velocity - ship.angular_velocity.cross(arm);
        let flow = (ship.orientation.conjugate() * rel).xz();
        let entry = rel.dot(water.normal).max(0.);
        let oncoming = (-self.normal.dot(flow)).max(0.);
        // Only recover part of the impact head. A glancing flow along the
        // hull or a fast run on flat water cannot by itself launch a jet.
        let slam = entry * (0.65 * entry + 0.25 * oncoming);
        let bow = 0.4 * oncoming * oncoming * (entry / 3.).min(1.);
        let runup = wet * (slam + bow) / (2. * G);
        let excess = sea - up * self.height + runup;
        if excess <= 0. {
            return;
        }
        // The incoming sheet contracts under the rail jet. A deeply
        // immersed side belongs to the exterior sea. Do not capture the
        // entire water column above it as a moving load on the planks.
        let thickness = 0.36 * spec.freeboard;
        let catch = (up * 2.).min(1.);
        self.head = catch * excess / (1. + (excess / thickness).powi(2)).sqrt();
        let speed = (2. * G * excess).sqrt();
        self.discharge = 0.39 * speed;
        let tangent = flow - self.normal * self.normal.dot(flow);
        self.jet = 0.48 * tangent - self.normal * (0.77 * speed + 0.17 * oncoming);
        self.fall = (2. * G * (self.sill - self.sea).max(0.)).sqrt();
        self.foam = 0.25 + 0.75 * ((entry + speed + self.fall) / 9.).min(1.);
    }

    /// A deeply immersed rail has no fall onto the deck. Where the deck
    /// accelerates away from a jet, only the fraction whose landing energy
    /// can overcome that separation joins the carried layer.
    pub fn land(&mut self, frame: Frame) {
        if self.head == 0. {
            return;
        }
        let release = frame.apparent(self.point, 0., self.jet);
        let drop = 0.5 * self.fall * self.fall + LIFT_ENERGY;
        self.head *= drop / (drop + release.y.max(0.) * self.head);
    }

    /// Integrate the solid wall and the bidirectional weir flow. Returns
    /// incoming and outgoing volume divided by the owning cell's area.
    #[inline]
    pub fn apply(&mut self, old: DeckCell, change: &mut Change, gravity: f32, dt: f32) -> Vec2 {
        let h = old.depth;
        if h == 0. && self.head == 0. {
            return Vec2::ZERO;
        }
        let outlet = (h - self.sill).max(0.);
        let wall_speed = (old.velocity.dot(self.wall) / self.wall.length()).max(0.);
        let impact = (h - outlet) * wall_speed * (wall_speed + (gravity * h).sqrt());
        let push = self.wall * (dt * impact);
        change.compression += self.wall.length() * dt * wall_speed * (h - outlet) / h.max(1e-6);
        change.momentum -= push;
        change.reaction += push + self.wall * (dt * 0.5 * gravity * (h * h - outlet * outlet));
        let k = dt * self.length_per_area;
        if self.head > outlet {
            // Free fall from the crest contributes a normal impulse as
            // the jet lands. Its tangential momentum stays in the layer.
            let incoming = k * self.discharge * (self.head - outlet);
            change.depth += incoming;
            change.momentum += self.jet * incoming;
            change.foam += self.foam * incoming;
            change.down += self.fall * incoming;
            self.exchange.x += incoming;
            Vec2::new(incoming, 0.)
        } else {
            // Freeing ports at deck level represent a narrow fraction
            // of each side. Outside pressure backs them up when awash.
            let v = old.velocity.dot(self.normal).max(0.);
            let over = (outlet - self.head) * (0.39 * (2. * gravity * outlet).sqrt() + v);
            let drain = (h - self.sea).max(0.);
            let scupper = 0.13 * drain.min(0.13) * (2. * gravity * drain).sqrt();
            let available = (h + change.depth).max(0.);
            let outgoing = (k * (over + scupper)).min(available);
            if outgoing > 0. {
                // Remove each conserved quantity in the same proportion,
                // including at corners with two outgoing faces.
                let fraction = outgoing / available;
                change.momentum -= fraction * (old.velocity * h + change.momentum);
                change.foam -= fraction * (old.foam * h + change.foam);
                change.rise_flux -= fraction * (change.rise * h + change.rise_flux);
                change.depth -= outgoing;
                self.exchange.y += outgoing;
                self.scupper += outgoing * (scupper / (over + scupper));
            }
            Vec2::new(0., outgoing)
        }
    }
}
