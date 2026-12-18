//! A small chart for coastal trials. The same analytic contours are
//! used by the host, by the camera and by the optional scenery renderer.
//! This is not a global bathymetry model.
pub mod bathymetry;
mod rocks;
use crate::{STEP, Ship, current::CurrentChart};
use glam::{Vec2, Vec3, Vec3Swizzles, vec2};
pub use rocks::{Rock, rocks};
use std::sync::LazyLock;

/// Bounds shared by the sounding texture, coastal waves and current.
pub const WIDTH: f32 = 1280.;
pub const CENTER: Vec2 = vec2(-55., -215.);

/// Signed depth below chart datum, positive in water. Chart-relative metres.
pub fn sounding(p: Vec2) -> f32 {
    bathymetry::depth(p)
}

/// Directional wave transfer is shared across seeds and launches.
/// Each simulation retains its own wave phases and weather.
pub(super) static COAST: LazyLock<ocean::Coast> =
    LazyLock::new(|| ocean::Coast::new(CENTER.as_dvec2(), WIDTH, |q| sounding(q + CENTER)));

pub const CURRENT_GRID: usize = 256;
/// One atlas handles the entire flood and ebb cycle and any bearing.
pub static CURRENTS: LazyLock<CurrentChart> =
    LazyLock::new(|| CurrentChart::bake(CURRENT_GRID, CENTER, WIDTH, 2.5, sounding));

#[derive(Clone, Copy, Debug)]
pub struct Island {
    pub center: Vec2,
    pub axes: Vec2,
    pub summit: f32,
    pub seed: f32,
}
impl Island {
    const fn new(center: Vec2, axes: Vec2, summit: f32, seed: f32) -> Self {
        Self {
            center,
            axes,
            summit,
            seed,
        }
    }
    fn radius(self, angle: f32) -> f32 {
        let k = self.seed;
        0.97 + 0.092 * (angle * 3. + k).sin()
            + 0.074 * (angle * 5. - k * 3.).cos()
            + 0.032 * (angle * 11. + k * 4.).sin()
            + 0.016 * (angle * 19. - k).sin()
    }
    pub fn along(self, angle: f32, level: f32) -> Vec2 {
        self.center + self.axes * Vec2::from_angle(angle) * self.radius(angle) * level
    }
    /// Approximate signed distance to the zero-tide waterline. Positive
    /// towards the sea. Not an SDF, particularly on an elongated headland.
    pub fn offshore(self, p: Vec2) -> f32 {
        let q = (p - self.center) / self.axes;
        let r = q.length();
        let angle = q.y.atan2(q.x);
        (r - self.radius(angle)) * self.axes.min_element()
    }
    pub fn height(self, p: Vec2) -> f32 {
        let d = self.offshore(p);
        if d >= 0. {
            return -d * BEACH_SLOPE;
        }
        let q = (p - self.center) / self.axes;
        let base = (-d / self.axes.min_element()).clamp(0., 1.);
        let k = self.seed;
        let mountain = (1. - (q * 0.85).length_squared()).clamp(0., 1.);
        let ridge = 0.67
            + 0.19 * (q.x * 5.8 + q.y * 0.66 + k).sin()
            + 0.114 * (q.x * 1.4 - q.y * 8.3 + k * 4.).cos()
            + 0.052 * (q.x * 18. + q.y * 7. + k).sin()
            + 0.031 * (q.x * 33. - q.y * 18. + k).cos();
        let rim = 0.27 + 0.21 * mountain;
        self.summit * (base * 1.68).min(1.).powf(0.74) * (rim + ridge * 0.89 * mountain)
    }
}

/// Near headlands, middle distance and a broken volcanic ridge.
pub const ISLANDS: [Island; 11] = [
    Island::new(vec2(-173., 9.), vec2(82., 133.), 27., 2.7),
    Island::new(vec2(-265., -277.), vec2(145., 126.), 41., 1.28),
    Island::new(vec2(237., -305.), vec2(115., 170.), 69., 3.12),
    Island::new(vec2(205., 105.), vec2(91., 102.), 61., 6.89),
    Island::new(vec2(-421., -68.), vec2(131., 169.), 68., 0.56),
    Island::new(vec2(-567., -496.), vec2(153., 150.), 91., 15.2),
    Island::new(vec2(-555., 453.), vec2(388., 186.), 129., 13.6),
    Island::new(vec2(-537., -999.), vec2(320., 289.), 149., 10.4),
    Island::new(vec2(-1600., -686.), vec2(644., 716.), 302., 6.22),
    Island::new(vec2(-1143., -1799.), vec2(869., 562.), 321., 8.28),
    Island::new(vec2(1526., 381.), vec2(827., 775.), 289., 0.48),
];

#[derive(Clone, Copy, Debug)]
pub struct Gate {
    pub center: Vec2,
    pub half_width: f32,
}
impl Gate {
    pub fn marks(self) -> [Vec2; 2] {
        [
            self.center - Vec2::X * self.half_width,
            self.center + Vec2::X * self.half_width,
        ]
    }
    pub fn crossed(self, from: Vec2, to: Vec2) -> bool {
        if from.y <= self.center.y || to.y > self.center.y {
            return false;
        }
        let x = from.lerp(to, (self.center.y - from.y) / (to.y - from.y)).x;
        (x - self.center.x).abs() <= self.half_width
    }
}
pub const CHANNEL: [Gate; 5] = [
    Gate {
        center: vec2(13., -65.),
        half_width: 21.,
    },
    Gate {
        center: vec2(59., -157.),
        half_width: 22.,
    },
    Gate {
        center: vec2(21., -255.),
        half_width: 24.,
    },
    Gate {
        center: vec2(-19., -355.),
        half_width: 24.,
    },
    Gate {
        center: vec2(31., -478.),
        half_width: 22.,
    },
];

pub fn ground(p: Vec2) -> f32 {
    ISLANDS
        .iter()
        .filter(|i| ((p - i.center) / i.axes).length_squared() < 2.25)
        .map(|i| i.height(p))
        .fold(-22., f32::max)
        .max(rocks::elevation(p))
}

const BEACH_SLOPE: f32 = 0.67;
const STATIONS: [f32; 5] = [-0.445, -0.24, 0., 0.24, 0.445];

fn half_breadth(beam: f32, fraction: f32) -> f32 {
    beam * (0.52 - 1.54 * fraction * fraction)
}

/// Clearance at the most exposed station, treating the zero-tide
/// shoreline as a hard limit, just like the grounding constraint.
pub(super) fn under_keel(ship: &Ship, tide: f32, offset: Vec2) -> f32 {
    let p = ship.position.xz() - offset;
    let bow = ship.forward().xz().normalize_or(Vec2::NEG_Y);
    let mut shoal = STATIONS
        .into_iter()
        .map(|t| sounding(p + bow * (t * ship.spec.length)))
        .fold(22., f32::min);
    for island in ISLANDS {
        for t in STATIONS {
            let at = p + bow * (ship.spec.length * t);
            let edge = island.offshore(at) - half_breadth(ship.spec.beam, t);
            shoal = shoal.min(edge * BEACH_SLOPE);
        }
    }
    let keel = tide - ship.spec.loaded_draft();
    for contact in rocks::nearby(ship, p, bow, keel) {
        shoal = shoal.min(-contact.top);
    }
    shoal + keel.min(0.)
}

/// Five waterline stations contact the chart contour at the vessel's draft.
/// An impulse includes the moment about the hull centre, so a glancing
/// impact can spin the ship clear. Tangential speed is dissipated on land.
pub(super) fn grounding(ship: &mut Ship, tide: f32, offset: Vec2) -> bool {
    let p = ship.position.xz() - offset;
    let bow = ship.forward().xz().normalize_or(Vec2::NEG_Y);
    let len = ship.spec.length;
    let inertia = (0.251 * len).powi(2);
    let min_depth = (ship.spec.loaded_draft() - tide).max(0.);
    let mut aground = false;
    for island in ISLANDS {
        let bound = island.axes.max_element() * 1.26 + len + 15.;
        if island.center.distance_squared(p) > bound * bound {
            continue;
        }
        for fraction in STATIONS {
            let arm = bow * len * fraction;
            let at = p + arm;
            let clearance = half_breadth(ship.spec.beam, fraction) + min_depth / BEACH_SLOPE;
            let gap = island.offshore(at) - clearance;
            if gap > 0.6 {
                continue;
            }
            let normal = vec2(
                island.offshore(at + Vec2::X * 0.2) - island.offshore(at - Vec2::X * 0.2),
                island.offshore(at + Vec2::Y * 0.2) - island.offshore(at - Vec2::Y * 0.2),
            )
            .normalize_or_zero();
            aground |= constrain(ship, arm, normal, inertia, gap);
        }
    }
    let keel = tide - ship.spec.loaded_draft();
    for rock in rocks::nearby(ship, p, bow, keel) {
        if rock.gap > 0. || rock.below_keel {
            continue;
        }
        // At low water a previously submerged tip can emerge *inside*
        // the outline. The seabed solver then carries the hull weight.
        if rock.under_bottom {
            continue;
        }
        // Resolve the normal penetration of this step. Anticipating the
        // next step horizontally would brake above a steep submerged wall.
        let correction = (-rock.gap - 0.0003).clamp(0., 0.32);
        let shift = rock.normal * correction;
        ship.position += Vec3::new(shift.x, 0., shift.y);
        aground |= constrain(ship, rock.arm, rock.normal, inertia, rock.gap + correction);
    }
    aground
}

fn constrain(ship: &mut Ship, arm: Vec2, normal: Vec2, inertia: f32, gap: f32) -> bool {
    let lever = arm.perp_dot(normal);
    let relative = ship.velocity.xz().dot(normal) + ship.heading_rate() * lever;
    let target = if gap > 0. {
        -gap / STEP
    } else {
        (-gap * 6.).min(1.3)
    };
    if relative >= target {
        return false;
    }

    let impulse = (target - relative) / (1. + lever * lever / inertia);
    let tangent = normal.perp();
    let drag = (ship.velocity.xz().dot(tangent) * 0.16).clamp(-impulse * 0.46, impulse * 0.46);
    let change = normal * impulse - tangent * drag;
    ship.velocity += Vec3::new(change.x, 0., change.y);
    ship.angular_velocity.y -= lever * impulse / inertia;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chart_has_a_clear_channel() {
        for gate in CHANNEL {
            for mark in gate.marks() {
                assert!(ground(mark) < -8.);
                assert!(gate.crossed(mark + Vec2::Y, mark - Vec2::Y));
                assert!(!gate.crossed(mark - Vec2::Y, mark + Vec2::Y));
            }
        }
    }
}
