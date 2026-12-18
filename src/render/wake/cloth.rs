//! Optical trace of the flagship's rig going into the sea. The force model
//! clips the planar sails. Here the folded, billowing cloth is available, so
//! wet patches and entrained air can follow the actual moving mesh.
use crate::Frame;
use glam::{Vec2, Vec3, Vec3Swizzles, Vec4, vec4};
use shipwright::{Lod, Mesh};

#[derive(Default)]
pub(crate) struct Cloth {
    damp: Vec<Vec<f32>>,
    last: Option<f64>,
    active: bool,
    pub(super) foam: Vec<[Vec4; 3]>,
}

impl Cloth {
    pub fn reset(&mut self) {
        self.last = None;
        self.active = false;
        self.damp.clear();
        self.foam.clear();
    }

    pub fn needed(&self, frame: Frame) -> bool {
        let up = frame.pose(frame.sim.player()).orientation * Vec3::Y;
        self.active || !self.foam.is_empty() || up.y < 0.71
    }

    /// A movie seek can start with a wet ship. Most pre-roll frames never
    /// need the cloth. No rendering resources are needed for this history.
    pub fn warm(&mut self, frame: Frame, scratch: &mut Mesh) {
        if self.needed(frame) {
            shipwright::rig(scratch, frame.sim.player(), Lod::Close, frame.time);
            self.update(frame, scratch);
        }
    }

    pub fn update(&mut self, frame: Frame, mesh: &mut Mesh) {
        self.apply_at(frame, mesh, frame.pose(frame.sim.player()));
    }

    fn apply_at(&mut self, frame: Frame, mesh: &mut Mesh, pose: crate::frame::Pose) {
        let ship = frame.sim.player();
        let up = (pose.orientation * Vec3::Y).y;
        let dt = self
            .last
            .map_or(0., |last| (frame.time - last).max(0.) as f32);
        // A paused view re-poses the rig but must not evolve the film.
        let new = self.last != Some(frame.time);
        self.last = Some(frame.time);
        let decay = (-dt * 0.49).exp();
        if new {
            self.active = false;
            self.foam.clear();
        }
        self.damp.resize_with(ship.sails.len(), Vec::new);
        for (i, film) in self.damp.iter_mut().enumerate() {
            let Some((vertices, [nx, ny])) = mesh.canvas_mut(i) else {
                if new {
                    for moisture in film {
                        *moisture *= decay;
                        self.active |= *moisture > 0.002;
                    }
                }
                continue;
            };
            film.resize(nx * ny, 0.);
            if new {
                // Coarse material probes are sufficient for the broad
                // wetting front. Interpolate along the cloth, never across
                // adjacent sheets or over the yard.
                let rows = 6;
                let columns = 8;
                let mut water = [[0f32; 9]; 7];
                if up < 0.71 {
                    let area = ship.spec.sails[i].area * ship.sails[i].set;
                    let gain = ((0.71 - up) * 5.).clamp(0., 1.);
                    for (j, row) in water.iter_mut().enumerate() {
                        let y = j * (ny - 1) / rows;
                        for (k, wet) in row.iter_mut().enumerate() {
                            let x = k * (nx - 1) / columns;
                            let vertex = vertices[x + y * nx];
                            let arm = pose.orientation * Vec3::from(vertex.position);
                            let p = pose.position + arm;
                            let sea = frame.sim.sample_water(0, p.xz());
                            let h = (p.y - sea.height) * sea.normal.y
                                - sea.velocity.dot(sea.normal) * frame.offset;
                            *wet = ((0.29 - h) * 2.6).clamp(0., 1.) * gain;
                            if !(-1.8..0.4).contains(&h) {
                                continue;
                            }
                            let normal = pose.orientation * Vec3::from(vertex.normal);
                            let v = ship.velocity + ship.angular_velocity.cross(arm) - sea.velocity;
                            let penetration = v.dot(sea.normal).abs();
                            let speed =
                                0.48 * penetration + 0.6 * v.dot(normal).abs() + 0.09 * v.length();
                            let energy = 1. - (-0.083 * speed * speed).exp();
                            let band = if h > 0. { 0.22 } else { 0.88 };
                            let mut strength = gain * energy * (-(h / band).powi(2)).exp();
                            if k == 0 || k == columns {
                                strength *= 0.5;
                            }
                            if j == 0 || j == rows {
                                strength *= 0.5;
                            }
                            if ship.spec.sails[i].kind == vessel::SailKind::Jib {
                                strength *= 2. * j as f32 / rows as f32;
                            }
                            if strength > 0.003 {
                                let cell = area / (rows * columns) as f32;
                                let width = (cell.sqrt() * 0.86 + speed * 0.045).clamp(0.45, 2.35);
                                let axis = v.xz().normalize_or(Vec2::X);
                                self.foam.push([
                                    vec4(p.x, p.z, axis.x, axis.y),
                                    vec4(width * 1.8, width, speed, -2.),
                                    vec4(strength * (cell / (width * width)).min(1.5), 0., 0., 0.),
                                ]);
                            }
                        }
                    }
                }
                for (v, moisture) in vertices.iter().zip(film.iter_mut()) {
                    let u = v.uv[0] * columns as f32;
                    let w = v.uv[1] * rows as f32;
                    let x = (u as usize).min(columns - 1);
                    let y = (w as usize).min(rows - 1);
                    let a = u - x as f32;
                    let b = w - y as f32;
                    let line = |j: usize| water[j][x] * (1. - a) + water[j][x + 1] * a;
                    let wet = line(y) * (1. - b) + line(y + 1) * b;
                    *moisture = (*moisture * decay).max(wet);
                    self.active |= *moisture > 0.002;
                }
            }
            for (v, &amount) in vertices.iter_mut().zip(film.iter()) {
                let absorbed = Vec3::new(0.47, 0.398, 0.307) * amount;
                v.color = (Vec3::from(v.color) * (Vec3::ONE - absorbed)).into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;
    use passage::{Launch, Scenario, Simulation};

    #[test]
    fn wetting_persists_on_the_same_cloth_and_freezes_during_pause() {
        let sim = Simulation::new(Launch::new(Scenario::Chop));
        let mut frame = Frame::new(&sim, 0.);
        let mut wet = Cloth::default();
        let mut raw = Mesh::default();
        shipwright::rig(&mut raw, sim.player(), Lod::Close, frame.time);
        let mut flat = frame.pose(sim.player());
        flat.orientation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let mut tinted = raw.clone();
        wet.apply_at(frame, &mut tinted, flat);
        assert!(wet.active && !wet.foam.is_empty());
        let lines = wet.foam.clone();
        let dry = |mesh: &Mesh| mesh.vertices.iter().map(|v| v.color[0]).sum::<f32>();
        assert!(dry(&tinted) < dry(&raw) - 5.);
        let mut paused = raw.clone();
        wet.apply_at(frame, &mut paused, flat);
        assert_eq!(wet.foam, lines);
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&tinted.vertices),
            bytemuck::cast_slice::<_, u8>(&paused.vertices)
        );
        frame.time += 2.;
        let mut drying = raw.clone();
        wet.update(frame, &mut drying);
        assert!(wet.foam.is_empty() && wet.active);
        assert!(dry(&tinted) < dry(&drying) && dry(&drying) < dry(&raw));
        wet.reset();
        assert!(!wet.needed(frame));
    }
}
