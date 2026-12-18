//! Chart-local current response. A regional set and the reversing
//! component of a tide both drive the same depth-dependent flow.
//! The cost of solving for the pressure field is paid at chart creation.
//! Sampling the resulting atlas requires only two bilinear lookups.
//!
//! This is the quasi-static, depth-averaged limit. It models a tidal
//! stream flowing through a patch. Vertical storage, dissipation in
//! turbulent wakes and the phase of the regional tide are not solved here.
mod solver;
use glam::{Vec2, Vec4, Vec4Swizzles, vec2};

/// Number of tidal heights in a baked field.
pub const LEVELS: usize = 5;

/// Responses to unit flow in X and Z for five evenly spaced tidal levels.
/// The grid is fixed in chart coordinates and is independent of the seed.
pub struct CurrentChart {
    side: usize,
    center: Vec2,
    width: f32,
    span: f32,
    field: Vec<Vec4>,
}

impl CurrentChart {
    /// Bake a square chart. The depth callback receives positions in
    /// chart metres and returns the signed distance below datum, positive
    /// under water. The tide range runs from -span to +span metres.
    pub fn bake(
        side: usize,
        center: Vec2,
        width: f32,
        span: f32,
        depth: impl Fn(Vec2) -> f32,
    ) -> Self {
        assert!((8..=1024).contains(&side));
        assert!(
            width > 0. && width.is_finite() && span > 0. && span.is_finite() && center.is_finite()
        );
        let dx = width / side as f32;
        let first = center - 0.5 * (width - dx);
        let levels: Vec<f32> = (0..side * side)
            .map(|i| {
                let v = depth(first + vec2((i % side) as f32, (i / side) as f32) * dx);
                assert!(v.is_finite());
                v
            })
            .collect();
        // This may run under a LazyLock inside a host worker. Joining
        // jobs on the same work-stealing pool can recursively enter that
        // lock when several newly launched ships share a chart.
        let field = std::thread::scope(|pool| {
            let jobs = std::array::from_fn::<_, LEVELS, _>(|index| {
                let levels = &levels;
                let t = index as f32 / (LEVELS - 1) as f32;
                pool.spawn(move || solver::bake(side, levels, span * (2. * t - 1.)))
            });
            jobs.into_iter()
                .flat_map(|job| job.join().unwrap())
                .collect()
        });
        Self {
            side,
            center,
            width,
            span,
            field,
        }
    }

    /// Per-level rows of the local response matrices, ready to upload
    /// to a 2D texture array. Each vector packs the east and south rows.
    pub fn layers(&self) -> impl ExactSizeIterator<Item = &[Vec4]> {
        self.field.chunks_exact(self.side * self.side)
    }

    /// Fractional slice index for sampling a response at a given tide.
    pub fn tide_layer(&self, tide: f32) -> f32 {
        0.5 * (1. + (tide / self.span).clamp(-1., 1.)) * (LEVELS - 1) as f32
    }

    fn bilinear(&self, layer: usize, q: Vec2) -> Vec4 {
        let n = self.side;
        let t = (q + 0.5) * n as f32 - 0.5;
        let x = t.x as usize;
        let y = t.y as usize;
        let s = t.fract();
        let idx = layer * n * n + y * n + x;
        let v = &self.field[idx..];
        let a = v[0].lerp(v[1], s.x);
        let b = v[n].lerp(v[n + 1], s.x);
        a.lerp(b, s.y)
    }

    /// Set at point p for the current regional vector and tide in metres.
    /// Far from the chart centre this converges smoothly on the open sea.
    pub fn sample(&self, p: Vec2, regional: Vec2, tide: f32) -> Vec2 {
        let q = (p - self.center) / self.width;
        let u = q.abs().max_element();
        let edge = 0.5 - 0.501 / self.side as f32;
        if u >= edge {
            return regional;
        }
        let k = self.tide_layer(tide);
        let a = (k as usize).min(LEVELS - 2);
        let m = self
            .bilinear(a, q)
            .lerp(self.bilinear(a + 1, q), k - a as f32);
        let local = vec2(m.xy().dot(regional), m.zw().dot(regional));
        let s = ((u - 0.41) / (edge - 0.41)).clamp(0., 1.);
        local.lerp(regional, s * s * (3. - 2. * s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uniform_open_channel_preserves_a_reversing_current() {
        let field = CurrentChart::bake(64, Vec2::ZERO, 256., 2.5, |p| {
            if p.x.abs() > 48. { -5. } else { 9. }
        });
        let flow = vec2(0., -2.);
        for tide in [-3., -1.23, 0., 0.7, 2.5, 8.] {
            for i in -10..=10 {
                let p = vec2(4. * i as f32, 28.);
                assert!((field.sample(p, flow, tide) - flow).length() < 0.0001);
            }
            assert_eq!(field.sample(vec2(500., 0.), -flow, tide), -flow);
            assert_eq!(field.sample(vec2(96., 0.), flow, tide), Vec2::ZERO);
        }
    }

    #[test]
    fn flow_around_an_island_agrees_with_potential_solution() {
        let r = 25.;
        let now = std::time::Instant::now();
        let field = CurrentChart::bake(256, Vec2::ZERO, 400., 2.5, |p| {
            if p.length() < r { -8. } else { 12. }
        });
        eprintln!("5 level atlas built in {:?}", now.elapsed());
        let mut sum = 0.;
        let mut peak = 0_f32;
        let mut n = 0;
        for rr in [1.15, 1.4, 1.9, 2.5, 3.] {
            for k in 0..256 {
                let p = Vec2::from_angle(std::f32::consts::TAU * (k as f32 / 256.)) * rr * r;
                let a = 1. / (rr * rr);
                let target = (1. + a) * Vec2::X - 2. * a * p.x * p / p.length_squared();
                let v = field.sample(p, Vec2::X, 0.);
                let error = v.distance(target);
                sum += error * error;
                peak = peak.max(error);
                n += 1;
                assert!(v.is_finite());
                assert!(v.distance(-field.sample(p, -Vec2::X, 0.)) < 0.00001);
            }
        }
        let rms = (sum / n as f32).sqrt();
        eprintln!("Uniform current, cylindrical island: RMS {rms:.5}, peak {peak:.5}");
        assert!(rms < 0.05 && peak < 0.14);
    }
}
