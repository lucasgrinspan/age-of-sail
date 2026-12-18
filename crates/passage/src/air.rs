//! Resolved inter-ship wind wakes. Emit a compact parcel of momentum from
//! the *previous* sail loads, before any ship is allowed to move. Work in
//! coordinates travelling with the regional wind. There the parcels stay
//! in their original bins through manoeuvres, origin shifts, even fronts.
//! Only local gust and downwash corrections displace a parcel within a bin.
use crate::{HZ, Ocean, STEP, Ship};
use glam::{DVec2, I64Vec2, Vec2, Vec3, Vec3Swizzles};
use rayon::prelude::*;
use std::collections::{HashMap, VecDeque};

const AIR_DENSITY: f32 = 1.225;
const EMIT: u64 = HZ / 5;
const PROBE: u64 = HZ / 10;
const LIFE: u64 = 18 * HZ;
const CELL: f64 = 96.;
const MAX_DRIFT: f32 = 14.;
// Compact 3D kernel c (1 - r² / 17)^6, zero beyond sqrt(17).
// c = Gamma(8.5) / [Gamma(7) (17 pi)^1.5]. Each axis has unit variance.
const C: f32 = 0.049_941_707;
const CUT: f32 = 17.;
fn kernel(r2: f32) -> f32 {
    let x = (1. - r2 / CUT).max(0.);
    let cube = x * x * x;
    cube * cube
}

fn bin(p: DVec2) -> I64Vec2 {
    (p / CELL).floor().as_i64vec2()
}

struct Parcel {
    source: usize,
    start: u64,
    // Displacement relative to air bin, vertical centre above sea level.
    center: Vec2,
    height: f32,
    // Stored in axes along apparent wind, across it, and vertical.
    axis: Vec2,
    variance: Vec3,
    impulse: Vec2,
    drift: Vec2,
    travel: f32,
    range: f32,
}

impl Parcel {
    fn release(source: usize, ship: &Ship, gust: Vec2, start: u64) -> Option<Self> {
        let apparent = ship.apparent_wind.xz();
        let travel = apparent.length();
        if travel < 0.15 {
            return None;
        }
        let axis = apparent / travel;
        let mast = ship.spec.masts.iter().map(|m| m.height).fold(0., f32::max);
        let mut force = Vec2::ZERO;
        let mut weight = 0.;
        let mut first = Vec3::ZERO;
        let mut second = Vec3::ZERO;
        for (i, sail) in ship.sails.iter().enumerate() {
            let load = sail.force.xz();
            let w = load.length();
            if w < 0.1 {
                continue;
            }
            let arm = ship.sail_load(i).unwrap().arm;
            let p = Vec3::new(axis.dot(arm.xz()), axis.perp_dot(arm.xz()), arm.y);
            weight += w;
            force += load;
            first += w * p;
            second += w * p * p;
        }
        if weight < 1. {
            return None;
        }
        // Moment-match a single equivalent source to the loaded panels.
        // The beam and mast terms represent the extent of each panel.
        let mean = first / weight;
        let arm = axis * mean.x + axis.perp() * mean.y;
        let beam = ship.spec.beam;
        let width = Vec3::new(0.44 * beam, 0.44 * beam, 0.096 * mast).max(Vec3::ONE);
        let variance = width * width + (second / weight - mean * mean).max(Vec3::ZERO);
        // Drag gives the streamwise momentum deficit. Keep a fraction of
        // lift for the deflected wake after near-field pressure recovery.
        // The game's extra longitudinal acceleration is deliberately absent.
        let axial = axis * axis.dot(force);
        let rate = -(axis * axis.dot(force).max(0.) + 0.26 * (force - axial)) / AIR_DENSITY;
        // Convect at a fraction of the initial centreline perturbation.
        let section = (variance.y * variance.z).sqrt() * std::f32::consts::TAU;
        let slip = rate * (0.36 / (section * travel).max(1.));
        Some(Self {
            source,
            start,
            center: ship.position.xz() + arm,
            height: ship.position.y + mean.z,
            axis,
            variance,
            impulse: rate * (EMIT as f32 * STEP),
            drift: (gust + slip).clamp_length_max(MAX_DRIFT / 3.5),
            travel,
            range: (5.5 * mast).clamp(40., 235.),
        })
    }

    fn sample(&self, tick: u64, reference: Vec2, rig: &mut Receiver) {
        let age = (tick - self.start) as f32 * STEP;
        let distance = self.travel * age;
        if distance >= self.range || tick - self.start >= LIFE {
            return;
        }
        // Reject unseen rigs before evaluating the anisotropic kernel.
        let mut d = reference - self.center;
        let mix = distance * distance;
        let lateral = self.variance.x.max(self.variance.y) + 0.01 * mix;
        let reserve = rig.radius + MAX_DRIFT;
        if d.length_squared() > 2. * (lateral * CUT + reserve * reserve) {
            return;
        }
        d -= self.drift * (age / (1. + age / 3.5));
        if d.length_squared() > ((lateral * CUT).sqrt() + rig.radius).powi(2) {
            return;
        }
        let spread = self.variance + mix * Vec3::new(0.0064, 0.01, 0.0036);
        let inv = spread.recip();
        let norm = (inv.x * inv.y * inv.z).sqrt();
        let taper = (1. - (distance / self.range).powi(2))
            * (1. - (age * (HZ as f32 / LIFE as f32)).powi(4));
        let wind = self.impulse * (C * norm * taper * taper);
        for (p, delta) in rig.sails.iter().zip(&mut rig.target) {
            let v = d + p.xz();
            let r2 = self.axis.dot(v).powi(2) * inv.x + self.axis.perp_dot(v).powi(2) * inv.y;
            if r2 < CUT {
                // A mirror image keeps momentum out of the half-space
                // under the water. Clip a submerged receiver to the surface.
                let y = p.y.max(0.);
                let k = kernel(r2 + (y - self.height).powi(2) * inv.z)
                    + kernel(r2 + (y + self.height).powi(2) * inv.z);
                *delta += wind * k;
            }
        }
    }
}

struct Receiver {
    sails: Vec<Vec3>,
    radius: f32,
    target: Vec<Vec2>,
    offsets: Vec<Vec2>,
    mean: Vec2,
    active: bool,
}

impl Receiver {
    fn new(ship: &Ship) -> Self {
        Self {
            sails: vec![Vec3::ZERO; ship.sails.len()],
            radius: 0.,
            target: vec![Vec2::ZERO; ship.sails.len()],
            offsets: vec![Vec2::ZERO; ship.sails.len()],
            mean: Vec2::ZERO,
            active: false,
        }
    }

    fn locate(&mut self, ship: &Ship) {
        self.target.fill(Vec2::ZERO);
        let mut r2 = 0_f32;
        for (i, p) in self.sails.iter_mut().enumerate() {
            let arm = ship.sail_load(i).unwrap().arm;
            *p = arm + Vec3::Y * ship.position.y;
            r2 = r2.max(arm.xz().length_squared());
        }
        self.radius = r2.sqrt();
    }

    fn limit(&mut self, ship: &Ship) {
        // Saturate overlapping plumes smoothly. An almost co-moving ship
        // can still encounter a cross-flow large enough to back a sail.
        let limit = ship.apparent_wind.xz().length() * 0.7 + 1.5;
        for v in &mut self.target {
            let scale = 1. / (1. + v.length_squared() / (limit * limit)).sqrt();
            *v *= scale;
        }
    }

    fn integrate(&mut self, ship: &Ship) {
        // Blend the 10 Hz sampled field at the 60 Hz crew rate. Use the
        // area-weighted local wind for the pennant and for hull windage.
        let mut average = Vec2::ZERO;
        let mut area = 0.;
        let mut peak = 0_f32;
        for (i, offset) in self.offsets.iter_mut().enumerate() {
            *offset = (*offset + self.mean).lerp(self.target[i], 0.16);
            let w = ship.spec.sails[i].area;
            average += *offset * w;
            area += w;
            peak = peak.max(offset.length_squared());
        }
        self.active = peak >= 0.000_001_f32.powi(2);
        self.mean = if self.active {
            average / area.max(1.)
        } else {
            Vec2::ZERO
        };
        for offset in &mut self.offsets {
            *offset -= self.mean;
        }
    }
}

#[derive(Default)]
pub(super) struct Air {
    enabled: bool,
    bins: HashMap<I64Vec2, VecDeque<Parcel>>,
    receivers: Vec<Receiver>,
    support: f64,
}

impl Air {
    pub fn set(&mut self, enabled: bool, ships: &[Ship]) {
        if self.enabled != enabled {
            *self = Self {
                enabled,
                ..Self::default()
            };
            if enabled && ships.len() > 1 {
                self.receivers = ships.iter().map(Receiver::new).collect();
            }
        }
    }
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn sample(&self, id: usize) -> (Vec2, &[Vec2]) {
        if let Some(r) = self.receivers.get(id).filter(|r| r.active) {
            (r.mean, &r.offsets)
        } else {
            (Vec2::ZERO, &[])
        }
    }

    pub fn update(&mut self, ships: &[Ship], ocean: &Ocean, tick: u64) {
        if self.receivers.is_empty() {
            return;
        }
        if tick.is_multiple_of(HZ) {
            self.bins.retain(|_, history| {
                while history.front().is_some_and(|p| p.start + LIFE <= tick) {
                    history.pop_front();
                }
                !history.is_empty()
            });
        }
        let origin = ocean.origin() - ocean.wind_drift();
        let mean = ((ocean.drifts_after(STEP).1 - ocean.wind_drift()) / f64::from(STEP)).as_vec2();
        for id in (tick as usize % EMIT as usize..ships.len()).step_by(EMIT as usize) {
            let ship = &ships[id];
            let gust = ocean.weather(ship.position.xz()).wind - mean;
            if let Some(mut parcel) = Parcel::release(id, ship, gust, tick) {
                let pos = origin + parcel.center.as_dvec2();
                let cell = bin(pos);
                parcel.center = (pos - cell.as_dvec2() * CELL).as_vec2();
                let max_var =
                    parcel.variance.x.max(parcel.variance.y) + 0.01 * parcel.range.powi(2);
                self.support = self
                    .support
                    .max(f64::from(MAX_DRIFT + (CUT * max_var).sqrt()));
                self.bins.entry(cell).or_default().push_back(parcel);
            }
        }
        let receive = |(id, rig): (usize, &mut Receiver)| {
            if (tick + id as u64).is_multiple_of(PROBE) {
                let ship = &ships[id];
                rig.locate(ship);
                let pos = origin + ship.position.xz().as_dvec2();
                let extent = DVec2::splat(self.support + f64::from(rig.radius));
                let a = bin(pos - extent);
                let b = bin(pos + extent);
                // A fixed cell order and chronological insertion order make
                // results independent of hash seeds and physics scheduling.
                for y in a.y..=b.y {
                    for x in a.x..=b.x {
                        let cell = I64Vec2::new(x, y);
                        if let Some(history) = self.bins.get(&cell) {
                            let reference = (pos - cell.as_dvec2() * CELL).as_vec2();
                            for p in history {
                                if p.source != id {
                                    p.sample(tick, reference, rig);
                                }
                            }
                        }
                    }
                }
                rig.limit(ship);
            }
            rig.integrate(&ships[id]);
        };
        if self.receivers.len() >= 72 {
            self.receivers
                .par_iter_mut()
                .enumerate()
                .with_min_len(24)
                .for_each(receive);
        } else {
            self.receivers.iter_mut().enumerate().for_each(receive);
        }
    }
}
