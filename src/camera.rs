//! A horizon-stabilised chase rig and physically attached deck cameras.
//! This is the only layer which damps motion for the observer.
use crate::{Frame, render::View};
use glam::{DVec2, Quat, Vec2, Vec3, Vec3Swizzles, vec3};
use passage::{Scenario, Simulation};
use std::f32::consts::{PI, TAU};

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum CameraMode {
    #[default]
    Chase,
    Beam,
    Deck,
    Bow,
    Survey,
}

impl CameraMode {
    pub fn next(self) -> Self {
        match self {
            Self::Chase => Self::Beam,
            Self::Beam => Self::Deck,
            Self::Deck => Self::Bow,
            Self::Bow => Self::Survey,
            Self::Survey => Self::Chase,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Chase => "Chase",
            Self::Beam => "Waterline",
            Self::Deck => "Quarterdeck",
            Self::Bow => "Forecastle",
            Self::Survey => "Survey",
        }
    }
}

#[derive(Clone)]
pub struct Camera {
    pub mode: CameraMode,
    pub orbit: Vec2,
    /// Continuous orbit rate in radians per second for camera passes.
    pub pan_rate: f32,
    zoom: f32,
    heading: f32,
    focus: Vec3,
    origin: DVec2,
    eye_y: f32,
}

/// Level the deck by the shortest rotation that restores its up vector.
/// Projecting the bowsprit onto the horizon loses the azimuth when the
/// ship stands on end. The twist about Y stays defined through that turn.
/// Its only singularity is a completely inverted hull. As that approaches,
/// the boom holds its previous direction and onboard stabilisation fades.
fn confidence(q: Quat) -> f32 {
    let t = ((5. * (q.w * q.w + q.y * q.y) - 0.01) / 0.99).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn horizon(q: Quat, last: f32) -> f32 {
    let yaw = -2. * q.y.atan2(q.w);
    let delta = (yaw - last + PI).rem_euclid(TAU) - PI;
    last + delta * confidence(q)
}

fn stabilise(q: Quat) -> Quat {
    let strength = 0.44 * confidence(q);
    if strength == 0. {
        return q;
    }
    let twist = Quat::from_xyzw(0., q.y, 0., q.w).normalize();
    q.slerp(twist, strength)
}

impl Camera {
    pub fn new(sim: &Simulation, mode: CameraMode) -> Self {
        let mut rig = Self {
            mode,
            orbit: Vec2::ZERO,
            pan_rate: 0.,
            zoom: 1.,
            heading: horizon(sim.player().orientation, sim.player().heading()),
            focus: sim.player().position,
            origin: sim.ocean.origin(),
            eye_y: 0.,
        };
        rig.eye_y = rig.external(sim).eye.y;
        rig
    }

    pub fn zoom(&mut self, delta: f32) {
        self.zoom = (self.zoom * (-0.108 * delta).exp()).clamp(0.32, 4.8);
    }

    pub fn set_zoom(&mut self, scale: f32) {
        self.zoom = scale.clamp(0.32, 4.8);
    }

    pub fn snap(&mut self, sim: &Simulation) {
        self.focus = sim.player().position;
        self.origin = sim.ocean.origin();
        self.heading = horizon(sim.player().orientation, sim.player().heading());
        self.eye_y = self.external(sim).eye.y;
    }

    pub fn rotate(&mut self, delta: Vec2) {
        self.orbit.x -= delta.x * 0.0047;
        self.orbit.y = (self.orbit.y + delta.y * 0.0039).clamp(-1.2, 1.34);
    }

    pub fn step(&mut self, sim: &Simulation, dt: f32) {
        self.follow(Frame::new(sim, 0.), dt);
    }

    fn follow(&mut self, frame: Frame, dt: f32) {
        let sim = frame.sim;
        let ship = sim.player();
        self.orbit.x = (self.orbit.x + self.pan_rate * dt + PI).rem_euclid(TAU) - PI;
        let shift = (self.origin - sim.ocean.origin()).as_vec2();
        self.focus += vec3(shift.x, 0., shift.y);
        self.origin = sim.ocean.origin();
        let pose = frame.pose(ship);
        let angle = horizon(pose.orientation, self.heading) - self.heading;
        let step = angle * (1. - (-4.4 * dt).exp());
        self.heading = (self.heading + step.clamp(-1.8 * dt, 1.8 * dt)).rem_euclid(TAU);
        let lag = pose.position - self.focus;
        self.focus += lag
            * vec3(
                1. - (-12. * dt).exp(),
                1. - (-2.96 * dt).exp(),
                1. - (-12. * dt).exp(),
            );
        let y = self.external(sim).eye.y;
        self.eye_y += (y - self.eye_y) * (1. - (-4.9 * dt).exp());
    }

    fn external(&self, sim: &Simulation) -> View {
        let ship = sim.player();
        let length = ship.spec.length;
        let height = ship
            .spec
            .masts
            .iter()
            .map(|m| m.height)
            .fold(length, f32::max);
        let (az, alt, distance, aim) = match self.mode {
            CameraMode::Beam => (1.46, 0.047, 1.83, 0.419),
            CameraMode::Survey => (0.48, 0.69, 2.53, 0.13),
            _ => match sim.launch.scenario {
                Scenario::Race => (0.37, 0.39, 2.11, 0.376),
                Scenario::Calm => (0.916, 0.343, 1.97, 0.414),
                Scenario::Chop => (-0.79, 0.302, 1.85, 0.403),
                Scenario::Swell => (-0.913, 0.246, 2.05, 0.377),
                Scenario::Storm => (-0.750, 0.166, 2.18, 0.348),
                Scenario::Squall => (-0.824, 0.245, 2.02, 0.372),
                Scenario::Night => (-0.71, 0.224, 2.13, 0.4),
                Scenario::Lee => (0.265, 0.221, 2.47, 0.422),
                Scenario::Crossing => (0.36, 0.29, 2.22, 0.359),
                Scenario::Fleet => (-0.47, 0.451, 2.55, 0.342),
            },
        };
        let heading = self.heading - az - self.orbit.x;
        let altitude = (alt + self.orbit.y).clamp(0.001, 1.49);
        let forward = Quat::from_rotation_y(-self.heading) * Vec3::NEG_Z;
        let away = Quat::from_rotation_y(-heading) * Vec3::Z;
        let range = height * distance * self.zoom;
        let xz = self.focus + away * range * altitude.cos();
        let floor = sim.ocean.sample(xz.xz()).height + 1.3;
        let eye = xz.with_y(
            (range * altitude.sin() + self.focus.y * 0.46 + sim.weather().tide * 0.54).max(floor),
        );
        let target =
            self.focus + forward * length * 0.073 + Vec3::Y * height * aim * self.zoom.min(1.);
        View {
            eye,
            target,
            up: Vec3::Y,
            fov_y: 49f32.to_radians(),
        }
    }

    pub fn view(&self, sim: &Simulation) -> View {
        self.view_at(Frame::new(sim, 0.))
    }

    pub fn view_at(&self, frame: Frame) -> View {
        let mut camera = self.clone();
        if frame.offset > 0. || frame.sim.ocean.origin() != self.origin {
            camera.follow(frame, frame.offset);
        }
        camera.mounted(frame)
    }

    fn mounted(&self, frame: Frame) -> View {
        let sim = frame.sim;
        let ship = sim.player();
        let spec = &ship.spec;
        if matches!(self.mode, CameraMode::Deck | CameraMode::Bow) {
            let offset = if self.mode == CameraMode::Deck {
                shipwright::quarterdeck(spec)
            } else {
                shipwright::forecastle(spec)
            };
            let pose = frame.pose(ship);
            let p = pose.position + pose.orientation * offset;
            let eye = p.with_y(p.y.max(sim.sample_water(0, p.xz()).height + 0.65));
            let rotation = stabilise(pose.orientation);
            let aim = rotation
                * Quat::from_rotation_y(
                    self.orbit.x
                        + if self.mode == CameraMode::Bow {
                            0.23
                        } else {
                            0.
                        },
                )
                * Quat::from_rotation_x(-self.orbit.y);
            return View {
                eye,
                target: eye + aim * Vec3::NEG_Z * 20.,
                up: rotation * Vec3::Y,
                fov_y: (65. * self.zoom).clamp(21., 90.).to_radians(),
            };
        }
        let mut view = self.external(sim);
        view.eye.y = self.eye_y;
        if sim.ships().len() > 1 {
            keep_clear(frame, &mut view, self.mode, self.zoom);
        }
        if sim.launch.in_bay() {
            clear_headland(sim.chart_offset(), &mut view);
        }
        view.eye.y = view
            .eye
            .y
            .max(sim.sample_water(0, view.eye.xz()).height + 0.95);
        view
    }
}

/// Keep the line of sight clear of the coastline, including a margin
/// for rocks, trees and roofs. Swing the camera upward on a constant
/// radius. Simply setting a floor under the eye can hide the entire ship.
fn clear_headland(offset: Vec2, view: &mut View) {
    let arm = view.eye - view.target;
    let ray = arm.xz();
    let horizontal = ray.length();
    if horizontal < 0.01 {
        return;
    }
    let requested = arm.y / horizontal;
    let mut slope = requested;
    let mark = passage::bay::ISLANDS[0];
    let lighthouse = mark.along(-0.575, 0.71);
    let lamp = mark.height(lighthouse) + 29.;
    let origin = view.target.xz() - offset;
    let samples = (horizontal * 0.72).ceil() as u32;
    for i in 1..=samples {
        let t = i as f32 / samples as f32;
        let p = origin + ray * t;
        let ground = passage::bay::ground(p);
        let canopy = ground + 2.6 + (ground + 3.).clamp(0., 8.8);
        let beacon = lamp - 2. * (p.distance(lighthouse) - 5.).max(0.);
        let rise = canopy.max(beacon) - view.target.y;
        slope = slope.max(rise / (horizontal * t));
    }
    if slope > requested {
        let dir = ray / horizontal;
        view.eye = view.target + vec3(dir.x, slope.min(10.), dir.y).normalize() * arm.length();
    }
}

/// Shorten the camera arm on the way into another ship. Test the ray in a
/// scaled local frame. A smooth falloff outside each envelope avoids the
/// infinite speed of a ray/sphere intersection as the ray grazes a mast.
fn keep_clear(frame: Frame, view: &mut View, mode: CameraMode, zoom: f32) {
    let arm = view.eye - view.target;
    let reach = arm.length();
    let flat = arm.with_y(0.).normalize_or(Vec3::X);
    let angle = arm.y.atan2(arm.dot(flat));
    let smooth = |x: f32| {
        let u = x.clamp(0., 1.);
        u * u * (3. - 2. * u)
    };
    let mut fraction = 1.0_f32;
    let mut elevated = angle;
    for ship in &frame.sim.ships()[1..] {
        let length = ship.spec.length;
        if view.target.distance_squared(ship.position) > (reach + 2.5 * length).powi(2) {
            continue;
        }
        let pose = frame.pose(ship);
        let rotation = pose.orientation.conjugate();
        let start = rotation * (view.target - pose.position);
        let ray = rotation * arm;
        let h = ship
            .spec
            .masts
            .iter()
            .map(|m| m.height)
            .fold(length, f32::max);
        for (center, axes) in [
            // Hull, rails, bowsprit and low stays.
            (
                vec3(0., 0.10, -0.132) * length,
                vec3(0.24, 0.26, 0.80) * length,
            ),
            // Yards and rigging above the deck.
            (
                vec3(0., 0.47 * h, -0.04 * length),
                vec3(0.36 * length, 0.62 * h, 0.65 * length),
            ),
        ] {
            let from = (start - center) / axes;
            let direction = ray / axes;
            let inv = direction.length().max(1e-5).recip();
            let line = direction * inv;
            let at = -from.dot(line);
            if at < -1.4 {
                continue;
            }
            let d2 = (from + line * at).length_squared();
            if d2 > 2.89 {
                continue;
            }
            let margin = 1.19 - d2.min(1.) * 0.63;
            let t = (at - margin) * inv;
            let fade = ((d2.sqrt() - 1.) / 0.7).clamp(0., 1.);
            let ahead = (at + 1.4).clamp(0., 1.);
            let influence =
                (1. - fade * fade * (3. - 2. * fade)) * ahead * ahead * (3. - 2. * ahead);
            fraction = fraction.min(1. - influence * (1. - t.clamp(0., 1.)));
            if t >= 1. {
                continue;
            }
            // For a high camera, preserve the range and instead find
            // the upper tangent to the envelope in the camera's vertical
            // plane. Solve |from x (x + k*y)|² = r² |x + k*y|².
            let x = (rotation * flat) / axes;
            let y = (rotation * Vec3::Y) / axes;
            let f = from.length_squared() - 1.16f32.powi(2);
            let s = from.dot(x);
            let v = from.dot(y);
            let a = f * y.length_squared() - v * v;
            let b = f * x.dot(y) - s * v;
            // Replace sqrt(discriminant) with a conservative tangent
            // near a grazing vertical plane, where its derivative diverges.
            let plane = x.cross(y);
            let off_sq = (plane.dot(from)).powi(2) / plane.length_squared();
            let extent = (1.18 - 0.51 * off_sq).max(0.);
            let root = extent * (f.max(0.) * plane.length_squared()).sqrt();
            let top = if a <= 1e-7 {
                1.39
            } else {
                ((root - b) / a).atan().min(1.39)
            };
            let tilt = influence * smooth((1. - t) * 4.);
            elevated = elevated.max(angle + (top - angle) * tilt);
        }
    }
    if fraction >= 1. {
        return;
    }
    // In a tight crossing there may be no room for a horizontal boom.
    // Swing up over our own rig while keeping the same point of aim.
    let free = frame.sim.player().spec.length;
    let high = smooth((angle - 0.004) / 0.165)
        .max(smooth((zoom - 1.) / 0.28))
        .max(if mode == CameraMode::Survey { 1. } else { 0. });
    let rise = smooth((1.01 - fraction * reach / free) / 0.76).max(high);
    let alt = angle + (elevated - angle) * rise;
    let extended = reach.min(1.39 * free).max(reach * fraction);
    let desired = extended + (reach - extended) * high;
    let length = reach * fraction + (desired - reach * fraction) * rise;
    view.eye = view.target + (flat * alt.cos() + Vec3::Y * alt.sin()) * length;
    view.fov_y += (1. - length / reach).max(0.) * 39f32.to_radians();
}

#[cfg(test)]
mod tests {
    use super::*;
    use passage::{Launch, STEP};

    #[test]
    fn camera_levels_through_a_vertical_dive_and_inversion() {
        let bearing = 1.4;
        let initial = Quat::from_rotation_y(-bearing);
        let mut previous = initial;
        for i in 0..=720 {
            let dive = initial * Quat::from_rotation_x(-(i as f32 * 0.5).to_radians());
            let stable = horizon(dive, bearing);
            assert!((stable - bearing).abs() < 1e-5);
            let seat = stabilise(dive);
            assert!(seat.is_normalized());
            assert!(seat.angle_between(previous) < 5f32.to_radians());
            assert!(seat.angle_between(stabilise(-dive)) < 0.002);
            previous = seat;
        }
    }

    #[test]
    fn survey_keeps_its_range_across_the_brig() {
        let mut sim = Simulation::new(Launch::new(Scenario::Crossing));
        let mut rig = Camera::new(&sim, CameraMode::Survey);
        rig.orbit.x = 135f32.to_radians();
        rig.set_zoom(2.);
        rig.snap(&sim);
        let mut previous = rig.view(&sim).eye;
        let mut peak = 0f32;
        for _ in 0..1800 {
            sim.step();
            rig.step(&sim, STEP);
            let view = rig.view(&sim);
            peak = peak.max(view.eye.distance(previous));
            previous = view.eye;
            assert!(view.eye.distance(view.target) > 90.);
        }
        eprintln!("Maximum step during crossing {peak:.3} m");
        assert!(peak < 2.5);
    }

    #[test]
    fn low_boom_passes_through_a_formation_clear_of_the_decks() {
        let mut launch = Launch::new(Scenario::Fleet);
        launch.ships = 72;
        let mut sim = Simulation::new(launch);
        let mut rig = Camera::new(&sim, CameraMode::Beam);
        let mut deflected = 0;
        let mut peak = 0f32;
        let mut previous = rig.view(&sim).eye;
        for _ in 0..3600 {
            sim.step();
            rig.orbit.x += STEP * 9f32.to_radians();
            rig.step(&sim, STEP);
            let view = rig.view(&sim);
            let shift = view.eye.distance(rig.external(&sim).eye);
            deflected += usize::from(shift > 4.);
            peak = peak.max(view.eye.distance(previous));
            previous = view.eye;
            for ship in &sim.ships()[1..] {
                let p = ship.orientation.conjugate() * (view.eye - ship.position);
                assert!(
                    p.x.abs() > ship.spec.beam * 0.55
                        || p.z.abs() > ship.spec.length * 0.53
                        || p.y > ship.spec.freeboard + 2.,
                    "camera inside another hull at tick {}",
                    sim.tick
                );
            }
        }
        eprintln!("Adjusted the boom on {deflected} frames, maximum step {peak:.3} m");
        assert!(deflected > 50);
        assert!(peak < 2.5);
    }
}
