//! Autonomous watches follow moving stations by ordering actual canvas and
//! wheel angles. A broad phase limits collision prediction to local neighbours.
use crate::{HZ, HullClass, Launch, Ocean, Ship};
use glam::{DVec2, IVec2, Vec2, Vec3, Vec3Swizzles};

pub(super) fn station(id: usize, launch: Launch) -> (Vec2, HullClass) {
    if id == 0 {
        return (Vec2::ZERO, launch.hull);
    }
    if launch.crossing() {
        return (Vec2::new(-88., -112.), HullClass::Brig);
    }
    if launch.paired_reach() {
        return (Vec2::new(-46., -8.), HullClass::Frigate);
    }
    // Staggered line-ahead divisions, flagship on the near beam.
    let cols = (launch.ships as f32).sqrt().ceil().clamp(2., 14.) as usize;
    let i = id % cols;
    let col = (i as i32 + 1) / 2 * if i.is_multiple_of(2) { 1 } else { -1 };
    let row = (id / cols) as i32;
    let slot = Vec2::new(
        col as f32 * 91.,
        -(row as f32) * 102. - ((i * 29) % 77) as f32,
    );
    let class = match i % 6 {
        2 | 4 => HullClass::Brig,
        5 => HullClass::Cutter,
        _ => HullClass::Frigate,
    };
    (slot, class)
}

// The watches make decisions at 10 Hz. The wheel, rig and rigid body respond
// at the full simulation rate, including on distant vessels.
const STRIDE: u64 = 6;
const LOOKOUT: f32 = 195.;
const INTERVAL: f32 = STRIDE as f32 / HZ as f32;

#[derive(Clone, Copy)]
struct Pass {
    id: usize,
    side: f32,
    approach: f32,
}

pub(super) struct Pilot {
    station: Vec2,
    pub course: Option<f32>,
    pub keep_station: bool,
    drive: f32,
    passing: Option<Pass>,
}

impl Pilot {
    pub fn new(station: Vec2, keep_station: bool) -> Self {
        Self {
            station,
            course: keep_station.then_some(0.),
            keep_station,
            drive: 0.,
            passing: None,
        }
    }
}

#[derive(Default)]
pub(super) struct Squadron {
    // Sorted cell IDs give a repeatable traversal order on any thread count.
    cells: Vec<(i32, i32, usize)>,
    tracks: Vec<Track>,
    contacts: Vec<(usize, usize)>,
    obstacles: Vec<Obstacle>,
    previous_air: DVec2,
    distance: f64,
}

#[derive(Default, Clone, Copy)]
struct Track {
    velocity: Vec2,
    bow: Vec2,
    extent: Vec2,
}

struct Traffic {
    passing: Option<Pass>,
    speed_limit: f32,
}

fn cell(p: Vec2) -> IVec2 {
    (p / LOOKOUT).floor().as_ivec2()
}

// Velocity obstacle in waterline coordinates. Two hulls are safely separated
// if their projections on either axis do not overlap. Pad the spans for
// steering lag, wave motion and the bowsprit.
struct Obstacle {
    after_turn: Vec2,
    velocity: Vec2,
    extent: Vec2,
    horizon: f32,
}

fn footprint(ship: &Ship, bow: Vec2) -> Vec2 {
    0.5 * (bow.abs() * ship.spec.length + bow.perp().abs() * ship.spec.beam)
}

fn choose_course(
    ship: &Ship,
    base: f32,
    previous: f32,
    current: Vec2,
    speed: f32,
    bounds: Vec2,
    obstacles: &[Obstacle],
) -> f32 {
    // Evaluate both sides of a pass. Penalizing a change of plan discourages
    // alternating helm orders when two moving ships nearly share a bearing.
    let mut heading = base;
    let mut best = f32::INFINITY;
    for offset in [
        0., 0.13, -0.13, 0.28, -0.28, 0.47, -0.47, 0.72, -0.72, 0.98, -0.98,
    ] {
        let candidate = (base + offset).clamp(bounds.x, bounds.y);
        let mut cost = offset * offset + 0.45 * (previous - candidate).powi(2);
        if cost >= best {
            continue;
        }
        let (s, c) = candidate.sin_cos();
        let bow = Vec2::new(s, -c);
        let extent = footprint(ship, bow);
        let velocity = current + speed * bow;
        for o in obstacles {
            let scale = (extent + o.extent).recip();
            let separation = o.after_turn * scale;
            let dv = (o.velocity - velocity) * scale;
            let time = (-separation.dot(dv) / dv.length_squared().max(1.0e-6)).clamp(1., o.horizon);
            let miss = (separation + dv * time).length_squared();
            if miss < 1.0 {
                cost += (1.0 - miss).powi(2) * (20.0 - 0.72 * time);
                if cost >= best {
                    break;
                }
            }
        }
        if cost < best {
            best = cost;
            heading = candidate;
        }
    }
    previous + 0.27 * (heading - previous)
}

impl Squadron {
    fn observe(&mut self, ships: &[Ship], current: Vec2, first: bool) {
        self.cells.clear();
        self.contacts.clear();
        // Low-pass the lookout's estimate of course made good. The velocity
        // at a single instant in a roller can be mostly wave motion.
        self.tracks.resize(ships.len(), Track::default());
        for (id, ship) in ships.iter().enumerate() {
            let p = cell(ship.position.xz());
            self.cells.push((p.x, p.y, id));
            let weight = if first {
                1.
            } else {
                INTERVAL / (2.1 + INTERVAL)
            };
            let orbital = ship.water_velocity.xz() - current;
            let estimate = ship.velocity.xz() - orbital * 0.68;
            let bow = ship.forward().xz().normalize_or(Vec2::NEG_Y);
            self.tracks[id] = Track {
                velocity: self.tracks[id].velocity.lerp(estimate, weight),
                bow,
                extent: footprint(ship, bow),
            };
        }
        self.cells.sort_unstable();
    }

    fn traffic(
        &mut self,
        id: usize,
        ships: &[Ship],
        watches: &[Pilot],
        current: Vec2,
        through: f32,
    ) -> Traffic {
        let me = &ships[id];
        let pos = me.position.xz();
        let c = cell(pos);
        let Track { velocity, bow, .. } = self.tracks[id];
        let lag = (0.52 * me.spec.length / through.max(2.)).clamp(1.2, 4.5);
        self.obstacles.clear();
        let mut passing = None;
        let mut speed_limit = f32::INFINITY;
        for x in c.x - 1..=c.x + 1 {
            let first = self
                .cells
                .partition_point(|&(a, b, _)| (a, b) < (x, c.y - 1));
            for &(_, _, k) in self.cells[first..]
                .iter()
                .take_while(|&&(a, b, _)| a == x && b <= c.y + 1)
            {
                if k == id {
                    continue;
                }
                let other = &ships[k];
                let r = other.position.xz() - pos;
                // Reserve enough margin for a pair closing at up to
                // 50 m/s between lookout updates. Include ordered ships.
                let reach = (me.spec.length + other.spec.length) * 0.54 + 5.;
                if k < id && r.length_squared() < reach * reach {
                    self.contacts.push((k, id));
                }
                if !watches[id].keep_station || r.length_squared() > LOOKOUT * LOOKOUT {
                    continue;
                }
                let other_bow = self.tracks[k].bow;
                let autonomous = watches[k].keep_station;
                let dv = self.tracks[k].velocity - velocity;
                // When the next watch in our file catches a following
                // sea, let the overtaking ship take the avoiding action.
                // If both turn together they can stay on a collision course.
                let in_file = autonomous && watches[id].station.x == watches[k].station.x;
                if in_file && r.y > 0. && other_bow.y < -0.70 && bow.y < -0.70 {
                    continue;
                }
                // Commit to one side throughout an overtake. A transient
                // lateral velocity on a passing wave must not reverse
                // the manoeuvre before the other stern has cleared.
                if (!autonomous && other_bow.y < -0.925) || (in_file && r.y < 0.) {
                    let active = watches[id].passing.filter(|p| {
                        let end = if in_file { 99. } else { 180. };
                        p.id == k && r.x.abs() < 68. && (-82.0..end).contains(&(p.approach * r.y))
                    });
                    let entering = if in_file {
                        let room = -r.y - 0.5 * (me.spec.length + other.spec.length);
                        r.x.abs() < 32. && room < 55. && (room < 21. || dv.y * 14. > room - 12.)
                    } else {
                        r.x.abs() < 42.
                            && r.y.abs() < 156.
                            && (r.y * dv.y < -24. || r.y.abs() < 68.)
                    };
                    if active.is_some() || (entering && passing.is_none()) {
                        passing = Some(active.unwrap_or(Pass {
                            id: k,
                            side: if r.x > 5. { -1. } else { 1. },
                            approach: r.y.signum(),
                        }));
                        if in_file {
                            continue;
                        }
                    }
                }
                if r.y < 0. && r.x.abs() < 26. && (r.x + 4. * dv.x).abs() < 28. {
                    let room = -r.y - 0.5 * (me.spec.length + other.spec.length) - 34.;
                    speed_limit =
                        speed_limit.min(current.y - self.tracks[k].velocity.y + room * 0.085);
                }
                self.obstacles.push(Obstacle {
                    after_turn: r + lag * dv,
                    velocity: self.tracks[k].velocity,
                    extent: self.tracks[k].extent + Vec2::new(19., 23.),
                    horizon: if autonomous { 7. } else { 19. },
                });
            }
        }

        Traffic {
            passing,
            speed_limit,
        }
    }

    pub fn update(
        &mut self,
        ships: &mut [Ship],
        watches: &mut [Pilot],
        water: &Ocean,
        tick: u64,
        anchor: DVec2,
    ) {
        if !tick.is_multiple_of(STRIDE) {
            return;
        }
        let current = water.weather(Vec2::ZERO).current;
        self.observe(ships, current, tick == 0);

        // The column advances through the water. Average wind transport gives
        // every watch the same reference speed, independent of local gusts.
        let dt = if tick == 0 { crate::STEP } else { INTERVAL };
        let air = water.wind_drift();
        let wind = (air - self.previous_air).as_vec2() / dt - current;
        self.previous_air = air;
        // Leave steerage room to windward when an exposed column reaches
        // across a gale. Pinching into irons prevents a prompt recovery.
        let source = (-wind.x).atan2(wind.y);
        let limit = (source.abs() - 0.96).clamp(0.28, 0.76);
        let bounds = if source < 0. {
            Vec2::new(-limit, 0.76)
        } else {
            Vec2::new(-0.76, limit)
        };
        let pace = (0.56 * wind.length()).clamp(0.0, 7.6);
        self.distance += f64::from(dt * pace);
        let formation =
            (water.drift() - DVec2::Y * self.distance + (anchor - water.origin())).as_vec2();
        // Canvas authority scales roughly with wind pressure.
        let authority = (100. / wind.length_squared().max(1.)).clamp(0.12, 1.4);

        for id in 0..watches.len() {
            let me = &ships[id];
            let pos = me.position.xz();
            let track = self.tracks[id];
            let through = (track.velocity - current).dot(track.bow);
            let Traffic {
                passing,
                speed_limit,
            } = self.traffic(id, ships, watches, current, through);
            let watch = &mut watches[id];
            if !watch.keep_station {
                continue;
            }
            watch.passing = passing;
            let error = watch.station + formation - pos;
            let base = if let Some(Pass { id: k, side, .. }) = passing {
                let peer = &ships[k];
                let clear = 32. + 0.5 * (me.spec.beam + peer.spec.beam);
                let target =
                    peer.position.x + (self.tracks[k].velocity.x - current.x) * 4. + side * clear;
                (target - pos.x) * 0.026
            } else {
                error.x * 0.012
            }
            .clamp(-0.51, 0.51);
            watch.course = Some(choose_course(
                me,
                base,
                watch.course.unwrap_or(base),
                current,
                through.max(1.),
                bounds,
                &self.obstacles,
            ));

            // A proportional speed correction plus a slow integral trim lets
            // dissimilar rigs keep station without chasing each passing crest.
            let desired = (pace - 0.037 * error.y)
                .min(speed_limit)
                .clamp(0.4 * pace, pace + 2.2);
            let delta = desired - through;
            if tick == 0 {
                watch.drive = (me.target_canvas() / authority).min(0.58);
            }
            watch.drive =
                (watch.drive + INTERVAL * 0.015 * delta).clamp(0.025, (1. / authority).min(2.));
            let sail =
                (authority * (watch.drive + 0.145 * delta)).clamp(0.018, (authority * 2.0).min(1.));
            if (sail - me.target_canvas()).abs() > 0.005 {
                ships[id].set_canvas(sail);
            }
        }
    }

    /// Resolve only pairs in the near-contact set, in a stable order after
    /// the parallel vessel step. This also catches two manually helmed ships.
    pub fn contact(&self, ships: &mut [Ship]) {
        for &(a, b) in &self.contacts {
            let (before, rest) = ships.split_at_mut(b);
            fender(&mut before[a], &mut rest[0]);
        }
    }
}

// Conservative oriented waterline boxes. Project onto both sets of axes
// to find the least penetrating face. A small predictive margin keeps the
// hulls off each other even when a captain deliberately crosses the line.
fn fender(a: &mut Ship, b: &mut Ship) {
    let delta = b.position.xz() - a.position.xz();
    let bow_a = a.forward().xz().normalize_or(Vec2::NEG_Y);
    let bow_b = b.forward().xz().normalize_or(Vec2::NEG_Y);
    let span = |ship: &Ship, bow: Vec2, axis: Vec2| {
        0.5 * (ship.spec.length * bow.dot(axis).abs() + ship.spec.beam * bow.perp_dot(axis).abs())
    };
    let mut gap = f32::NEG_INFINITY;
    let mut normal = Vec2::ZERO;
    for axis in [bow_a, bow_a.perp(), bow_b, bow_b.perp()] {
        let d = delta.dot(axis);
        let separation = d.abs() - span(a, bow_a, axis) - span(b, bow_b, axis);
        if separation > 1. {
            return;
        }
        if separation > gap {
            gap = separation;
            normal = d.signum() * axis;
        }
    }
    // Clip the incident corner against the reference face. Parallel faces
    // share the midpoint of their overlapping edge instead.
    let tangent = normal.perp();
    let s = span(a, bow_a, tangent);
    let t = span(b, bow_b, tangent);
    let u = delta.dot(tangent);
    let vertex = |ship: &Ship, bow: Vec2| {
        let d = bow.dot(normal);
        let e = bow.perp().dot(normal);
        (d.abs() > 1e-4 && e.abs() > 1e-4).then(|| {
            0.5 * (ship.spec.length * d.signum() * bow.dot(tangent)
                + ship.spec.beam * e.signum() * bow.perp().dot(tangent))
        })
    };
    let point = if let Some(offset) = vertex(a, bow_a) {
        offset.clamp(u - t, u + t)
    } else if let Some(offset) = vertex(b, bow_b) {
        (u - offset).clamp(-s, s)
    } else {
        0.5 * ((-s).max(u - t) + s.min(u + t))
    };
    let arm_a = point;
    let arm_b = point - u;
    let relative = (b.velocity - a.velocity).xz().dot(normal) - b.heading_rate() * arm_b
        + a.heading_rate() * arm_a;
    let target = if gap > 0.35 {
        (0.35 - gap) / crate::STEP
    } else {
        (8. * (0.35 - gap)).min(1.)
    };
    if relative >= target {
        return;
    }
    let inverse = |ship: &Ship| {
        let m = ship.spec.displacement().recip();
        (m, m / (0.25 * ship.spec.length).powi(2))
    };
    let (ma, ia) = inverse(a);
    let (mb, ib) = inverse(b);
    let impulse = (target - relative) / (ma + mb + arm_a * arm_a * ia + arm_b * arm_b * ib);
    let kick = Vec3::new(normal.x, 0., normal.y) * impulse;
    a.velocity -= ma * kick;
    b.velocity += mb * kick;
    a.angular_velocity.y -= ia * arm_a * impulse;
    b.angular_velocity.y += ib * arm_b * impulse;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ShipSpec;
    use std::sync::Arc;

    #[test]
    fn glancing_blow_transfers_momentum_and_yaw_without_adding_energy() {
        let spec = Arc::new(ShipSpec::new(HullClass::Brig));
        let mut a = Ship::new(spec.clone(), Vec3::ZERO, 0.);
        let mut b = Ship::new(spec.clone(), Vec3::new(spec.beam + 0.35, 0., 8.), 0.);
        a.velocity = Vec3::new(3., 0.4, -2.);
        b.velocity = Vec3::new(-2., 0.1, -1.);
        let radius_sq = (spec.length * 0.25).powi(2);
        let momentum = |s: &Ship| s.position.cross(s.velocity).y + s.angular_velocity.y * radius_sq;
        let energy =
            |s: &Ship| s.velocity.length_squared() + radius_sq * s.angular_velocity.y.powi(2);
        let before = (
            a.velocity + b.velocity,
            momentum(&a) + momentum(&b),
            energy(&a) + energy(&b),
        );
        fender(&mut a, &mut b);
        assert_ne!(a.angular_velocity.y, 0.);
        assert!((a.velocity + b.velocity).distance(before.0) < 1e-5);
        assert!((momentum(&a) + momentum(&b) - before.1).abs() < 1e-4);
        assert!(energy(&a) + energy(&b) < before.2);
    }
}
