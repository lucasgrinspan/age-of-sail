//! Optional headless interaction between vessels through dispersive gravity
//! waves. Enable via [`Simulation::set_wakes`](crate::Simulation::set_wakes).
//! No GPU readback, camera or special handling for the player is involved.

mod footprint;
mod solver;

use crate::{Ocean, Ship};
pub use footprint::Footprint;
use footprint::Profile;
use glam::{DVec2, Vec2, Vec3, Vec3Swizzles};
use rayon::prelude::*;
use solver::{Disturbance, Patch, RADIUS, Scratch, Solver};
use vessel::WaterSample;

const STRIDE: usize = 8;
const CELL: f32 = RADIUS + 32.;

#[derive(Default)]
pub(super) struct Wakes {
    active: bool,
    fleet: Option<Box<Fleet>>,
}

impl Wakes {
    pub(super) fn set(&mut self, enabled: bool, ships: &[Ship]) {
        if enabled == self.active {
            return;
        }
        self.active = enabled;
        self.fleet = (enabled && ships.len() > 1).then(|| Box::new(Fleet::new(ships)));
    }

    pub(super) fn enabled(&self) -> bool {
        self.active
    }

    pub(super) fn advance(&mut self, ships: &[Ship], ocean: &Ocean, tick: u64) {
        if let Some(fleet) = &mut self.fleet {
            fleet.advance(ships, ocean, tick);
        }
    }

    pub(super) fn align(&mut self, ships: &[Ship], ocean: &Ocean, tick: u64) {
        if let Some(fleet) = &mut self.fleet {
            fleet.align(ships, ocean.origin() - ocean.drift(), tick);
        }
    }

    pub(super) fn rebase(&mut self, shift: DVec2) {
        if let Some(fleet) = &mut self.fleet {
            for patch in &mut fleet.patches {
                patch.rebase(shift);
            }
        }
    }

    /// A general point can be anywhere, including outside the receiving
    /// ship's neighbourhood. Hull quadrature uses the local index below.
    pub(super) fn add_at(&self, target: usize, point: Vec2, water: WaterSample) -> WaterSample {
        let Some(fleet) = &self.fleet else {
            return water;
        };
        let mut total = Disturbance::default();
        for (other, patch) in fleet.patches.iter().enumerate() {
            if other != target && (point - patch.center).abs().max_element() < RADIUS {
                total.add(patch.sample(&fleet.solver, point));
            }
        }
        total.combine(water)
    }

    #[inline]
    pub(super) fn at_hull(&self, target: usize, point: Vec2, water: WaterSample) -> WaterSample {
        let Some(fleet) = &self.fleet else {
            return water;
        };
        let nearby = &fleet.nearby[target];
        if nearby.is_empty() {
            return water;
        }
        let mut total = Disturbance::default();
        for &id in nearby {
            total.add(fleet.patches[id].sample(&fleet.solver, point));
        }
        total.combine(water)
    }
}

impl Disturbance {
    fn add(&mut self, other: Self) {
        self.height += other.height;
        self.velocity += other.velocity;
        self.gradient += other.gradient;
    }

    fn combine(self, water: WaterSample) -> WaterSample {
        // Sum physical slopes before normalization. This form avoids
        // dividing by the small normal.y near a folding ocean crest.
        let n = water.normal;
        let normal = if self.gradient == Vec2::ZERO {
            n
        } else {
            (n - n.y * Vec3::new(self.gradient.x, 0., self.gradient.y)).normalize()
        };
        WaterSample {
            height: water.height + self.height,
            velocity: water.velocity + self.velocity,
            normal,
        }
    }
}

struct Fleet {
    solver: Solver,
    profiles: Vec<Profile>,
    profile_ids: Vec<usize>,
    patches: Vec<Patch>,
    work: Vec<Scratch>,
    cells: Vec<(i32, i32, usize)>,
    nearby: Vec<Vec<usize>>,
}

impl Fleet {
    fn new(ships: &[Ship]) -> Self {
        let count = ships.len();
        let solver = Solver::new(count);
        let mut profiles = Vec::<Profile>::new();
        let profile_ids = ships
            .iter()
            .map(|s| {
                let l = s.spec.length;
                let b = s.spec.beam;
                profiles
                    .iter()
                    .position(|p| p.length == l && p.beam == b)
                    .unwrap_or_else(|| {
                        profiles.push(Profile::new(l, b));
                        profiles.len() - 1
                    })
            })
            .collect();
        let workers = if count < 48 {
            1
        } else {
            count.div_ceil(STRIDE).min(16)
        };
        Self {
            profiles,
            profile_ids,
            patches: (0..count).map(|_| solver.allocate()).collect(),
            work: (0..workers).map(|_| solver.scratch()).collect(),
            cells: Vec::with_capacity(count),
            nearby: (0..count).map(|_| Vec::with_capacity(12)).collect(),
            solver,
        }
    }

    fn advance(&mut self, ships: &[Ship], ocean: &Ocean, tick: u64) {
        // Spread transforms across ticks, independently of camera, distance
        // and worker count. Source observations happen before any hull moves.
        let frame = ocean.origin() - ocean.drift();
        let phase = (tick % STRIDE as u64) as usize;
        let batch = ships.len().div_ceil(STRIDE * self.work.len()) * STRIDE;
        let run = |(i, (chunk, scratch)): (usize, (&mut [Patch], &mut Scratch))| {
            for j in (phase..chunk.len()).step_by(STRIDE) {
                let id = i * batch + j;
                let s = &ships[id];
                let stamp = Footprint::new(s, s.position, s.orientation, ocean);
                let profile = &self.profiles[self.profile_ids[id]];
                chunk[j].update(&self.solver, scratch, profile, stamp, frame, tick);
            }
        };
        if self.work.len() == 1 {
            run((0, (&mut self.patches, &mut self.work[0])));
        } else {
            self.patches
                .par_chunks_mut(batch)
                .zip(&mut self.work)
                .enumerate()
                .for_each(run);
        }
    }

    fn align(&mut self, ships: &[Ship], frame: DVec2, tick: u64) {
        // A query at any station of the receiving hull must see every
        // overlapping patch. Keep accumulation in ship ID order, even when
        // moving a chart boundary sends neighbours to different cells.
        let cell = |p: Vec2| (p / CELL).floor().as_ivec2();
        self.cells.clear();
        for (i, patch) in self.patches.iter_mut().enumerate() {
            let forward = ships[i].forward().xz().normalize_or(Vec2::NEG_Y);
            let window = ships[i].position.xz() - forward * solver::AFT;
            if patch.align(&self.solver, frame, tick, window) {
                let c = cell(patch.center);
                self.cells.push((c.x, c.y, i));
            }
        }
        self.cells.sort_unstable();
        for (id, ship) in ships.iter().enumerate() {
            let p = ship.position.xz();
            let c = cell(p);
            let reach = RADIUS + 0.5 * ship.spec.length.hypot(ship.spec.beam);
            let span = (reach / CELL).ceil() as i32;
            let near = &mut self.nearby[id];
            near.clear();
            for x in c.x - span..=c.x + span {
                let first = self
                    .cells
                    .partition_point(|&(a, b, _)| (a, b) < (x, c.y - span));
                for &(a, b, other) in &self.cells[first..] {
                    if a != x || b > c.y + span {
                        break;
                    }
                    if id != other && (self.patches[other].center - p).abs().max_element() < reach {
                        near.push(other);
                    }
                }
            }
            near.sort_unstable();
        }
    }
}
