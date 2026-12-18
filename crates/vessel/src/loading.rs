//! Point loads expressed in the same ship coordinates as the rig and hull.

use super::ShipSpec;
use glam::{Mat3, Vec3};

pub(super) const SEA_DENSITY: f32 = 1025.;

/// A fixed weight carried aboard at a point in hull space.
#[derive(Debug, Clone, Copy)]
pub struct PointLoad {
    pub mass: f32,
    pub position: Vec3,
}

/// Inertial properties compiled once at launch. The principal axes of a
/// loaded ship need not coincide with its keel or the unloaded hull axes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Inertia {
    pub mass: f32,
    pub center: Vec3,
    pub tensor: Mat3,
    pub inverse: Mat3,
}

impl ShipSpec {
    /// Add a point load in kilograms at a position relative to the design
    /// waterline. A negative Y coordinate puts ballast below the waterline.
    /// Apply loadout changes before constructing the [crate::Ship].
    pub fn with_load(mut self, mass: f32, position: Vec3) -> Self {
        self.loads.push(PointLoad { mass, position });
        self
    }

    /// Actual displacement in kilograms, including the chosen loadout.
    pub fn displacement(&self) -> f32 {
        self.mass + self.loads.iter().map(|item| item.mass).sum::<f32>()
    }

    /// Static change of sinkage neglecting trim and heel.
    pub fn loaded_draft(&self) -> f32 {
        self.draft + (self.displacement() - self.mass) / (SEA_DENSITY * self.waterplane())
    }

    pub(super) fn waterplane(&self) -> f32 {
        0.77 * self.length * self.beam
    }

    /// Centre of gravity relative to the design waterline midpoint.
    pub fn center_of_mass(&self) -> Vec3 {
        self.loads
            .iter()
            .map(|item| item.position * item.mass)
            .sum::<Vec3>()
            / self.displacement()
    }

    pub(super) fn compile_inertia(&self) -> Inertia {
        assert!(self.mass > 0. && self.mass.is_finite());
        let center = self.center_of_mass();
        let mass = self.displacement();
        assert!(mass.is_finite() && center.is_finite());
        // Hull radii of gyration include added rotational inertia from
        // entrained water. Shift all masses to the common centre of gravity.
        let mut tensor = Mat3::from_diagonal(
            self.mass
                * Vec3::new(
                    (0.268 * self.length).powi(2),
                    (0.251 * self.length).powi(2),
                    (0.346 * self.beam).powi(2),
                ),
        );
        let shift = |kg: f32, r: Vec3| {
            let outer = Mat3::from_cols(r * r.x, r * r.y, r * r.z);
            (Mat3::from_diagonal(Vec3::splat(r.length_squared())) - outer) * kg
        };
        tensor += shift(self.mass, center);
        for load in &self.loads {
            assert!(load.mass >= 0.);
            tensor += shift(load.mass, load.position - center);
        }
        Inertia {
            mass,
            center,
            tensor,
            inverse: tensor.inverse(),
        }
    }
}
