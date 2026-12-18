//! Four Gaussian pressure components shared by the hull-scale solver and
//! the visible ship waves. Positive pressure is a depression in metres.

use crate::{Ocean, Ship};
use glam::{Quat, Vec2, Vec3, Vec3Swizzles, Vec4};

/// A waterline stamp at a specified pose. Rendering can supply an interpolated
/// pose while the headless simulation uses fixed-tick positions directly.
#[derive(Clone, Copy, Debug)]
pub struct Footprint {
    /// Local XZ metres.
    pub center: Vec2,
    pub forward: Vec2,
    pub length: f32,
    pub beam: f32,
    /// Signed speed through the water, m/s.
    pub speed: f32,
    /// Speed of bow impact, m/s.
    pub impact: f32,
    /// Relative immersion at the bow, stern, port and starboard quarters.
    pub wet: Vec4,
}

impl Footprint {
    /// Include the effects of pitching out of the water and heeling. Use
    /// ambient waves for the immersion probes, with no recursive wake lookup.
    pub fn new(ship: &Ship, position: Vec3, orientation: Quat, ocean: &Ocean) -> Self {
        let mut stamp = Self::uniform(ship, position, orientation);
        let immersion = |arm: Vec3, fraction: f32| {
            let p = position + orientation * arm;
            let depth = ocean.sample(p.xz()).height - p.y;
            (1. + depth / (ship.spec.draft * fraction)).clamp(0., 1.38)
        };
        stamp.wet = Vec4::new(
            immersion(-Vec3::Z * (stamp.length * 0.435), 0.68),
            immersion(Vec3::Z * (stamp.length * 0.416), 0.79),
            immersion(-Vec3::X * (stamp.beam * 0.40), 0.84),
            immersion(Vec3::X * (stamp.beam * 0.40), 0.84),
        );
        stamp
    }

    /// Uniform immersion for distant foam tracks. No water queries.
    pub fn uniform(ship: &Ship, position: Vec3, orientation: Quat) -> Self {
        Self {
            center: position.xz(),
            forward: (orientation * Vec3::NEG_Z).xz().normalize_or(Vec2::NEG_Y),
            length: ship.spec.length,
            beam: ship.spec.beam,
            speed: ship.log_speed(),
            impact: ship.bow_impact,
            wet: Vec4::ONE,
        }
    }

    /// Centre and heading, hull dimensions and speeds, then immersion.
    pub fn packed(self) -> [Vec4; 3] {
        [
            Vec4::new(self.center.x, self.center.y, self.forward.x, self.forward.y),
            Vec4::new(self.length, self.beam, self.speed, self.impact),
            self.wet,
        ]
    }

    /// Pressure head at a local XZ point. This is the continuous source
    /// before propagation, useful for comparing GPU and CPU projections.
    pub fn pressure_at(self, point: Vec2) -> f32 {
        let delta = point - self.center;
        let u = 0.5 - delta.dot(self.forward) / self.length;
        let v = self.forward.perp_dot(delta) / self.beam;
        if !(-0.32..=1.65).contains(&u) || v.abs() > 1.9 {
            return 0.;
        }
        let node = Node::new(self.length, self.beam, u, v);
        node.pressure(self.scale(), self.wet)
    }

    fn scale(self) -> Vec4 {
        let speed = self.speed.abs();
        let slam = (self.impact * 0.19).clamp(0., 1.);
        let activity = ramp(0.14, 3.2, speed) * (0.33 + 0.67 * ramp(0.6, 9., speed));
        let bulk = (activity + 0.29 * slam).min(1.1);
        let tip = (0.104 + 0.046 * slam) * ramp(0.37, 2.3, speed);
        Vec4::new(bulk, bulk * slam, tip, 0.)
    }
}

pub(super) fn ramp(lo: f32, hi: f32, value: f32) -> f32 {
    let t = ((value - lo) / (hi - lo)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// One quadrature point in the frame of the moving hull. Separate the
// time-invariant shape from instantaneous speed, impact and immersion.
struct Node {
    local: Vec2,
    basis: Vec4,
    wet: Vec4,
}

impl Node {
    fn new(length: f32, beam: f32, u: f32, v: f32) -> Self {
        // u is the fractional distance aft of the cutwater, v is lateral
        // distance in beams. These also define the renderer pressure stamp.
        let hull = (-((u - 0.47) * 2.93).powi(2) - (v * 2.25).powi(2)).exp();
        let entry = (-((u - 0.085) * 9.3).powi(2) - (v * 4.3).powi(2)).exp();
        let exit = (-((u - 0.88) * 7.3).powi(2) - (v * 2.92).powi(2)).exp();
        let tip = (u - 0.021) * length / (0.025 * length).max(0.39);
        let tip = (-tip * tip - (v * 8.).powi(2)).exp();
        let basis = beam
            * Vec4::new(
                hull * 0.055 + entry * 0.068 + exit * 0.034,
                entry * 0.036,
                tip,
                0.,
            );
        let side = Vec4::Z.lerp(Vec4::W, ramp(-0.31, 0.31, v));
        let wet = Vec4::X
            .lerp(side, ramp(0.04, 0.45, u))
            .lerp(Vec4::Y, ramp(0.58, 0.96, u));
        Self {
            local: Vec2::new((0.5 - u) * length, v * beam),
            basis,
            wet,
        }
    }

    #[inline]
    fn pressure(&self, scale: Vec4, wet: Vec4) -> f32 {
        self.basis.dot(scale) * self.wet.dot(wet)
    }
}

pub(super) struct Profile {
    pub(super) length: f32,
    pub(super) beam: f32,
    nodes: Vec<Node>,
}

impl Profile {
    pub(super) fn new(length: f32, beam: f32) -> Self {
        const NX: usize = 48;
        const NZ: usize = 20;
        let area = length * beam * 1.56 * 2.2 / (NX * NZ) as f32;
        let mut nodes = Vec::with_capacity(NX * NZ);
        for z in 0..NZ {
            let v = (z as f32 + 0.5) / NZ as f32 * 2.2 - 1.1;
            for x in 0..NX {
                let u = (x as f32 + 0.5) / NX as f32 * 1.56 - 0.28;
                let mut node = Node::new(length, beam, u, v);
                node.basis *= area;
                if node.basis.max_element() > 0.00005 {
                    nodes.push(node);
                }
            }
        }
        Self {
            length,
            beam,
            nodes,
        }
    }

    /// Conservative cubic B-spline deposition. Point sampling would make
    /// the narrow bow pulse disappear between cells. The spectral solver
    /// divides out the assignment window inside the resolved wave band.
    pub(super) fn deposit(
        &self,
        stamp: Footprint,
        offset: Vec2,
        scale: f32,
        n: usize,
        grid: &mut [f32],
    ) {
        let coeff = stamp.scale() * (scale * scale);
        let base = offset * scale + Vec2::splat(n as f32 * 0.5);
        let forward = stamp.forward * scale;
        for node in &self.nodes {
            let force = node.pressure(coeff, stamp.wet);
            let p = base + forward * node.local.x + forward.perp() * node.local.y;
            let cell = p.floor();
            let t = p - cell;
            let x = cell.x as usize;
            let z = cell.y as usize;
            if x < 1 || z < 1 || x >= n - 2 || z >= n - 2 {
                continue;
            }
            let wx = weights(t.x);
            for (j, wz) in weights(t.y).into_iter().enumerate() {
                let start = (z - 1 + j) * n + x - 1;
                let row = &mut grid[start..start + 4];
                let amount = wz * force;
                for i in 0..4 {
                    row[i] += amount * wx[i];
                }
            }
        }
    }
}

fn weights(t: f32) -> [f32; 4] {
    [
        (1. - t).powi(3) / 6.,
        (4. - 6. * t * t + 3. * t.powi(3)) / 6.,
        (1. + 3. * t + 3. * t * t - 3. * t.powi(3)) / 6.,
        t.powi(3) / 6.,
    ]
}
