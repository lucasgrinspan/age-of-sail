//! Distributed waterplane quadrature and local water-relative forces.

use super::{Level, Loads, Ship, WaterSample, loading::SEA_DENSITY};
use glam::{Vec2, Vec3, Vec3Swizzles};

const GRAVITY: f32 = 9.81;
pub(super) const FULL_STATIONS: usize = 7;
pub(super) const COARSE_STATIONS: usize = 3;

/// Contact and flow sampled during the waterplane pass, reused for the foils.
struct Flow {
    draft: f32,
    wet: f32,
    stern: Vec3,
    rudder_wet: f32,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Memory {
    vertical: [f32; 2 * FULL_STATIONS],
    resolution: usize,
}

impl Ship {
    pub(super) fn hydrodynamics<const N: usize>(
        &mut self,
        dt: f32,
        water: impl FnMut(Vec2) -> WaterSample,
        basis: &Level,
        loads: &mut Loads,
    ) -> f32 {
        let flow = self.waterplane::<N>(dt, water, basis, loads);
        self.steering(&flow, basis, loads);
        self.keel(&flow, basis, loads)
    }

    fn waterplane<const N: usize>(
        &mut self,
        dt: f32,
        mut water: impl FnMut(Vec2) -> WaterSample,
        basis: &Level,
        loads: &mut Loads,
    ) -> Flow {
        let spec = &self.spec;
        let mass = spec.mass;
        let g = GRAVITY;
        let depth = mass / (SEA_DENSITY * spec.waterplane());
        let radiation = 1.35 * (g / depth).sqrt();
        let loaded = self.inertia.mass / mass;
        let draft = spec.draft + (loaded - 1.) * depth;
        let up = self.orientation * Vec3::Y;
        let bow = self.forward();
        let starboard = self.orientation * Vec3::X;
        loads.apply(
            self.orientation * self.inertia.center,
            -Vec3::Y * (self.inertia.mass * g),
        );

        // Strip width tapers into both ends. Two symmetric Gauss points
        // per strip preserve the roll moment of its rectangular waterplane.
        let width = |s: f32| 1.0 - s * s * (0.55 + 0.23 * s * s);
        let station = |i: usize| (2 * i + 1) as f32 / N as f32 - 1.;
        let norm = 0.5 / (0..N).map(|i| width(station(i))).sum::<f32>();
        let mut wet = 0.;
        let mut water_velocity = Vec3::ZERO;
        let mut stern_flow = Vec3::ZERO;
        let mut rudder_wet = 0.;
        let mut bilge_wet = 0.;
        self.bow_impact = 0.;
        for i in 0..N {
            let s = station(i);
            let w = width(s);
            let weight = w * norm;
            let port_stbd = starboard * (spec.beam * 0.28867513 * w);
            let fore_aft = bow * (-0.5 * spec.length * s);
            for (j, arm) in [fore_aft - port_stbd, fore_aft + port_stbd]
                .into_iter()
                .enumerate()
            {
                let point = self.position + arm;
                let water = water(point.xz());
                let relative = self.velocity + self.angular_velocity.cross(arm) - water.velocity;
                let submergence = water.height - point.y;
                let immersion = (1.0 + submergence / depth).clamp(0., 1.4 + spec.freeboard / depth);
                let contact = immersion.min(1.);
                let local_weight = contact * weight;
                wet += local_weight;
                // The bilge can still be immersed as the hull clears a crest.
                bilge_wet += weight * (1. + submergence / draft).clamp(0., 1.);
                water_velocity += water.velocity * local_weight;
                if i == N - 1 {
                    stern_flow += 0.5 * water.velocity;
                    rudder_wet += contact * 0.5;
                }

                // Hydrostatic pressure, radiation damping and quadratic
                // slamming. A dry section cannot pull the hull down.
                let slope = Vec3::new(water.normal.x, 0., water.normal.z);
                let entry = -relative.y - 0.55 * relative.dot(slope);
                // Include the pressure gradient in the accelerating water.
                // A 100 ms filtered difference estimates orbital acceleration
                // along this probe's path. Near the crest, downward motion of
                // the water unloads the hull before it can launch off the wave.
                let old = &mut self.hydro.vertical[i * 2 + j];
                if self.hydro.resolution != N {
                    *old = water.velocity.y;
                }
                let water_acceleration = (water.velocity.y - *old) / (0.10 + dt);
                *old += water_acceleration * dt;
                let gravity = (g + 1.25 * water_acceleration).clamp(0.04 * g, 1.5 * g);
                let damping = (radiation + 0.05 * entry.abs() / depth) * entry * contact;
                let buoyancy = gravity * immersion;
                // Added heave mass is entrained only while wet. Its
                // reference weight uses loaded displacement, so a steady
                // load still sinks by exactly delta_mass/(rho*waterplane).
                let added = 0.15 * contact;
                let vertical =
                    ((buoyancy + damping).max(0.) + added * gravity * loaded) / (1. + added);
                let force = Vec3::Y * vertical + slope * (0.62 * buoyancy);
                let force = mass * weight * force;
                loads.apply(arm, force);
                if let Some(trace) = &mut self.trace {
                    trace.pressures[2 * i + j] = super::Applied { arm, force };
                }
                if i < N.div_ceil(4) {
                    self.bow_impact = self.bow_impact.max(entry * contact);
                }

                // Distributed crossflow drag. Each station sees its own
                // wake and rotation, including asymmetric forcing in waves.
                let clr = fore_aft - up * (draft * 0.42);
                let water_rel = self.velocity + self.angular_velocity.cross(clr) - water.velocity;
                let lateral = water_rel.dot(basis.right);
                let surge = water_rel.dot(basis.forward);
                let area = spec.length * draft * local_weight;
                let resistance = 0.5
                    * SEA_DENSITY
                    * area
                    * lateral
                    * (0.08 * surge.abs() + 0.72 * lateral.abs() + 0.06);
                loads.apply(clr, -basis.right * resistance);
            }
        }
        self.hydro.resolution = N;
        if let Some(trace) = &mut self.trace {
            trace.samples = 2 * N;
        }
        self.water_velocity = water_velocity / wet.max(1e-6);

        // Eddy shedding at the turn of both bilges dissipates roll energy.
        // Integrate drag on the swept area at an effective radius from the
        // roll axis. Tangential speed is r*omega and the moment arm adds
        // one more factor of r. The moment vanishes in free flight.
        let omega = self.angular_velocity.dot(bow);
        let arm = spec.beam * 0.38;
        let swept = 2. * spec.length * draft * bilge_wet;
        let moment = 0.5 * SEA_DENSITY * 1.2 * swept * arm.powi(3) * omega * omega.abs();
        loads.torque -= bow * moment;

        // Ballast supplies reserve righting moment as the rails immerse.
        let ballast_arm = spec.beam * (0.012 + 0.11 * (1. - up.y));
        loads.torque += up.cross(Vec3::Y) * (wet * mass * g * ballast_arm);

        Flow {
            draft,
            wet,
            stern: stern_flow,
            rudder_wet,
        }
    }

    /// Returns the signed longitudinal resistance for the response tuning.
    fn keel(&self, flow: &Flow, basis: &Level, loads: &mut Loads) -> f32 {
        let spec = &self.spec;
        let up = self.orientation * Vec3::Y;
        let bow = self.forward();
        let Flow { draft, wet, .. } = *flow;
        let relative = self.velocity - self.water_velocity;
        // Keel lift is perpendicular to its own local inflow. It
        // redirects momentum while the hull and induced drag dissipate it.
        let keel_arm = -up * (draft * 0.45) + bow * (spec.length * 0.015);
        let flow = relative + self.angular_velocity.cross(keel_arm);
        let u = flow.dot(basis.forward);
        let v = flow.dot(basis.right);
        let scale = 0.5 * SEA_DENSITY * spec.length * draft * wet;
        let circulation = scale * 1.05 * u * v / (u * u + 3. * v * v + 0.01).sqrt();
        loads.apply(
            keel_arm,
            circulation * (v * basis.forward - u * basis.right),
        );

        // Skin friction and the rapidly increasing wave-making cost of
        // pushing past displacement speed. No kinematic speed limit.
        let surge = relative.dot(basis.forward);
        let drift = relative.dot(basis.right);
        let skin = 0.5 * SEA_DENSITY * spec.length * (spec.beam + 2. * draft) * 0.72 * 0.0018;
        let wave = (surge / spec.handling.hull_speed).powi(4);
        let drag = skin * surge * surge.abs() * (1. + 1.6 * wave + 0.8 * (1. - up.y));
        let drag = if surge < 0. { drag * 3.5 } else { drag };
        let induced = scale * 0.16 * drift * drift * surge / (1. + surge.abs());
        loads.force -= basis.forward * (wet * drag + induced);
        wet * drag
    }

    fn steering(&mut self, flow: &Flow, basis: &Level, loads: &mut Loads) {
        let spec = &self.spec;
        let up = self.orientation * Vec3::Y;
        let bow = self.forward();
        let Flow {
            draft,
            stern,
            rudder_wet,
            ..
        } = *flow;
        // A finite deflection blade working in the local stern wake.
        // Signed normal pressure naturally reverses helm in sternway.
        let arm = -bow * (0.47 * spec.length) - up * (0.48 * draft);
        let flow = self.velocity + self.angular_velocity.cross(arm) - stern;
        let u = flow.dot(basis.forward);
        let v = flow.dot(basis.right) * 0.42;
        let speed_sq = u * u + v * v;
        let (sine, cosine) = self.rudder.sin_cos();
        let length = speed_sq.sqrt().max(0.01);
        let incidence = (u * sine + v * cosine) / length;
        let cn = 4.0 * incidence / (1. + (3.1 * incidence).powi(2)).sqrt();
        let q = 0.5 * SEA_DENSITY * speed_sq * rudder_wet * up.y.max(0.);
        let cl = cn * (u * cosine - v * sine) / length;
        let cd = 0.105 * cl * cl + 0.44 * incidence * incidence;
        let lift = (basis.forward * v - basis.right * u) * cl;
        let pressure = (basis.forward * u + basis.right * v) * cd;
        let force = (lift - pressure) * (q * spec.handling.rudder_area / length);
        loads.apply(arm, force);
        if let Some(trace) = &mut self.trace {
            trace.rudder = super::Applied { arm, force };
        }
    }
}
