//! CPU mirror of the displacement-carrying bands. Hull probes do not wait
//! on the renderer or read back textures. Work per tick is independent of
//! ship count and each additional probe is a small fixed stencil.

use crate::{
    LENGTHS, WaterSample,
    spectrum::{self, Blend, Spectrum},
    weather::Conditions,
    wrapped_uv,
};
use glam::{DVec2, Vec2, Vec3, Vec4, Vec4Swizzles};
use rustfft::{Fft, FftPlanner, num_complex::Complex32 as C};
use std::sync::Arc;

pub(crate) const N: usize = 128;
const COUNT: usize = N * N;
// At the upper cutoff (4 m) one interval spans 0.785 radians at most.
// Cubic Hermite midpoint error for the fastest sinusoid is below 0.1%.
const KEYFRAME_SECONDS: f64 = 0.2;
const PHYSICS_BANDS: usize = 2;

struct Frame {
    position: Vec<Vec4>,
    velocity: Vec<Vec4>,
}

impl Frame {
    fn new() -> Self {
        Self {
            position: vec![Vec4::ZERO; COUNT],
            velocity: vec![Vec4::ZERO; COUNT],
        }
    }

    fn blend(&mut self, a: &Frame, b: &Frame, t: f32, dt: f32) {
        let p = t * t * (3.0 - 2.0 * t);
        let dp = 6.0 * t * (1.0 - t) / dt;
        let q = t * (t - 1.0).powi(2) * dt;
        let r = t * t * (t - 1.0) * dt;
        let dq = (3.0 * t - 1.0) * (t - 1.0);
        let dr = t * (3.0 * t - 2.0);
        for i in 0..COUNT {
            let diff = b.position[i] - a.position[i];
            self.position[i] = a.position[i] + diff * p + a.velocity[i] * q + b.velocity[i] * r;
            self.velocity[i] = diff * dp + a.velocity[i] * dq + b.velocity[i] * dr;
        }
    }
}

struct Mode {
    /// Coordinates of the positive/negative pair on the smaller FFT grid.
    out: [usize; 2],
    /// Coordinates of that same pair in the complete spectrum.
    source: [usize; 2],
    direction: Vec2,
    omega: f32,
}

pub(crate) struct Transform {
    plan: Arc<dyn Fft<f32>>,
    scratch: Vec<C>,
    packed: Vec<C>,
    transposed: Vec<C>,
}

impl Transform {
    pub(crate) fn new() -> Self {
        let plan = FftPlanner::new().plan_fft_inverse(N);
        Self {
            scratch: vec![C::default(); plan.get_inplace_scratch_len()],
            plan,
            packed: vec![C::default(); COUNT * 3],
            transposed: vec![C::default(); COUNT * 3],
        }
    }

    /// IFFT of (Dx + i Vx, H + i Vy, Dz + i Vz). Before packing, each
    /// real-valued channel has Hermitian symmetry. Take time derivatives
    /// analytically, including derivatives of changing spectral envelopes.
    fn synthesize(
        &mut self,
        coefficients: &[Vec4],
        modes: &[Mode],
        blend: Blend,
        time: f64,
        output: &mut Frame,
    ) {
        let i = C::i();
        self.packed.fill(C::default());
        self.packed[COUNT] = C::new(blend.setup, blend.setup_rate);
        for mode in modes {
            let [a, b] = mode.source.map(|id| coefficients[id]);
            let (s, c) = (-f64::from(mode.omega) * time).sin_cos();
            let phase = C::new(c as f32, s as f32);
            let eval = |coeff: Vec4| {
                let start = C::new(coeff.x, coeff.y);
                let diff = C::new(coeff.z, coeff.w) - start;
                let f = phase * (start + blend.weight * diff);
                let df = phase * (blend.weight_rate * diff) - i * mode.omega * f;
                (f, df)
            };
            let (a, da) = eval(a);
            let (b, db) = eval(b);
            let h = a + b.conj();
            let v = da + db.conj();
            let d = i * blend.shape * h;
            let u = i * (blend.shape * v + blend.shape_rate * h);

            let [positive, negative] = mode.out;
            let horizontal = d + i * u;
            let mirror = d.conj() + i * u.conj();
            self.packed[positive] = mode.direction.x * horizontal;
            self.packed[COUNT + positive] = h + i * v;
            self.packed[2 * COUNT + positive] = mode.direction.y * horizontal;
            self.packed[negative] = mode.direction.x * mirror;
            self.packed[COUNT + negative] = h.conj() + i * v.conj();
            self.packed[2 * COUNT + negative] = mode.direction.y * mirror;
        }

        self.plan
            .process_with_scratch(&mut self.packed, &mut self.scratch);
        for plane in 0..3 {
            let base = plane * COUNT;
            for i in 0..COUNT {
                self.transposed[base + (i % N) * N + i / N] = self.packed[base + i];
            }
        }
        self.plan
            .process_with_scratch(&mut self.transposed, &mut self.scratch);
        for i in 0..COUNT {
            let j = (i % N) * N + i / N;
            let x = self.transposed[j];
            let y = self.transposed[COUNT + j];
            let z = self.transposed[2 * COUNT + j];
            output.position[i] = Vec4::new(x.re, y.re, z.re, 0.0);
            output.velocity[i] = Vec4::new(x.im, y.im, z.im, 0.0);
        }
    }
}

pub(crate) struct Grid {
    band: usize,
    stagger: f64,
    scale: f32,
    offset: Vec2,
    modes: Vec<Mode>,
    first: Frame,
    second: Frame,
    now: Frame,
    interval: Option<(f64, f64)>,
}

impl Grid {
    pub(crate) fn new(band: usize) -> Self {
        let length = LENGTHS[band];
        let mut modes = Vec::new();
        let extent = spectrum::extent(band).min(N as i32 / 2 - 1);
        let at = |x: i32, z: i32| (x as usize & (N - 1)) + (z as usize & (N - 1)) * N;
        for z in 0..=extent {
            for x in (if z == 0 { 1 } else { -extent })..=extent {
                let k = Vec2::new(x as f32, z as f32) * (std::f32::consts::TAU / length);
                if !spectrum::represented(band, k.length()) {
                    continue;
                }
                modes.push(Mode {
                    out: [at(x, z), at(-x, -z)],
                    source: [spectrum::index(x, z, 0), spectrum::index(-x, -z, 0)],
                    direction: k.normalize(),
                    omega: spectrum::omega(k.length()),
                });
            }
        }
        Self {
            band,
            stagger: 0.,
            scale: N as f32 / length,
            offset: Vec2::ZERO,
            modes,
            first: Frame::new(),
            second: Frame::new(),
            now: Frame::new(),
            interval: None,
        }
    }

    pub(crate) fn auxiliary(band: usize, index: usize) -> Self {
        let mut grid = Self::new(band);
        // Split work between fixed ticks. Binary fractions keep adjacent
        // segment boundaries identical, allowing Hermite endpoint reuse.
        grid.stagger = 3. * (index + 1) as f64 / 32.;
        grid
    }

    pub(crate) fn clear(&mut self) {
        self.now.position.fill(Vec4::ZERO);
        self.now.velocity.fill(Vec4::ZERO);
        self.interval = None;
    }

    pub(crate) fn update(
        &mut self,
        fft: &mut Transform,
        band: spectrum::Band,
        coefficients: &[Vec4],
        time: f64,
        reset: bool,
    ) {
        if reset {
            self.interval = None;
        }
        let (begin, finish) = band.transition_span();
        // Never interpolate across the start/end of a front. In particular
        // a rapid veer must not introduce future wave energy into the exact
        // frame when the captain issues the change.
        let (start, end) = if time < finish {
            let span = finish - begin;
            let count = (span / KEYFRAME_SECONDS).ceil().max(6.0);
            let shift = if self.stagger == 0. {
                0.
            } else {
                self.band as f64 * 0.5 + self.stagger
            };
            let i = (((time - begin) / span) * count + shift)
                .floor()
                .clamp(0., count - 1. + shift.ceil())
                - shift;
            (
                begin + span * (i.max(0.) / count),
                begin + span * ((i + 1.0).min(count) / count),
            )
        } else {
            // Stagger adjacent bands to spread transform work over ticks.
            let shift = self.band as f64 * 0.5 + self.stagger;
            let i = ((time - finish) / KEYFRAME_SECONDS + shift).floor() - shift;
            (
                finish + i.max(0.0) * KEYFRAME_SECONDS,
                finish + (i + 1.0) * KEYFRAME_SECONDS,
            )
        };
        if self.interval != Some((start, end)) {
            if self
                .interval
                .is_some_and(|(_, previous_end)| previous_end == start)
            {
                std::mem::swap(&mut self.first, &mut self.second);
            } else {
                fft.synthesize(
                    coefficients,
                    &self.modes,
                    band.at(start),
                    start,
                    &mut self.first,
                );
            }
            fft.synthesize(
                coefficients,
                &self.modes,
                band.at(end),
                end,
                &mut self.second,
            );
            self.interval = Some((start, end));
        }
        let dt = end - start;
        self.now.blend(
            &self.first,
            &self.second,
            ((time - start) / dt) as f32,
            dt as f32,
        );
    }

    pub(crate) fn set_offset(&mut self, meters: DVec2) {
        self.offset = wrapped_uv(meters, self.band) * N as f32;
    }

    #[cfg(feature = "gpu")]
    pub(crate) fn data(&self) -> (&[Vec4], &[Vec4]) {
        (&self.now.position, &self.now.velocity)
    }

    #[inline]
    pub(crate) fn position(&self, point: Vec2) -> Vec4 {
        let stencil = self.coordinates(point);
        let rows = stencil.rows(&self.now.position);
        cubic(rows.map(|row| cubic(row, stencil.t.x)), stencil.t.y)
    }

    #[inline]
    fn coordinates(&self, point: Vec2) -> Stencil {
        let uv = point * self.scale - self.offset;
        let cell = uv.floor();
        Stencil {
            x: cell.x as i32 as usize,
            z: cell.y as i32 as usize,
            t: uv - cell,
        }
    }

    #[inline]
    fn sample(&self, point: Vec2) -> Surface {
        let stencil = self.coordinates(point);
        let rows = stencil.rows(&self.now.position);
        let values = rows.map(|row| cubic(row, stencil.t.x));
        let slopes = rows.map(|row| derivative(row, stencil.t.x));
        Surface {
            d: cubic(values, stencil.t.y),
            dx: cubic(slopes, stencil.t.y) * self.scale,
            dz: derivative(values, stencil.t.y) * self.scale,
        }
    }

    #[inline]
    pub(crate) fn velocity(&self, point: Vec2) -> Vec4 {
        let stencil = self.coordinates(point);
        let rows = stencil.rows(&self.now.velocity);
        cubic(rows.map(|row| cubic(row, stencil.t.x)), stencil.t.y)
    }
}

// Catmull-Rom keeps both normals and particle velocities continuous as a hull
// moves between grid cells. A bilinear sampler gives blade-like changes of
// slope, especially noticeable in the low-frequency grid on a small hull.
#[inline]
fn cubic([a, b, c, d]: [Vec4; 4], t: f32) -> Vec4 {
    let e = c - a;
    let f = 2.0 * a - 5.0 * b + 4.0 * c - d;
    let g = d - a + 3.0 * (b - c);
    b + 0.5 * t * (e + t * (f + t * g))
}

#[inline]
fn derivative([a, b, c, d]: [Vec4; 4], t: f32) -> Vec4 {
    let e = c - a;
    let f = 2.0 * a - 5.0 * b + 4.0 * c - d;
    let g = d - a + 3.0 * (b - c);
    0.5 * e + t * (f + 1.5 * t * g)
}

struct Stencil {
    x: usize,
    z: usize,
    t: Vec2,
}

impl Stencil {
    #[inline]
    fn rows(&self, field: &[Vec4]) -> [[Vec4; 4]; 4] {
        let idx = |coord: usize| {
            [
                coord.wrapping_sub(1),
                coord,
                coord.wrapping_add(1),
                coord.wrapping_add(2),
            ]
            .map(|p| p & (N - 1))
        };
        let x = idx(self.x);
        idx(self.z).map(|z| x.map(|i| field[z * N + i]))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Surface {
    pub d: Vec4,
    pub dx: Vec4,
    pub dz: Vec4,
}

impl Surface {
    #[inline]
    fn correction(self, residual: Vec2, floor: f32) -> Vec2 {
        let mut a = self.dx.xz();
        let mut b = self.dz.xz();
        let mut det = a.perp_dot(b);
        if det < 0.22 {
            let difference = Vec2::new(a.x - b.y, a.y + b.x).length();
            let lambda_min = 0.5 * (a.x + b.y - difference);
            let lift = (floor - lambda_min).max(0.0);
            a.x += lift;
            b.y += lift;
            det = a.perp_dot(b);
        }
        Vec2::new(residual.perp_dot(b), a.perp_dot(residual)) / det
    }
}

pub(crate) struct Physics {
    fft: Transform,
    pub(crate) grids: [Grid; PHYSICS_BANDS],
}

impl Physics {
    pub fn new() -> Self {
        Self {
            fft: Transform::new(),
            grids: std::array::from_fn(Grid::new),
        }
    }

    // The grids are material coordinates. Moving the sampling frame only
    // changes these two offsets and leaves the interpolation cache intact.
    pub fn set_offset(&mut self, meters: DVec2) {
        for grid in &mut self.grids {
            grid.set_offset(meters);
        }
    }

    pub fn update(&mut self, spectrum: &Spectrum, time: f64, offset: DVec2, reset: bool) {
        self.set_offset(offset);
        for grid in &mut self.grids {
            let start = grid.band * spectrum::CELL_COUNT;
            grid.update(
                &mut self.fft,
                spectrum.bands[grid.band],
                &spectrum.coefficients[start..],
                time,
                reset,
            );
        }
    }

    #[inline]
    fn at(&self, q: Vec2) -> Surface {
        let a = self.grids[0].sample(q);
        let b = self.grids[1].sample(q);
        Surface {
            d: a.d + b.d,
            dx: a.dx + b.dx + Vec4::X,
            dz: a.dz + b.dz + Vec4::Z,
        }
    }

    /// Invert x = q + D(q) by Newton iteration. Near a breaking crest, lift
    /// the smaller eigenvalue of the horizontal derivative to avoid a jump
    /// through a near-singular fold. Backtrack any step that increases the
    /// residual. Ordinary open water converges in two or three corrections.
    fn inverse(&self, xz: Vec2) -> (Vec2, Surface) {
        Self::invert(xz, |q| self.at(q))
    }

    pub(crate) fn invert(xz: Vec2, at: impl Fn(Vec2) -> Surface) -> (Vec2, Surface) {
        let mut offset = Vec2::ZERO;
        let mut best = (f32::INFINITY, offset, at(xz));
        let mut surface = best.2;
        for step in 0..10 {
            let r = offset + surface.d.xz();
            let error = r.length_squared();
            if error < best.0 {
                best = (error, offset, surface);
                if error < 4.0e-7 || step == 9 {
                    break;
                }
                offset -= surface.correction(r, 0.12);
            } else {
                offset = 0.5 * (offset + best.1);
            }
            surface = at(xz + offset);
        }
        if best.0 > 1.0e-6 {
            return Self::cross_fold(xz, best, at);
        }
        (xz + best.1, best.2)
    }

    /// An overturned lip can be a local minimum of distance to the query
    /// even when the true root is unique. The horizontal map is a potential
    /// gradient. Follow it through that minimum, allowing residual growth
    /// until the directional derivative changes sign. Then interpolate
    /// inside the bracket. Keep the closest result if resolution runs out.
    #[cold]
    fn cross_fold(
        xz: Vec2,
        mut best: (f32, Vec2, Surface),
        at: impl Fn(Vec2) -> Surface,
    ) -> (Vec2, Surface) {
        let (_, mut offset, mut s) = best;
        for _ in 0..16 {
            let r = offset + s.d.xz();
            let step = s.correction(r, 0.05).clamp_length_max(4.0);
            let proposed = offset - step;
            s = at(xz + proposed);
            let new = step.dot(proposed + s.d.xz());
            if new < 0. {
                let old = step.dot(r);
                offset -= step * (old / (old - new));
                s = at(xz + offset);
            } else {
                offset = proposed;
            }
            let err = (offset + s.d.xz()).length_squared();
            if err < best.0 {
                best = (err, offset, s);
                if err < 4.0e-7 {
                    break;
                }
            }
        }
        (xz + best.1, best.2)
    }

    pub fn sample(&self, xz: Vec2, c: Conditions) -> WaterSample {
        let (q, surface) = self.inverse(xz);
        let velocity = self.grids[0].velocity(q) + self.grids[1].velocity(q);
        let mut normal = surface.dz.truncate().cross(surface.dx.truncate());
        normal.y = normal.y.max(0.05);
        WaterSample {
            height: surface.d.y + c.tide,
            normal: normal.normalize(),
            velocity: velocity.truncate() + Vec3::new(c.current.x, c.rise, c.current.y),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Ocean, SeaState, Swell};
    use glam::{Vec2, Vec3, Vec4Swizzles};

    // Two aligned swell packets, a 54 knot crosswind and high choppiness
    // from a helm trial that produced a 17 m crest with a folded lip.
    fn steep_front() -> Ocean {
        let mut ocean = Ocean::new(SeaState::chop(), 42);
        ocean.advance(10.);
        ocean.transition(
            SeaState {
                wind: Vec2::new(26.83342, 7.1899924),
                fetch: 300_000.,
                exposure: 1.1,
                swell: [(11., 10.5), (6., 7.7000003)].map(|(height, period)| Swell {
                    height,
                    period,
                    direction: Vec2::Y,
                    ..Swell::NONE
                }),
                sharpness: 1.7,
                ..SeaState::storm()
            },
            5.,
        );
        ocean
    }

    #[test]
    fn aligned_storm_keeps_a_high_continuous_crest_on_both_tracks() {
        // Track centres and velocities at the steepest part of the face.
        // The quadratic terms account for surge and sway during the climb.
        for (time, centre, velocity, half_accel) in [
            (
                61.91667,
                Vec2::new(393.28943, -336.06415),
                Vec2::new(15.3, -2.36),
                Vec2::new(0.9, 3.6),
            ),
            (
                63.81667,
                Vec2::new(416.25558, -312.40692),
                Vec2::new(12.86, 2.22),
                Vec2::new(0.7, 3.0),
            ),
        ] {
            let mut ocean = steep_front();
            ocean.advance(time - 10.5);
            let mut peak = 0.0f32;
            let mut largest = Vec3::ZERO;
            let path = |t: f32| centre + t * (velocity + t * half_accel);
            let mut last = ocean.sample(path(-0.5));
            for i in -30..30 {
                // A hull crosses the sharp tip within a tick. Subdivide
                // that region to check continuity of the normal as well as
                // the net height and velocity change over a whole tick.
                let n = if (-3..3).contains(&i) { 24 } else { 1 };
                let start = last;
                for j in 1..=n {
                    let t = (i as f32 + j as f32 / n as f32) / 60.;
                    ocean.advance(1. / (60. * n as f32));
                    let s = ocean.sample(path(t));
                    peak = peak.max(s.height);
                    largest.z = largest.z.max(s.normal.distance(last.normal));
                    last = s;
                }
                largest.x = largest.x.max((last.height - start.height).abs());
                largest.y = largest.y.max(last.velocity.distance(start.velocity));
            }
            println!(
                "crest {peak:.3} m, max tick elevation, velocity and substep normal change {largest:.4}"
            );
            assert!(peak > 16.);
            assert!(largest.x < 0.45 && largest.y < 1. && largest.z < 0.3);
        }
    }

    #[test]
    fn inverse_passes_an_overhang_to_reach_the_unique_root() {
        let mut ocean = steep_front();
        ocean.advance(51.91667);
        // Reinstate the original unbounded horizontal map. Backtracking
        // alone stalled at a local minimum with 40 cm horizontal residual.
        for grid in &mut ocean.physics.grids {
            let b = ocean.spectrum.bands[grid.band].at(ocean.time);
            let gain = b.requested_shape / b.shape;
            for d in &mut grid.now.position {
                d.x *= gain;
                d.z *= gain;
            }
        }
        let p = Vec2::new(393.28943, -336.06415);
        let (q, surface) = ocean.physics.inverse(p);
        assert!(q.distance(Vec2::new(394.122, -323.153)) < 0.005);
        assert!((q - p + surface.d.xz()).length() < 0.001);
    }

    #[test]
    fn steep_crests_round_trip() {
        let mut total = 0u32;
        let mut extreme = 0u32;
        let mut sq = 0.0;
        let mut max_error = 0.0f32;
        for seed in [7, 42, 234, 1789] {
            let mut ocean = Ocean::new(SeaState::storm(), seed);
            for dt in [0.0, 3.77, 18.19] {
                ocean.advance(dt);
                for i in 0..16_384 {
                    let q = Vec2::new((i % 128) as f32 - 64.0, (i / 128) as f32 - 64.0) * 9.77;
                    let s = ocean.physics.at(q);
                    let jacobian = s.dx.xz().perp_dot(s.dz.xz());
                    if jacobian < 0.08 {
                        continue;
                    }
                    let actual = ocean.sample(q + s.d.xz()).height;
                    let error = (actual - s.d.y).abs();
                    max_error = max_error.max(error);
                    total += 1;
                    extreme += (error > 0.05) as u32;
                    sq += error * error;
                }
            }
        }
        let rmse = (sq / total as f32).sqrt();
        println!(
            "inverse: {total} samples, {extreme} above 5cm, worst {max_error:.4}m, RMSE {rmse:.5}m"
        );
        assert!(rmse < 0.001 && extreme < 5);
    }

    #[test]
    fn crossing_a_large_breaker_keeps_a_continuous_waterline() {
        let mut ocean = Ocean::new(SeaState::storm(), 7);
        ocean.advance(106.76667 - 0.1);
        let mut previous = None::<f32>;
        let mut worst = 0.0f32;
        for i in -6..=6 {
            let t = i as f32 / 60.0;
            let p =
                Vec2::new(130.31349, -1509.1288) + t * Vec2::new(4.73 + 2.4 * t, -14.66 + 0.44 * t);
            let s = ocean.sample(p);
            if let Some(h) = previous {
                worst = worst.max((s.height - h).abs());
            }
            previous = Some(s.height);
            ocean.advance(1.0 / 60.0);
        }
        assert!(worst < 0.3, "largest frame displacement {worst}");
    }
}
