//! Incident elevation and flow sampled in the transition strip.
//! Stagger the more expensive inverse spectral probes in time. Predict
//! the Eulerian level from the kinematic condition between observations.
use super::{SIZE, STEP_M};
use crate::{Flow, Ocean, STEP, ambient};
use glam::{IVec2, Vec2, Vec3};

const SKIP: i32 = 4;
const RING: usize = SIZE / SKIP as usize + 2;
const EVERY: u64 = 6;

#[derive(Clone, Copy, Default)]
struct Incident {
    tag: Option<IVec2>,
    wanted: bool,
    tick: u64,
    velocity: Vec2,
    surface: f32,
    slope: f32,
    value: Vec3,
}

pub(super) struct Boundary {
    data: Vec<Incident>,
    requested: Vec<IVec2>,
}

impl Default for Boundary {
    fn default() -> Self {
        Self {
            data: vec![Incident::default(); RING * RING],
            requested: Vec::new(),
        }
    }
}

fn id(p: IVec2) -> usize {
    p.x.rem_euclid(RING as i32) as usize + RING * p.y.rem_euclid(RING as i32) as usize
}

fn weights(p: IVec2) -> [(IVec2, f32); 4] {
    let k: IVec2 = p >> SKIP.trailing_zeros();
    let v = ((p - k * SKIP).as_vec2() + 0.5) / (SKIP as f32);
    [
        (k, (1. - v.x) * (1. - v.y)),
        (k + IVec2::X, v.x * (1. - v.y)),
        (k + IVec2::Y, (1. - v.x) * v.y),
        (k + IVec2::ONE, v.x * v.y),
    ]
}

impl Boundary {
    pub fn begin(&mut self) {
        for p in self.requested.drain(..) {
            self.data[id(p)].wanted = false;
        }
    }
    pub fn require(&mut self, p: IVec2) {
        for (q, _) in weights(p) {
            let v = &mut self.data[id(q)];
            if !v.wanted {
                v.wanted = true;
                self.requested.push(q);
            }
        }
    }
    pub fn refresh(&mut self, tick: u64, ocean: &Ocean, flow: Flow) {
        for &q in &self.requested {
            let i = id(q);
            let item = &mut self.data[i];
            let phase = (3 * q.x + q.y).rem_euclid(EVERY as i32) as u64;
            if tick % EVERY == phase || item.tag != Some(q) || tick - item.tick >= EVERY {
                let p = (q * SKIP).as_vec2() * STEP_M + flow.offset;
                let s = ambient(ocean, p, Some(flow));
                item.tag = Some(q);
                item.tick = tick;
                item.velocity = Vec2::new(s.velocity.x, s.velocity.z);
                item.slope = s.velocity.dot(s.normal) / s.normal.y.max(0.32);
                item.surface = s.height;
            }
            let dt = (tick - item.tick) as f32 * STEP;
            item.value = Vec3::new(
                item.velocity.x,
                item.surface + item.slope * dt,
                item.velocity.y,
            );
        }
    }
    pub fn at(&self, p: IVec2, tide: f32) -> Vec3 {
        let mut total = Vec3::ZERO;
        for (q, w) in weights(p) {
            let t = self.data[id(q)];
            if t.wanted && t.tag == Some(q) {
                total += t.value * w;
            } else {
                total.y += tide * w;
            }
        }
        total
    }
}
