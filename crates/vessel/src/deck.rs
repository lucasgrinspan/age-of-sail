//! Green water on the weather deck. Coordinates are fixed to the ship.

mod flow;
mod rail;

use super::{Loads, Ship, ShipSpec, WaterSample, loading::SEA_DENSITY};
use glam::{Mat3, Vec2, Vec3};
pub use rail::DeckEdge;
use rail::Edge;

const G: f32 = 9.81;
// Relative kinetic energy per unit mass to separate by a centimetre.
const LIFT_ENERGY: f32 = G * 0.01;

/// A cell average in the deck frame. Dry cells have zero velocity and foam.
#[derive(Clone, Copy, Debug, Default)]
pub struct DeckCell {
    /// Metres along the ship's +Y axis above the planking or obstacle.
    pub depth: f32,
    /// Relative velocity in m/s. Positive X is starboard, positive Z aft.
    pub velocity: Vec2,
    /// Aeration of this column, from 0 to 1.
    pub foam: f32,
}

/// Optional, ship-local shallow water grid. Cell (i,j) has index
/// `j * nx + i` and local centre `(i + 0.5 - nx/2, j + 0.5 - nz/2) * cell_size`.
#[derive(Clone, Debug)]
pub struct DeckWater {
    size: [usize; 2],
    spacing: Vec2,
    bed: Vec<f32>,
    cells: Vec<DeckCell>,
    // Precompute topology once, including the stepped hull perimeter.
    sites: Vec<(usize, Vec3)>,
    x_faces: Vec<usize>,
    z_faces: Vec<usize>,
    edges: Vec<Edge>,
    changes: Vec<flow::Change>,
    volume: f32,
    inflow: f32,
    outflow: f32,
    last_dt: f32,
}

impl Ship {
    /// Enable water shipping over the bulwarks for this vessel. Enabling
    /// again preserves the grid. Disabling discards water and frees the grid.
    pub fn set_deck_water(&mut self, enabled: bool) {
        if enabled {
            self.deck
                .get_or_insert_with(|| Box::new(DeckWater::new(&self.spec)));
        } else {
            self.deck = None;
        }
    }

    /// Water on deck, if simulated. Off by default.
    pub fn deck_water(&self) -> Option<&DeckWater> {
        self.deck.as_deref()
    }
}

impl DeckWater {
    fn new(spec: &ShipSpec) -> Self {
        let count = |extent: f32| 2 * (extent / 0.6).round().max(1.) as usize;
        let nx = count(spec.beam);
        let nz = count(spec.length);
        let spacing = Vec2::new(spec.beam / nx as f32, spec.length / nz as f32);
        let mut bed = vec![f32::NEG_INFINITY; nx * nz];
        let mut sites = Vec::new();
        for j in 0..nz {
            let station = (j as f32 + 0.5) / nz as f32;
            let width = spec.deck_half_width(station);
            for i in 0..nx {
                let x = (i as f32 + 0.5 - 0.5 * nx as f32) * spacing.x;
                if x.abs() <= width {
                    let mut point = spec.deck_point(station, x);
                    point.y += spec.deck_obstacle_height(station, x);
                    bed[j * nx + i] = point.y;
                    sites.push((j * nx + i, point));
                }
            }
        }
        let mut edges = Vec::new();
        let mut x_faces = Vec::new();
        let mut z_faces = Vec::new();
        for &(i, point) in &sites {
            let inside = |j: usize| bed.get(j).is_some_and(|h| h.is_finite());
            let mut edge = |axis| edges.push(Edge::new(spec, i, point, axis, spacing));
            if i % nx == 0 || !inside(i - 1) {
                edge(Vec2::NEG_X);
            }
            if i % nx == nx - 1 || !inside(i + 1) {
                edge(Vec2::X);
            } else {
                x_faces.push(i);
            }
            if i < nx || !inside(i - nx) {
                edge(Vec2::NEG_Y);
            }
            if !inside(i + nx) {
                edge(Vec2::Y);
            } else {
                z_faces.push(i);
            }
        }
        Self {
            size: [nx, nz],
            spacing,
            bed,
            cells: vec![DeckCell::default(); nx * nz],
            sites,
            x_faces,
            z_faces,
            edges,
            changes: vec![flow::Change::default(); nx * nz],
            volume: 0.,
            inflow: 0.,
            outflow: 0.,
            last_dt: 1.,
        }
    }

    /// Transverse and longitudinal cell counts, respectively.
    pub fn size(&self) -> [usize; 2] {
        self.size
    }

    /// Cell width and length in metres.
    pub fn cell_size(&self) -> Vec2 {
        self.spacing
    }

    /// Row-major, port to starboard within each row, bow to stern.
    pub fn cells(&self) -> &[DeckCell] {
        &self.cells
    }

    /// Local Y of planking or the top of an obstacle. None outside the deck.
    pub fn bed(&self, index: usize) -> Option<f32> {
        self.bed.get(index).copied().filter(|y| y.is_finite())
    }

    /// Water carried aboard in m³.
    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// Volume shipped over the rail in the last tick, in m³/s.
    pub fn inflow(&self) -> f32 {
        self.inflow
    }

    /// Volume lost in the last tick, in m³/s. Includes detached spray
    /// and the final thin film as well as water leaving through the rail.
    pub fn outflow(&self) -> f32 {
        self.outflow
    }

    /// Active rail segments in the last tick. Each has a stable ID for
    /// attaching spray or a sheet of water to the hull between frames.
    pub fn edges(&self) -> impl Iterator<Item = DeckEdge> + '_ {
        let area = self.spacing.x * self.spacing.y;
        self.edges.iter().enumerate().filter_map(move |(id, edge)| {
            edge.report(id, area, self.last_dt, self.cells[edge.index].velocity)
        })
    }

    pub(super) fn step(
        &mut self,
        ship: &Ship,
        dt: f32,
        water: &mut dyn FnMut(Vec2) -> WaterSample,
        loads: &mut Loads,
    ) {
        self.inflow = 0.;
        self.outflow = 0.;
        self.last_dt = dt;
        let up = (ship.orientation * Vec3::Y).y;
        let mut active = self.volume > 0.;
        for edge in &mut self.edges {
            edge.sample(ship, up, water);
            active |= edge.head > 0.;
        }
        if !active {
            return;
        }
        let frame = self.frame(ship, loads);
        let impulse = self.evolve(dt, frame);
        let scale = SEA_DENSITY * self.spacing.x * self.spacing.y / dt;
        loads.force += ship.orientation * (scale * impulse.force);
        loads.torque += ship.orientation * (scale * impulse.torque);
    }

    fn frame(&self, ship: &Ship, loads: &Loads) -> Frame {
        let inv = ship.orientation.conjugate();
        let omega = inv * ship.angular_velocity;
        let body = ship.inertia;
        let force = inv * loads.force;
        let torque = inv * loads.torque - body.center.cross(force);
        let mut alpha = body.inverse * (torque - omega.cross(body.tensor * omega));
        let mut gravity = inv * (-G * Vec3::Y) - force / body.mass;

        // Implicitly couple normal acceleration to the carried mass. For
        // every column, D = (1, -z, x) maps heave, pitch and roll acceleration
        // to acceleration at that column. Its normal reaction in turn changes
        // heave, pitch and roll. Solve the three simultaneous equations once
        // per ship tick, even when sloshing heavily to one side.
        if self.volume > 0. {
            let mut added = Mat3::ZERO;
            let mut bias = Vec3::ZERO;
            let rho_area = SEA_DENSITY * self.spacing.x * self.spacing.y;
            for &(i, point) in &self.sites {
                let cell = self.cells[i];
                if cell.depth == 0. {
                    continue;
                }
                let r = point + Vec3::Y * (0.5 * cell.depth) - body.center;
                let d = Vec3::new(1., -r.z, r.x);
                let md = (rho_area * cell.depth) * d;
                added += Mat3::from_cols(md, md * d.y, md * d.z);
                bias += md * rotating(omega, r, cell.velocity).y;
            }
            let inv_mass = Mat3::from_cols(
                Vec3::X / body.mass,
                Vec3::new(0., body.inverse.x_axis.x, body.inverse.x_axis.z),
                Vec3::new(0., body.inverse.z_axis.x, body.inverse.z_axis.z),
            );
            let rhs = Vec3::new(-gravity.y, alpha.x, alpha.z) - inv_mass * bias;
            let accel = (Mat3::IDENTITY + inv_mass * added).inverse() * rhs;
            gravity.y = -accel.x;
            alpha.x = accel.y;
            alpha.z = accel.z;
        }
        Frame {
            gravity,
            alpha,
            omega,
            center: body.center,
            up: (ship.orientation * Vec3::Y).y,
        }
    }
}

#[derive(Clone, Copy)]
struct Frame {
    gravity: Vec3,
    alpha: Vec3,
    omega: Vec3,
    center: Vec3,
    up: f32,
}

impl Frame {
    /// Gravity less translational, Euler, centripetal and Coriolis terms.
    #[inline]
    fn apparent(self, point: Vec3, depth: f32, velocity: Vec2) -> Vec3 {
        let r = point + Vec3::Y * (0.5 * depth) - self.center;
        self.gravity - self.alpha.cross(r) - rotating(self.omega, r, velocity)
    }
}

#[inline]
fn rotating(omega: Vec3, r: Vec3, u: Vec2) -> Vec3 {
    omega.cross(omega.cross(r) + 2. * Vec3::new(u.x, 0., u.y))
}

#[cfg(test)]
mod tests;
