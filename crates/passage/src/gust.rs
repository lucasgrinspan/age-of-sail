//! Per-panel forcing. Probe at the beginning of the tick, before moving any
//! yards. The same samples drive the crew's trim and the air loads.
//! Inter-ship deflections and the regional gust field are independent.
use crate::{Ocean, Ship};
use glam::{Vec2, Vec3Swizzles};

/// Wind in world XZ at reference height (10 m), in m/s. Reuse the buffer
/// across ticks. The hull gets the value at midships. Each sail gets its
/// own local wind before the vessel solver handles height and motion.
#[derive(Clone, Debug, Default)]
pub struct RigWind {
    pub midships: Vec2,
    /// Per-sail differences from [Self::midships] for [Ship::step_with_wind].
    pub offsets: Vec<Vec2>,
}

impl RigWind {
    /// Sample the ambient atmosphere, including travelling gusts but no other
    /// ships. Works with bare poles and arbitrary substituted sail plans.
    pub fn sample(&mut self, ocean: &Ocean, ship: &Ship) {
        self.midships = ocean.weather(ship.position.xz()).wind;
        self.offsets.resize(ship.sails.len(), Vec2::ZERO);
        for (i, offset) in self.offsets.iter_mut().enumerate() {
            let center = ship.sail_center(i).unwrap();
            *offset = ocean.weather(center.xz()).wind - self.midships;
        }
    }

    /// Total wind at the centre of effort before vertical shear.
    pub fn at(&self, sail: usize) -> Option<Vec2> {
        Some(self.midships + *self.offsets.get(sail)?)
    }

    pub(super) fn disturb(&mut self, (mean, residuals): (Vec2, &[Vec2])) {
        self.midships += mean;
        for (wind, change) in self.offsets.iter_mut().zip(residuals) {
            *wind += *change;
        }
    }
}
