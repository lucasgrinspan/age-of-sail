//! Steady one-way propagation of a directional incident family. Factor out
//! the offshore carrier exp(i k·x) and march its complex envelope through
//! the chart. This retains phase, diffraction around a headland and island
//! shadows, with no domain spin-up or time step restriction.

use glam::{Vec2, Vec3, Vec4};
use rustfft::{Fft, FftPlanner, num_complex::Complex32 as C};
use std::{
    f32::consts::{PI, TAU},
    sync::Arc,
};

pub(super) const SIDE: usize = 256;
pub(super) const DEPTH: usize = 2 * SIDE;
const CELLS: usize = SIDE * SIDE;
const ANGLES: usize = 24;
pub(super) const LEVELS: usize = 5;
pub(super) const TIDE_INTERVAL: f32 = 1.25;
// Signed fixed point gives 80 levels per unit and exact identity. At
// five tide levels, a whole 24 × 4 direction/period bank occupies 60 MiB.
type Response = [Vec<[i8; 2]>; LENGTHS.len()];
const SCALE: f32 = 80.;
// Deep-water wavelengths in metres. The carrier is evaluated separately
// from its envelope, so the grid only has to resolve envelope changes.
const LENGTHS: [f32; 4] = [16., 38., 82., 152.];
// The diagonal of the response grid plus a transverse absorbing strip.
const ROW: usize = 448;
const STEPS: usize = 368;
const BINS: usize = 512;

fn bilinear<
    T: Copy + std::ops::Sub<Output = T> + std::ops::Add<Output = T> + std::ops::Mul<f32, Output = T>,
>(
    field: &[T],
    side: usize,
    ij: Vec2,
) -> T {
    let extent = Vec2::new(side as f32, (field.len() / side) as f32);
    let ij = ij.clamp(Vec2::ZERO, extent - 1.0001);
    let cell = ij.floor();
    let i = cell.x as usize + side * cell.y as usize;
    let t = ij - cell;
    let a = field[i] + (field[i + 1] - field[i]) * t.x;
    let b = field[i + side] + (field[i + side + 1] - field[i + side]) * t.x;
    a + (b - a) * t.y
}

pub(super) fn sample<
    T: Copy + std::ops::Sub<Output = T> + std::ops::Add<Output = T> + std::ops::Mul<f32, Output = T>,
>(
    field: &[T],
    side: usize,
    uv: Vec2,
) -> T {
    bilinear(field, side, uv * side as f32 - 0.5)
}

/// Return k and group speed for a fixed incident frequency. The deep-water
/// wave number is ω²/g. The Newton correction solves k tanh(k h) = ω²/g.
fn dispersion(k0: f32, h: f32) -> (f32, f32) {
    let mut k = k0.max((k0 / h).sqrt());
    for _ in 0..4 {
        let kh = k * h;
        let t = kh.tanh();
        k -= (k * t - k0) / (t + kh * (1. - t * t));
    }
    let kh = k * h;
    let cg = 0.5 * (9.81 * k0).sqrt() / k * (1. + 2. * kh / (2. * kh).sinh());
    (k, cg)
}

struct Carrier {
    across: Vec<C>,
    phase: Vec<C>,
    shoal: Vec<f32>,
}

impl Carrier {
    fn new(length: f32, step: f32, reference: f32) -> Self {
        let k0 = TAU / length;
        let (base, cg) = dispersion(k0, reference);
        // The chart is a perturbation of the offshore solution at its
        // deepest contour. Subtract that phase gradient so the seaward
        // edge and a flat patch retain the original ocean exactly.
        let mut phase = Vec::with_capacity(BINS + 1);
        let mut shoal = Vec::with_capacity(BINS + 1);
        for i in 0..=BINS {
            let depth = (i as f32 / BINS as f32) * reference;
            let (k, speed) = dispersion(k0, depth.max(0.5));
            let transmission = (depth / 2.).clamp(0., 1.);
            phase.push(C::from_polar(transmission.sqrt(), 0.5 * step * (k - base)));
            // Conserve flux through a transverse section in the absence
            // of breaking and bottom loss. Flux is proportional to A² cg.
            shoal.push((cg / speed).sqrt().min(1.7));
        }
        let across = (0..ROW)
            .map(|i| {
                let q = i.min(ROW - i) as f32 * TAU / (ROW as f32 * step);
                let k2 = k0 * k0 - q * q;
                let shift = if k2 >= 0. {
                    C::from_polar(1., step * (k2.sqrt() - k0))
                } else {
                    // Evanescent waves decay away from the obstacle.
                    C::from_polar((-step * (-k2).sqrt()).exp(), -step * k0)
                };
                shift / ROW as f32
            })
            .collect();
        Self {
            across,
            phase,
            shoal,
        }
    }
}

struct March {
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    carriers: [Carrier; LENGTHS.len()],
    reference: f32,
    tide: f32,
    sponge: [f32; ROW],
}

impl March {
    fn new(step: f32, maximum: f32, tide: f32) -> Self {
        let reference = (maximum + tide).clamp(1., 64.);
        let mut plans = FftPlanner::new();
        Self {
            forward: plans.plan_fft_forward(ROW),
            inverse: plans.plan_fft_inverse(ROW),
            carriers: LENGTHS.map(|l| Carrier::new(l, step, reference)),
            reference,
            tide,
            sponge: std::array::from_fn(|j| {
                let width = (ROW - STEPS) / 2;
                let x = j.min(ROW - j - 1) as f32 / width as f32;
                1. - (1. - x).max(0.).powi(3)
            }),
        }
    }

    fn sweep(&self, direction: Vec2, bed: &[f32]) -> Response {
        let mut chart = vec![BINS; ROW * STEPS];
        let first = Vec2::new(STEPS as f32, ROW as f32) * 0.5 - 0.5;
        for (i, line) in chart.as_chunks_mut::<ROW>().0.iter_mut().enumerate() {
            for (j, bin) in line.iter_mut().enumerate() {
                let pos = Vec2::new(i as f32, j as f32) - first;
                let q = direction.rotate(pos) / SIDE as f32;
                if q.abs().max_element() <= 0.5 {
                    let depth = sample(bed, DEPTH, q + 0.5) + self.tide;
                    *bin = ((depth / self.reference).clamp(0., 1.) * BINS as f32).round() as usize;
                }
            }
        }
        let mut temp = vec![Vec2::ZERO; ROW * STEPS];
        let mut scratch = vec![
            C::default();
            self.forward
                .get_inplace_scratch_len()
                .max(self.inverse.get_inplace_scratch_len())
        ];
        std::array::from_fn(|idx| {
            let kernel = &self.carriers[idx];
            let mut a = [C::new(1., 0.); ROW];
            for (bins, image) in chart
                .as_chunks::<ROW>()
                .0
                .iter()
                .zip(temp.as_chunks_mut::<ROW>().0.iter_mut())
            {
                // Symmetric depth phase screen and angular spectrum step.
                // Propagating only the perturbation avoids accumulating
                // roundoff on a uniform incident wave and lets the sponge
                // absorb energy without attenuating the incoming train.
                for j in 0..ROW {
                    a[j] = a[j] * kernel.phase[bins[j]] - 1.;
                }
                self.forward.process_with_scratch(&mut a, &mut scratch);
                for (a, k) in a.iter_mut().zip(&kernel.across) {
                    *a *= *k;
                }
                self.inverse.process_with_scratch(&mut a, &mut scratch);
                for j in 0..ROW {
                    let bin = bins[j];
                    a[j] = (1. + self.sponge[j] * a[j]) * kernel.phase[bin];
                    image[j] = Vec2::new(a[j].re, a[j].im) * kernel.shoal[bin];
                }
            }
            let inv = Vec2::new(direction.x, -direction.y);
            (0..CELLS)
                .map(|i| {
                    let q =
                        Vec2::new((i % SIDE) as f32, (i / SIDE) as f32) - (SIDE as f32 - 1.) * 0.5;
                    let r = inv.rotate(q) + first;
                    let v = bilinear(&temp, ROW, Vec2::new(r.y, r.x));
                    (v * SCALE).round().to_array().map(|x| x as i8)
                })
                .collect()
        })
    }
}

/// Per-source projection, packed for both the CPU probe grids and the
/// GPU chart. Two signed 12 bit fixed point components carry the complex
/// amplitude. A signed byte carries the tangent of orbital deflection.
#[derive(Clone, Copy)]
pub(super) struct Transfer(pub u32);
impl Transfer {
    pub const IDENTITY: Self = Self(1024);
    fn pack(v: Vec3) -> Self {
        let a = (v.x * 1024.).round() as i32;
        let b = (v.y * 1024.).round() as i32;
        let c = (v.z * 127.).round() as i32;
        Self(((a & 4095) | ((b & 4095) << 12) | (c << 24)) as u32)
    }
    fn unpack(self) -> Vec3 {
        let i = self.0 as i32;
        Vec3::new(
            ((i << 20) >> 20) as f32 / 1024.,
            ((i << 8) >> 20) as f32 / 1024.,
            (i >> 24) as f32 / 127.,
        )
    }
    pub fn lerp(self, other: Self, t: f32) -> Self {
        if t == 0. {
            self
        } else if t == 1. {
            other
        } else {
            Self::pack(self.unpack().lerp(other.unpack(), t))
        }
    }
}

/// Immutable chart response. Wind and swell directions, periods and
/// directional spreading can change without another propagation solve.
pub(super) struct Atlas {
    pub bed: Vec<f32>,
    step: f32,
    response: Vec<Response>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Train {
    pub direction: Vec2,
    pub spread: f32,
    pub length: f32,
}

impl Atlas {
    pub fn new(width: f32, depth: impl Fn(Vec2) -> f32) -> Self {
        let mut bed = Vec::with_capacity(DEPTH * DEPTH);
        let mut reference = 1.0f32;
        for z in 0..DEPTH {
            for x in 0..DEPTH {
                let local = Vec2::new(x as f32, z as f32) - (DEPTH as f32 - 1.) * 0.5;
                let h = depth(local * (width / DEPTH as f32));
                assert!(h.is_finite(), "nonfinite chart depth");
                reference = reference.max(h);
                bed.push(h);
            }
        }
        let step = width / SIDE as f32;
        let march: [March; LEVELS] =
            std::array::from_fn(|i| March::new(step, reference, (i as f32 - 2.) * TIDE_INTERVAL));
        let mut response = (0..ANGLES * LEVELS)
            .map(|_| std::array::from_fn(|_| Vec::new()))
            .collect::<Vec<_>>();
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let batch = response.len().div_ceil(workers);
        std::thread::scope(|pool| {
            for (i, chunk) in response.chunks_mut(batch).enumerate() {
                let bed = &bed;
                let march = &march;
                pool.spawn(move || {
                    for (j, out) in chunk.iter_mut().enumerate() {
                        let index = i * batch + j;
                        let theta = (index % ANGLES) as f32 * (TAU / ANGLES as f32);
                        *out = march[index / ANGLES].sweep(Vec2::from_angle(theta), bed);
                    }
                });
            }
        });
        Self {
            bed,
            response,
            step,
        }
    }

    /// Integrate the incident angular spread. Preserve the coherent phase
    /// while limiting spurious cancellation of uncorrelated directions.
    pub fn project(&self, train: Train, idx: usize, target: &mut [Transfer]) {
        let first = LENGTHS
            .partition_point(|&l| l < train.length)
            .saturating_sub(1)
            .min(LENGTHS.len() - 2);
        let radial = ((train.length / LENGTHS[first]).ln()
            / (LENGTHS[first + 1] / LENGTHS[first]).ln())
        .clamp(0., 1.);
        let spread = train.spread.max(PI / ANGLES as f32);
        let direction = train.direction.normalize_or(Vec2::X);
        let mut accum = vec![Vec4::ZERO; CELLS];
        let mut total = 0.;
        let rows = &self.response[idx * ANGLES..(idx + 1) * ANGLES];
        for (j, response) in rows.iter().enumerate() {
            let ray = Vec2::from_angle(j as f32 * (TAU / ANGLES as f32));
            let angle = direction.dot(ray).clamp(-1., 1.).acos();
            let w = (-0.5 * (angle / spread).powi(2)).exp();
            if w < 0.005 {
                continue;
            }
            total += w;
            for ((v, a), b) in accum
                .iter_mut()
                .zip(&response[first])
                .zip(&response[first + 1])
            {
                let a = Vec2::new(a[0] as f32, a[1] as f32);
                let b = Vec2::new(b[0] as f32, b[1] as f32);
                let phase = a.lerp(b, radial);
                let power = (1. - radial) * a.length_squared() + radial * b.length_squared();
                *v += w * Vec4::new(phase.x, phase.y, power, 0.);
            }
        }
        let mut signal = Vec::with_capacity(CELLS);
        for raw in accum {
            let v = raw / total;
            let power = v.z;
            let phase = Vec2::new(v.x, v.y);
            let gain = (1.15 * power / (phase.length_squared() + 0.15 * power).max(1.0e-10)).sqrt();
            signal.push(((gain / SCALE) * phase).clamp_length_max(1.55));
        }
        // Local k is the incident carrier plus the envelope phase gradient.
        // Im(conj(A) grad A) / |A|² avoids phase unwraps. Suppress unstable
        // directions at interference nodes and respect the forward model's
        // angular aperture. Rotate horizontal particle orbits with the face.
        let k0 = TAU / train.length;
        for (i, out) in target.iter_mut().enumerate() {
            let a = signal[i];
            let x = i % SIDE;
            let dx = signal[i + usize::from(x + 1 < SIDE)] - signal[i - usize::from(x > 0)];
            let dz = signal[if i + SIDE < CELLS { i + SIDE } else { i }]
                - signal[if i >= SIDE { i - SIDE } else { i }];
            let gradient = Vec2::new(a.perp_dot(dx), a.perp_dot(dz))
                / (2. * self.step * (a.length_squared() + 0.03));
            let turn = (direction.perp_dot(gradient)
                / (k0 + direction.dot(gradient)).max(0.4 * k0))
            .clamp(-1., 1.);
            *out = Transfer::pack(a.extend(turn));
        }
    }
}

/// Catmull-Rom between the five solved sea levels. Mirror the endpoints
/// so clamping beyond the tide range has no jump in phase velocity.
#[derive(Clone, Copy)]
pub(super) struct TideBlend {
    pub indices: [usize; 4],
    pub weights: [f32; 4],
}
impl TideBlend {
    pub fn new(tide: f32) -> Self {
        let u = (tide / TIDE_INTERVAL + 2.).clamp(0., 4.);
        let j = (u as usize).min(3);
        let t = u - j as f32;
        let indices = [j.abs_diff(1), j, j + 1, if j == 3 { 3 } else { j + 2 }];
        let weights = [
            -0.5 * t * (1. - t) * (1. - t),
            1. + t * t * (-2.5 + 1.5 * t),
            t * (0.5 + t * (2. - 1.5 * t)),
            -0.5 * t * t * (1. - t),
        ];
        Self { indices, weights }
    }
    pub fn lookup(&self, source: &[Transfer], uv: Vec2) -> Vec3 {
        let q = (uv * SIDE as f32 - 0.5).clamp(Vec2::ZERO, Vec2::splat(SIDE as f32 - 1.0001));
        let cell = q.floor();
        let t = q - cell;
        let pos = cell.x as usize + SIDE * cell.y as usize;
        let mut sum = Vec3::ZERO;
        for j in 0..4 {
            if self.weights[j] == 0. {
                continue;
            }
            let i = self.indices[j] * CELLS + pos;
            let mix = |k: usize| source[k].unpack().lerp(source[k + 1].unpack(), t.x);
            sum += self.weights[j] * mix(i).lerp(mix(i + SIDE), t.y);
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refracted_crest_and_orbits_follow_snell_on_a_planar_bank() {
        let width = 1280.;
        let atlas = Atlas::new(width, |p| (13. - p.x * 0.06).clamp(5., 22.));
        let incoming = Vec2::from_angle(30f32.to_radians());
        let train = Train {
            direction: incoming,
            spread: 0.08,
            length: LENGTHS[2],
        };
        let mut field = vec![Transfer::IDENTITY; CELLS * LEVELS];
        for (i, slice) in field.as_chunks_mut::<CELLS>().0.iter_mut().enumerate() {
            atlas.project(train, i, slice);
        }
        let k0 = TAU / train.length;
        for tide in [-1.25, 0., 1.25] {
            let blend = TideBlend::new(tide);
            let at = |p: Vec2| blend.lookup(&field, p / width + 0.5);
            let p = Vec2::new(110., 10.);
            let depth = 13. - p.x * 0.06 + tide;
            let k = k0 + dispersion(k0, depth).0 - dispersion(k0, 22. + tide).0;
            // Translational invariance along the bank conserves k_parallel.
            let tangential = k0 * incoming.y;
            let expected = Vec2::new((k * k - tangential * tangential).sqrt(), tangential);
            let slope = |axis: Vec2| {
                let a = at(p - axis * 10.).truncate();
                let b = at(p + axis * 10.).truncate();
                a.perp_dot(b).atan2(a.dot(b)) / 20.
            };
            let measured = k0 * incoming + Vec2::new(slope(Vec2::X), slope(Vec2::Y));
            let orbit = incoming.rotate(Vec2::new(1., at(p).z).normalize());
            let expected_angle = expected.to_angle().to_degrees();
            let actual_angle = measured.to_angle().to_degrees();
            let orbit_angle = orbit.to_angle().to_degrees();
            println!(
                "tide {tide:.2} m. k {k:.4} expected, {:.4} measured. angles {expected_angle:.2}° expected, {actual_angle:.2}° crest, {orbit_angle:.2}° orbit",
                measured.length()
            );
            assert!((actual_angle - expected_angle).abs() < 1.25);
            assert!((orbit_angle - actual_angle).abs() < 1.25);
            assert!((measured.length() / k - 1.).abs() < 0.03);
        }
    }
}
