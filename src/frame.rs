//! Render time between fixed ticks. Predict at most one tick from current
//! velocities. The hull, onboard cameras, wave phases, local pressure grid
//! and airborne spray all use this same instant. No prediction is ever
//! written back into the simulation.
use glam::{DVec2, Mat4, Quat, Vec3};
use passage::{STEP, Ship, Simulation};

#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub(crate) sim: &'a Simulation,
    pub(crate) offset: f32,
    pub(crate) time: f64,
    pub(crate) water: DVec2,
    pub(crate) air: DVec2,
}

#[derive(Clone, Copy)]
pub(crate) struct Pose {
    pub position: Vec3,
    pub orientation: Quat,
}

impl Pose {
    pub fn matrix(self) -> Mat4 {
        Mat4::from_rotation_translation(self.orientation, self.position)
    }
    pub fn forward(self) -> Vec3 {
        self.orientation * Vec3::NEG_Z
    }
}

impl<'a> Frame<'a> {
    pub fn new(sim: &'a Simulation, seconds: f32) -> Self {
        assert!(seconds.is_finite());
        let offset = seconds.clamp(0., STEP);
        let (water, air) = sim.ocean.drifts_after(offset);
        Self {
            sim,
            offset,
            time: sim.ocean.time() + f64::from(offset),
            water,
            air,
        }
    }

    pub(crate) fn pose(self, ship: &Ship) -> Pose {
        if self.offset == 0. {
            return Pose {
                position: ship.position,
                orientation: ship.orientation,
            };
        }
        Pose {
            position: ship.position + ship.velocity * self.offset,
            orientation: Quat::from_scaled_axis(ship.angular_velocity * self.offset)
                * ship.orientation,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use passage::{Launch, Scenario};
    #[test]
    fn pose_prediction_stays_close_to_the_next_tick() {
        let mut ship = Simulation::new(Launch::new(Scenario::Storm));
        let mut translation = 0f32;
        let mut rotation = 0f32;
        for _ in 0..3600 {
            let frame = Frame::new(&ship, STEP);
            let predicted = frame.pose(ship.player());
            ship.step();
            translation = translation.max(predicted.position.distance(ship.player().position));
            rotation = rotation.max(
                predicted
                    .orientation
                    .angle_between(ship.player().orientation),
            );
        }
        eprintln!(
            "Max error over a full predicted step: {translation:.5} m, {:.3}°",
            rotation.to_degrees()
        );
        assert!(translation < 0.025 && rotation.to_degrees() < 0.5);
    }
}
