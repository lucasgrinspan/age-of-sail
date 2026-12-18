//! A small, moving, current-relative Fourier patch per *emitting* ship.
//! The linear equations permit superposition at probes. Keeping sources
//! separate lets each hull exclude its own pressure without subtracting
//! two large, almost equal fields.

use super::{
    Footprint, STRIDE,
    footprint::{Profile, ramp},
};
use crate::STEP;
use glam::{DVec2, Vec2, Vec3, Vec4};
use rustfft::{Fft, FftPlanner, num_complex::Complex32 as C};
use std::{
    f32::consts::{PI, TAU},
    sync::Arc,
};

const GRAVITY: f32 = 9.81;
const WIDTH: f32 = 224.;
pub(super) const RADIUS: f32 = WIDTH * 0.5;
const DT: f32 = STRIDE as f32 * STEP;
pub(super) const AFT: f32 = 38.;

fn attenuation(edge: f32, time: f32) -> f32 {
    (-18. * time * (1. - ramp(0., 0.14, edge)).powi(2)).exp()
}

struct Mode {
    pair: [usize; 2],
    pressure: f32,
    k: f32,
    cos: f32,
    sinc: f32,
    ramp: f32,
    decay: f32,
    damping: f32,
}

impl Mode {
    fn new(pair: [usize; 2], wave: Vec2, dx: f32) -> Self {
        let k = wave.length();
        let angle = (GRAVITY * k).sqrt() * DT;
        let gamma = 0.024 + k * (0.008 + 0.006 * k);
        // Invert the cubic assignment window sinc(k dx / 2)^4. Taper
        // unresolved forcing before the Nyquist limit to prevent aliasing.
        let compensate = |v: f32| {
            let x = v * dx * 0.5;
            if x == 0. { 1. } else { (x / x.sin()).powi(4) }
        };
        let pressure =
            (1. - ramp(0.648, 0.9, k * dx / PI)) * compensate(wave.x) * compensate(wave.y);
        let cos = angle.cos();
        Self {
            pair,
            pressure,
            k,
            cos,
            sinc: angle.sin() / angle,
            ramp: (cos - 1.) / (angle * angle),
            decay: (-gamma * DT).exp(),
            damping: 2. * gamma,
        }
    }

    // In current-relative coordinates, each real pressure mode obeys
    // h'' + 2 gamma h' + g |k| (h + p) = 0. Use the same linear-in-time
    // pressure integral and symmetric velocity damping as GpuPressure.
    #[inline]
    fn evolve(&self, state: &mut [C], forcing: &mut [C], norm: f32, reset: bool) {
        let [a, b] = self.pair;
        // Real fields packed as A+iB. The conjugate at -k is A-iB.
        let h0 = (state[a] + state[b].conj()) * norm;
        let v0 = (state[b].conj() - state[a]) * C::new(0., norm * self.decay);
        let p0 = (forcing[a] + forcing[b].conj()) * (norm * self.pressure);
        let p1 = (forcing[b].conj() - forcing[a]) * C::new(0., norm * self.pressure);
        let w2 = GRAVITY * self.k;
        let (h, v) = if reset {
            (-p1, C::default())
        } else {
            let delta = p1 - p0;
            let h =
                h0 + (h0 + p0) * (self.cos - 1.) + v0 * (DT * self.sinc) + delta * (self.sinc - 1.);
            let v = (v0 * self.cos + (delta * self.ramp - (h0 + p0) * self.sinc) * (w2 * DT))
                * self.decay;
            (h, v)
        };
        // The deep-water velocity potential decays as exp(|k| y) below
        // the surface, so phi = h' / |k|. Its gradient gives horizontal flow.
        let phi = v * self.k.recip();
        let acceleration = -(h + p1) * w2 - v * self.damping;
        state[a] = h + C::i() * v;
        state[b] = h.conj() + C::i() * v.conj();
        forcing[a] = phi + C::i() * acceleration;
        forcing[b] = phi.conj() + C::i() * acceleration.conj();
    }
}

/// All emitters share these tables and FFT plans. The cadence, physical
/// domain and propagation equations stay fixed for every fleet size.
pub(super) struct Solver {
    n: usize,
    scale: f32,
    modes: Vec<Mode>,
    excluded: Vec<usize>,
    absorb: Vec<f32>,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
}

impl Solver {
    pub(super) fn new(ships: usize) -> Self {
        let n: usize = match ships {
            0..=512 => 112,
            513..=1024 => 96,
            1025..=2048 => 72,
            _ => 56,
        };
        let dx = WIDTH / n as f32;
        let mut planner = FftPlanner::new();
        let mut modes = Vec::with_capacity(n * n / 2);
        let mut excluded = Vec::new();
        let mut absorb = Vec::with_capacity(n * n);
        for z in 0..n {
            for x in 0..n {
                // Dampen both elevation and velocity through a sponge layer.
                let edge = x.min(n - x).min(z.min(n - z)) as f32 / n as f32;
                absorb.push(attenuation(edge, DT));
                let a = z * n + x;
                let b = ((n - z) % n) * n + (n - x) % n;
                let wave = Vec2::new(x.min(n - x) as f32, z.min(n - z) as f32) * (TAU / WIDTH);
                if a == b || wave.length() >= PI / dx {
                    // No net change of volume, and no half-cell Nyquist modes.
                    excluded.push(a);
                } else if a < b {
                    modes.push(Mode::new([a, b], wave, dx));
                }
            }
        }
        Self {
            n,
            scale: dx.recip(),
            modes,
            excluded,
            absorb,
            forward: planner.plan_fft_forward(n),
            inverse: planner.plan_fft_inverse(n),
        }
    }

    pub(super) fn scratch(&self) -> Scratch {
        Scratch {
            temp: vec![
                C::default();
                self.forward
                    .get_inplace_scratch_len()
                    .max(self.inverse.get_inplace_scratch_len())
            ],
            planes: vec![C::default(); self.n * self.n * 2],
            transpose: vec![C::default(); self.n * self.n * 2],
        }
    }

    pub(super) fn allocate(&self) -> Patch {
        Patch {
            grid: vec![Vec4::ZERO; self.n * self.n],
            pressure: vec![0.; self.n * self.n],
            cell: None,
            center: Vec2::ZERO,
            window_center: Vec2::ZERO,
            tick: 0,
            age: 0.,
        }
    }
}

pub(super) struct Scratch {
    temp: Vec<C>,
    planes: Vec<C>,
    transpose: Vec<C>,
}

impl Scratch {
    // Leave the spectra transposed. The radial response is independent of
    // axis order and the inverse performs the second transpose.
    fn transform(&mut self, fft: &dyn Fft<f32>) {
        let n = fft.len();
        fft.process_with_scratch(&mut self.planes, &mut self.temp);
        for (plane, flipped) in self
            .planes
            .chunks_exact(n * n)
            .zip(self.transpose.chunks_exact_mut(n * n))
        {
            for (j, line) in plane.chunks_exact(n).enumerate() {
                for (i, &v) in line.iter().enumerate() {
                    flipped[i * n + j] = v;
                }
            }
        }
        fft.process_with_scratch(&mut self.transpose, &mut self.temp);
        std::mem::swap(&mut self.planes, &mut self.transpose);
    }
}

pub(super) struct Patch {
    grid: Vec<Vec4>, // h, upward velocity, surface potential, upward acceleration
    pressure: Vec<f32>,
    cell: Option<DVec2>, // absolute current-relative centre, in whole lattice cells
    pub(super) center: Vec2, // cached local XZ for hull probes
    window_center: Vec2, // continuous pose at the hull tick
    tick: u64,
    age: f32,
}

impl Patch {
    pub(super) fn rebase(&mut self, shift: DVec2) {
        // No propagation or new hull observation on a coordinate change.
        self.center = (self.center.as_dvec2() + shift).as_vec2();
        self.window_center = (self.window_center.as_dvec2() + shift).as_vec2();
    }

    pub(super) fn update(
        &mut self,
        solver: &Solver,
        scratch: &mut Scratch,
        profile: &Profile,
        source: Footprint,
        frame: DVec2,
        tick: u64,
    ) {
        let n = solver.n;
        let scale = f64::from(n as u32) / f64::from(WIDTH);
        // Put more room astern. Every move is a translation by whole
        // cells in the water frame, including during a tangent-plane rebase.
        let position = source.center.as_dvec2() + frame;
        let cell = ((position - source.forward.as_dvec2() * f64::from(AFT)) * scale).round();
        let delta = cell - self.cell.unwrap_or(cell);
        let reset = self.cell.is_none() || delta.abs().max_element() >= n as f64 * 0.15;
        self.cell = Some(cell);
        self.tick = tick;
        let (state, forcing) = scratch.planes.split_at_mut(n * n);
        if reset {
            scratch.planes.fill(C::default());
        } else {
            // Translate into an empty border. Neither the FFT nor a sudden
            // change of course may bring an outgoing wave back at the bow.
            let d = delta.as_ivec2();
            let first = (-d.x).max(0) as usize;
            let end = n - d.x.max(0) as usize;
            for z in 0..n {
                let old_z = z as i32 + d.y;
                let row = z * n;
                if old_z < 0 || old_z >= n as i32 {
                    state[row..row + n].fill(C::default());
                    forcing[row..row + n].fill(C::default());
                    continue;
                }
                let old = old_z as usize * n + d.x.max(0) as usize;
                state[row..row + first].fill(C::default());
                forcing[row..row + first].fill(C::default());
                state[row + end..row + n].fill(C::default());
                forcing[row + end..row + n].fill(C::default());
                for x in first..end {
                    let i = old + x - first;
                    // Complete absorption over the previous interval.
                    // A probe observes the same decay at its fractional
                    // time, avoiding stair steps when crossing the sponge.
                    let v = self.grid[i] * solver.absorb[i];
                    state[row + x] = C::new(v.x, v.y);
                    forcing[row + x] = C::new(self.pressure[i], 0.);
                }
            }
        }
        self.pressure.fill(0.);
        let offset = (position - cell / scale).as_vec2();
        profile.deposit(source, offset, solver.scale, n, &mut self.pressure);
        let (_, forcing) = scratch.planes.split_at_mut(n * n);
        for (c, &head) in forcing.iter_mut().zip(&self.pressure) {
            c.im = head;
        }
        scratch.transform(solver.forward.as_ref());
        let (state, forcing) = scratch.planes.split_at_mut(n * n);
        for &i in &solver.excluded {
            state[i] = C::default();
            forcing[i] = C::default();
        }
        let norm = 0.5 / (n * n) as f32;
        for mode in &solver.modes {
            mode.evolve(state, forcing, norm, reset);
        }
        scratch.transform(solver.inverse.as_ref());
        let (state, other) = scratch.planes.split_at(n * n);
        for ((out, &a), &b) in self.grid.iter_mut().zip(state).zip(other) {
            *out = Vec4::new(a.re, a.im, b.re, b.im);
        }
    }

    pub(super) fn align(
        &mut self,
        solver: &Solver,
        frame: DVec2,
        tick: u64,
        window_center: Vec2,
    ) -> bool {
        let Some(cell) = self.cell else {
            return false;
        };
        self.center = (cell * (f64::from(WIDTH) / solver.n as f64) - frame).as_vec2();
        self.window_center = window_center;
        self.age = tick.saturating_sub(self.tick) as f32 * STEP;
        true
    }

    pub(super) fn sample(&self, solver: &Solver, point: Vec2) -> Disturbance {
        let n = solver.n;
        let q = (point - self.center) * solver.scale + Vec2::splat(n as f32 * 0.5);
        let cell = q.floor();
        let f = q - cell;
        let x = cell.x as usize;
        let z = cell.y as usize;
        if x < 1 || z < 1 || x >= n - 2 || z >= n - 2 || self.cell.is_none() {
            return Disturbance::default();
        }
        let rows = [z - 1, z, z + 1, z + 2].map(|j| {
            let i = j * n + x;
            [
                self.grid[i - 1],
                self.grid[i],
                self.grid[i + 1],
                self.grid[i + 2],
            ]
        });
        let values = rows.map(|row| cubic(row, f.x));
        let slopes = rows.map(|row| derivative(row, f.x));
        let a = cubic(values, f.y);
        let dx = cubic(slopes, f.y) * solver.scale;
        let dz = derivative(values, f.y) * solver.scale;

        // Predict in material coordinates at the 60 Hz hull tick. Away
        // from the source, phi' = -g h and h''' = g Laplacian(phi) to
        // leading order. Extrapolate elevation through cubic order and
        // velocity through quadratic order using only past observations.
        let laplacian = |i: usize, j: usize| {
            rows[j - 1][i].z + rows[j + 1][i].z + rows[j][i - 1].z + rows[j][i + 1].z
                - 4. * rows[j][i].z
        };
        let lap = |j| (1. - f.x) * laplacian(1, j) + f.x * laplacian(2, j);
        let jerk = GRAVITY * solver.scale.powi(2) * ((1. - f.y) * lap(1) + f.y * lap(2));
        let dt = self.age;
        let height = a.x + dt * (a.y + dt * (0.5 * a.w + dt * jerk / 6.));
        let vertical = a.y + dt * (a.w + 0.5 * dt * jerk);
        let horizontal = |d: Vec4| d.z - GRAVITY * dt * (d.x + 0.5 * dt * d.y);
        let slope = |d: Vec4| d.x + dt * (d.y + 0.5 * dt * d.w);
        let edge = 0.5 - (point - self.center).abs().max_element() / WIDTH;
        let view = 0.5 - (point - self.window_center).abs().max_element() / WIDTH;
        let window = if edge < 0.14 || view < 0.13 {
            attenuation(edge, dt) * ramp(2. / n as f32, 0.065, edge) * ramp(0.055, 0.13, view)
        } else {
            1.
        };
        Disturbance {
            height: height * window,
            velocity: Vec3::new(horizontal(dx), vertical, horizontal(dz)) * window,
            gradient: Vec2::new(slope(dx), slope(dz)) * window,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Disturbance {
    pub height: f32,
    pub velocity: Vec3,
    pub gradient: Vec2,
}

#[inline]
fn cubic([a, b, c, d]: [Vec4; 4], t: f32) -> Vec4 {
    b + 0.5 * t * ((c - a) + t * (2. * a - 5. * b + 4. * c - d + t * (d - a + 3. * (b - c))))
}

#[inline]
fn derivative([a, b, c, d]: [Vec4; 4], t: f32) -> Vec4 {
    0.5 * (c - a) + t * (2. * a - 5. * b + 4. * c - d + 1.5 * t * (d - a + 3. * (b - c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_a_patch_fades_energy_without_a_wrap_or_keyframe_step() {
        let speed = 10.;
        let profile = Profile::new(29., 8.2);
        for count in [2, 1024, 2048, 4096] {
            let solver = Solver::new(count);
            let mut field = solver.allocate();
            let mut scratch = solver.scratch();
            let mut prev = Disturbance::default();
            let mut prev_delta = Vec3::ZERO;
            let mut max_height = 0_f32;
            let mut jump = Vec2::ZERO;
            let mut residual = 0_f32;
            // Watch a fixed parcel as the ship moves away, switch off
            // forcing, then carry the grid over one full patch width.
            for i in 0..4500 {
                let x = i as f32 * STEP * speed - 300.;
                let source = Footprint {
                    center: Vec2::X * x,
                    forward: Vec2::X,
                    length: 29.,
                    beam: 8.2,
                    speed: if x < 175. { speed } else { 0. },
                    impact: 0.,
                    wet: Vec4::ONE,
                };
                if i % STRIDE == 0 {
                    field.update(
                        &solver,
                        &mut scratch,
                        &profile,
                        source,
                        DVec2::ZERO,
                        i as u64,
                    );
                }
                field.align(
                    &solver,
                    DVec2::ZERO,
                    i as u64,
                    source.center - source.forward * AFT,
                );
                let sample = field.sample(&solver, Vec2::new(0., 11.));
                let delta = sample.velocity - prev.velocity;
                if (65.0..120.).contains(&x) {
                    max_height = max_height.max(sample.height.abs());
                }
                if (120.0..155.).contains(&x) {
                    jump = jump.max(Vec2::new(
                        (sample.height - prev.height).abs(),
                        (delta - prev_delta).length(),
                    ));
                }
                if x > 155. {
                    assert_eq!(sample.height, 0.);
                    assert_eq!(sample.velocity, Vec3::ZERO);
                }
                if x > 400. {
                    residual = residual.max(field.sample(&solver, source.center).height.abs());
                }
                prev = sample;
                prev_delta = delta;
            }
            println!(
                "Grid {}, core peak {:.3}, fringe step and velocity second difference {:?}, residual {:.5}",
                solver.n, max_height, jump, residual
            );
            assert!(max_height > 0.04);
            assert!(jump.x < 0.006 && jump.y < 0.02);
            assert!(residual < 0.01);
        }
    }

    #[test]
    fn a_steady_wake_has_downwave_orbits_and_the_expected_frequency() {
        let solver = Solver::new(2);
        let mut field = solver.allocate();
        let mut scratch = solver.scratch();
        let profile = Profile::new(29., 8.2);
        let speed = 7.;
        let source = |i: usize| Footprint {
            center: Vec2::X * (i as f32 * STEP * speed),
            forward: Vec2::X,
            length: 29.,
            beam: 8.2,
            speed,
            impact: 0.,
            wet: Vec4::ONE,
        };
        let ticks = 2400;
        for i in (0..=ticks).step_by(STRIDE) {
            field.update(
                &solver,
                &mut scratch,
                &profile,
                source(i),
                DVec2::ZERO,
                i as u64,
            );
        }
        let center = source(ticks).center;
        field.align(&solver, DVec2::ZERO, ticks as u64, center - Vec2::X * AFT);
        let mut heights = 0.;
        let mut orbit = 0.;
        let mut flux = 0.;
        let mut difference = 0.;
        let mut crossings = Vec::new();
        let mut last = 0.;
        for j in 0..880 {
            let d = 25. + 0.1 * j as f32;
            let p = center - Vec2::X * d;
            let wave = field.sample(&solver, p);
            if last < 0. && wave.height >= 0. {
                crossings.push(d - 0.1 * wave.height / (wave.height - last));
            }
            last = wave.height;
            // A steady pattern translates at the speed of the ship.
            heights += wave.height * wave.height;
            orbit += wave.height * wave.velocity.x;
            flux += wave.velocity.y.powi(2);
            difference += (wave.velocity.y + speed * wave.gradient.x).powi(2);
        }
        let expected = TAU * speed * speed / GRAVITY;
        assert!(crossings.len() >= 2);
        let measured = crossings[crossings.len() - 1] - crossings[crossings.len() - 2];
        println!(
            "Wavelength {measured:.2} m vs {expected:.2} m, downwave orbit {:.3}, relative vertical error {:.3}",
            orbit / heights,
            (difference / flux).sqrt()
        );
        assert!((measured / expected - 1.).abs() < 0.12);
        assert!(orbit / heights > 0.5 && difference / flux < 0.10);
    }
}
