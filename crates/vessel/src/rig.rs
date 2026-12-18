//! Crew actuators, apparent wind, interacting finite-area sails and windage.

use super::{Level, Loads, SailKind, SailSpec, Ship, approach};
use glam::{Vec2, Vec3, Vec3Swizzles};

const AIR_DENSITY: f32 = 1.225;

#[derive(Clone, Copy)]
pub(super) struct Wind<'a> {
    pub(super) wind: Vec2,
    pub(super) sail_offsets: &'a [Vec2],
}

impl Wind<'_> {
    /// Reuse the midship solution for every undisturbed panel. Add a
    /// disturbance before subtracting translation, just as for uniform air.
    #[inline]
    fn disturbed(self, index: usize, velocity: Vec3) -> Option<Vec3> {
        let offset = *self.sail_offsets.get(index)?;
        if offset == Vec2::ZERO {
            return None;
        }
        let wind = self.wind + offset;
        Some(Vec3::new(wind.x, 0., wind.y) - velocity)
    }
}

/// One exposed panel in hull coordinates, rebuilt as the crew moves it.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Panel {
    pub(super) center: Vec3,
    normal: Vec2,
    half_height: f32,
    half_width: f32,
    wind_scale: f32,
    pub(super) exposure: f32,
}

impl Panel {
    pub(super) fn at(sail: &SailSpec, angle: f32, set: f32) -> Self {
        let ([a, b, c, d], normal) = sail.pose(angle, set);
        // A centre of effort near the geometric centroid, slightly forward
        // on a boom and below the middle of a bellied square sail.
        let center = match sail.kind {
            SailKind::Square => ((a + b) * 0.5).lerp((c + d) * 0.5, 0.52),
            SailKind::Gaff => ((a + d) * 0.5).lerp((b + c) * 0.5, 0.44),
            SailKind::Jib => (a + c + d) / 3.,
        };
        let height = ((a.y + b.y) - (c.y + d.y)) * 0.5;
        let width = match sail.kind {
            SailKind::Jib => (c - d).xz().length(),
            _ => ((b - a).xz().length() + (c - d).xz().length()) * 0.5,
        };
        // Weak marine wind shear, referenced to the 10 m weather reading.
        let wind_scale = 0.76 + 0.24 * (center.y.max(0.) * 0.1).sqrt();
        Self {
            center,
            normal,
            half_height: height * 0.5,
            half_width: width * 0.5,
            wind_scale,
            exposure: 1.,
        }
    }

    /// Estimated fraction of a downstream panel's wind pressure lost in
    /// this panel's wake. Broadside canvas casts the strongest shadow.
    fn blanket(&self, downstream: &Self, wind: Vec2) -> f32 {
        let separation = downstream.center - self.center;
        let distance = wind.dot(separation.xz());
        if distance <= 0. || separation.y.abs() >= self.half_height + downstream.half_height {
            return 0.;
        }
        let exposed = wind.dot(self.normal).abs();
        let span = self.half_width * exposed + 0.13 * distance;
        let cross = separation.xz().perp_dot(wind).abs();
        let cover =
            (span + downstream.half_width - cross).max(0.) / (2. * downstream.half_width).max(0.01);
        let vertical = (self.half_height + downstream.half_height - separation.y.abs())
            .min(2. * self.half_height)
            / (2. * downstream.half_height).max(0.01);
        let attenuation = self.half_width / (self.half_width + 0.3 * distance).max(0.01);
        1.1 * cover.min(1.) * vertical.min(1.) * attenuation * exposed * exposed * self.exposure
    }
}

impl Ship {
    /// Order an area fraction of the entire rig. The crew adds sails by
    /// tier and reefs the partially exposed tier proportionally by area.
    pub fn set_canvas(&mut self, fraction: f32) {
        let sails = &self.spec.sails;
        let area = fraction.clamp(0., 1.) * self.spec.sail_area();
        for (state, spec) in self.sails.iter_mut().zip(sails) {
            let mut ahead = 0.;
            let mut group = 0.;
            for panel in sails {
                if panel.tier < spec.tier {
                    ahead += panel.area;
                } else if panel.tier == spec.tier {
                    group += panel.area;
                }
            }
            state.target = ((area - ahead) / group.max(1e-6)).clamp(0., 1.);
        }
    }

    /// Override one sail without affecting other orders.
    pub fn set_sail(&mut self, index: usize, fraction: f32) {
        self.sails[index].target = fraction.clamp(0., 1.);
    }

    /// Command a specific angle (radians), or return one sail to auto trim.
    pub fn trim(&mut self, index: usize, angle: Option<f32>) {
        let limit = self.spec.sails[index].limit;
        self.sails[index].trim = angle.map(|a| a.clamp(-limit, limit));
    }

    pub fn auto_trim(&mut self) {
        for sail in &mut self.sails {
            sail.trim = None;
        }
    }

    /// Fraction of total sail area currently exposed.
    pub fn canvas(&self) -> f32 {
        self.fraction(|s| s.set)
    }

    /// Fraction that will be exposed once all orders are carried out.
    pub fn target_canvas(&self) -> f32 {
        self.fraction(|s| s.target)
    }

    fn fraction(&self, amount: impl Fn(&super::SailState) -> f32) -> f32 {
        self.spec
            .sails
            .iter()
            .zip(&self.sails)
            .map(|(spec, state)| spec.area * amount(state))
            .sum::<f32>()
            / self.spec.sail_area().max(1e-6)
    }

    /// For spawning a ship already under way. Sets actuators to their
    /// targets and fills exposed sails without taking a physics step.
    pub fn prepare(&mut self, wind: Vec2) {
        self.prepare_with_wind(wind, &[]);
    }

    /// As [Self::prepare], with local gusts or shelter on each panel.
    /// For the offset convention see [Self::step_with_wind].
    pub fn prepare_with_wind(&mut self, wind: Vec2, sail_offsets: &[Vec2]) {
        let breeze = Wind { wind, sail_offsets };
        self.crew(0., breeze, true);
        self.aerodynamics(0., &self.level(), breeze);
    }

    pub(super) fn crew(&mut self, dt: f32, breeze: Wind<'_>, instant: bool) {
        let handling = &self.spec.handling;
        let helm = self.orders.helm.clamp(-1., 1.) * handling.helm_limit;
        let rate = if self.orders.direct { 2.85 } else { 1.55 };
        self.rudder = if instant {
            helm
        } else {
            approach(self.rudder, helm, rate * dt)
        };
        let wind = breeze.wind;
        self.apparent_wind = Vec3::new(wind.x, 0., wind.y) - self.velocity;
        let inv = self.orientation.conjugate();
        let local = (inv * self.apparent_wind).xz();
        let bearing = local.x.atan2(local.y);
        let sheet_rate = if self.orders.direct { 3.0 } else { 1.95 };
        let sails = &self.spec.sails;
        // Move the yards first. A gaff under a square course has a narrower
        // working arc than one on a dedicated mast.
        let canvas_step = dt / handling.hoist_time;
        for squares in [true, false] {
            for (i, spec) in sails.iter().enumerate() {
                if (spec.kind == SailKind::Square) != squares {
                    continue;
                }
                let state = &self.sails[i];
                let mut target = state.trim.unwrap_or_else(|| {
                    let (local, bearing) = if let Some(air) = breeze.disturbed(i, self.velocity) {
                        let v = (inv * air).xz();
                        (v, v.x.atan2(v.y))
                    } else {
                        (local, bearing)
                    };
                    if local.length_squared() < 0.01 {
                        state.angle
                    } else {
                        automatic_angle(spec, bearing, state.angle)
                    }
                });
                if spec.kind == SailKind::Gaff {
                    for (j, course) in sails.iter().enumerate() {
                        if course.kind != SailKind::Square
                            || course.mast != spec.mast
                            || course.corners[3].y > spec.corners[0].y
                            || self.sails[j].set <= 0.
                        {
                            continue;
                        }
                        // Sheets, boom and leech must all clear the course.
                        let yard = self.sails[j].angle;
                        let arc = 77.0_f32.to_radians();
                        target = target.clamp(yard - arc, yard + arc);
                        if !instant && (self.sails[i].angle - yard).abs() > arc + sheet_rate * dt {
                            // Haul in the boom before making sail.
                            self.sails[j].set = 0.;
                        }
                    }
                }
                let state = &mut self.sails[i];
                if instant {
                    state.angle = target;
                    state.set = state.target;
                } else {
                    let slew = if squares {
                        handling.brace_rate
                    } else {
                        sheet_rate
                    };
                    state.angle = approach(state.angle, target, slew * dt);
                    let rate = if state.target > state.set { 1. } else { 1.25 };
                    state.set = approach(state.set, state.target, rate * canvas_step);
                }
            }
        }
        for ((panel, spec), state) in self.rig.iter_mut().zip(sails).zip(&self.sails) {
            *panel = Panel::at(spec, state.angle, state.set);
        }
    }

    pub(super) fn aerodynamics(&mut self, dt: f32, basis: &Level, breeze: Wind<'_>) -> Loads {
        let mut loads = Loads::default();
        let inv = self.orientation.conjugate();
        let mean = (inv * self.apparent_wind).xz().normalize_or_zero();
        // Apply wind shear relative to the moving water, preserving the
        // same apparent flow if ship, air and water share a uniform drift.
        let relative = self.velocity - self.water_velocity;
        let local_w = inv * ((self.apparent_wind + relative) * Vec3::new(1., 0., 1.));
        let local_v = inv * Vec3::new(relative.x, self.velocity.y, relative.z);
        let local_spin = inv * self.angular_velocity;
        for (i, ((panel, spec), state)) in self
            .rig
            .iter()
            .zip(&self.spec.sails)
            .zip(&mut self.sails)
            .enumerate()
        {
            if state.set < 0.001 || panel.exposure <= 0. {
                state.force = Vec3::ZERO;
                state.billow = 0.;
                state.airflow = Vec2::ZERO;
                state.incidence = 0.;
                continue;
            }
            // Trace the upstream blanket along the wind arriving at this
            // panel. Only the air velocity receives the height correction.
            let (mean, local_w) = if let Some(air) = breeze.disturbed(i, self.velocity) {
                (
                    (inv * air).xz().normalize_or_zero(),
                    inv * ((air + relative) * Vec3::new(1., 0., 1.)),
                )
            } else {
                (mean, local_w)
            };
            // Project into the plane perpendicular to the mast. Roll,
            // pitch and yaw alter the flow seen by each centre of effort.
            let apparent =
                (local_w * panel.wind_scale - local_v - local_spin.cross(panel.center)).xz();
            state.airflow = apparent;
            let speed_sq = apparent.length_squared();
            let dir = apparent / speed_sq.sqrt().max(0.001);
            let pressure = apparent.dot(panel.normal);
            let billow = pressure / (pressure * pressure + 0.75).sqrt();
            let fill = if dt == 0. { 1. } else { dt / (0.105 + dt) };
            state.billow += (billow - state.billow) * fill;

            let shadow: f32 = self.rig.iter().map(|p| p.blanket(panel, mean)).sum();
            let q = 0.5 * AIR_DENSITY * speed_sq / (1. + shadow);
            let side = dir.dot(panel.normal);
            state.incidence = side;
            let (lift, drag) = coefficients(side, spec.kind);
            // Project normal onto the cross-flow direction. This also
            // handles backing and stern winds with no tack-dependent signs.
            // A luffing or inverting sail sheds lift until the new side fills.
            let taut = (pressure * state.billow).max(0.) / (0.12 + pressure.abs());
            let coefficient =
                (panel.normal - dir * side) * (lift * taut) + dir * (0.1 + (drag - 0.1) * taut);
            let back = if spec.kind == SailKind::Square && side < 0. {
                0.52
            } else {
                1.
            };
            let f = q * state.set * spec.area * back * coefficient * panel.exposure;
            state.force = self.orientation * Vec3::new(f.x, 0., f.y);
            loads.apply(self.orientation * panel.center, state.force);
        }

        // Bare-poles windage remains after furling every sail.
        let hull = &self.spec;
        let side = self.apparent_wind.dot(basis.right);
        let along = self.apparent_wind.dot(basis.forward);
        let area = hull.freeboard * hull.length;
        let force = (basis.right * side * side.abs() + basis.forward * along * along.abs() * 0.38)
            * (0.5 * AIR_DENSITY * area * 1.15);
        loads.apply(self.orientation * Vec3::Y * (hull.freeboard * 1.6), force);
        loads
    }
}

/// Sail angle chosen for attached flow on a reach, easing into drag
/// downwind. The shrouds limit how sharply the yards can brace up.
fn automatic_angle(spec: &SailSpec, bearing: f32, previous: f32) -> f32 {
    let beta = bearing.abs();
    let side = bearing.signum();
    if spec.kind == SailKind::Square {
        let angle = (112.0_f32.to_radians() - beta).max((std::f32::consts::PI - beta) * 0.18);
        // Keep the yards on their last side while the vane crosses the bow.
        let sign = if beta < 0.09 && previous.abs() > 0.25 {
            previous.signum()
        } else {
            -side
        };
        sign * angle.min(spec.limit)
    } else {
        let incidence = if spec.kind == SailKind::Jib {
            0.28
        } else {
            0.32
        };
        let angle = (beta - incidence).max(0.22).min(beta).min(spec.limit);
        // Leave the sheet on its old side in the dead-run vane deadband.
        let sign = if beta > 3.0 && previous.abs() > 0.15 {
            previous.signum()
        } else {
            side
        };
        sign * angle
    }
}

/// Attached-flow lift slope blended into separated flat-plate pressure.
/// Lift multiplies the unnormalized normal projection, whose magnitude
/// already includes cos(alpha). This stays regular at broadside incidence.
fn coefficients(sine: f32, kind: SailKind) -> (f32, f32) {
    let (slope, separation, induced, plate) = match kind {
        SailKind::Square => (3.6, 0.52, 0.18, 1.39),
        SailKind::Gaff => (4.65, 0.425, 0.105, 1.30),
        SailKind::Jib => (5.0, 0.405, 0.092, 1.27),
    };
    let sin2 = sine * sine;
    let attached = 1.0 / (1.0 + (sine / separation).powi(6));
    let lift = sine * (plate + attached * (slope - plate));
    let drag =
        0.065 + attached * induced * lift * lift * (1. - sin2) + (1. - attached) * plate * sin2;
    (lift, drag)
}
