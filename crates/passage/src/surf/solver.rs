//! Edge fluxes for the moving shoreline. Surface elevation and discharge
//! are measured in the chart frame. The pressure difference form keeps
//! level water at rest even where one side of a face has just gone dry.
use glam::Vec2;

pub(super) const G: f32 = 9.81;

#[derive(Clone, Copy, Default)]
pub(super) struct Cell {
    pub bed: f32,
    pub level: f32,
    pub flow: Vec2,
    pub foam: f32,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Change {
    pub water: f32,
    pub impulse: Vec2,
    pub air: f32,
    pub compression: f32,
}

impl Cell {
    pub fn depth(self) -> f32 {
        (self.level - self.bed).max(0.)
    }
    pub fn speed(self) -> f32 {
        self.flow.abs().max_element() + (G * self.depth()).sqrt()
    }

    /// Integrate bed resistance with the momentum of the *arriving* water.
    /// h² in the denominator lets a thin film stop without a stiff step.
    pub fn apply(&mut self, change: Change, friction: f32) {
        let before = self.depth();
        let h = before + change.water;
        if h <= 1e-6 {
            self.level = self.bed;
            self.flow = Vec2::ZERO;
            self.foam = 0.;
            return;
        }
        let q = self.flow * before + change.impulse;
        self.flow = q * (h / (h * h + friction * (q.length() + 0.00021)));
        self.foam = ((before * self.foam + change.air) / h).clamp(0., 1.);
        self.level = (self.level + change.water).max(self.bed);
    }
}

/// Hydrostatic reconstruction at the higher of the two bed elevations.
/// Resolve the HLL flux into nonnegative outward rates. Both columns
/// exchange exactly the same mass, advected momentum and bubble mass.
/// The unbalanced pressure goes into the sloping bed.
#[inline]
pub(super) fn face<const Z: bool>(a: Cell, b: Cell, da: &mut Change, db: &mut Change, k: f32) {
    let sill = a.bed.max(b.bed);
    let ha = (a.level - sill).max(0.);
    let hb = (b.level - sill).max(0.);
    if ha + hb <= 0. {
        return;
    }
    let axis = if Z { Vec2::Y } else { Vec2::X };
    let u = if ha > 0. { a.flow.dot(axis) } else { 0. };
    let v = if hb > 0. { b.flow.dot(axis) } else { 0. };
    let ca = (G * ha).sqrt();
    let cb = (G * hb).sqrt();
    let plus = (u + ca).max(v + cb).max(0.);
    let minus = (ca - u).max(cb - v).max(0.);
    let dt = k / (plus + minus);
    let left = dt * ha * plus * (u + minus);
    let right = dt * hb * minus * (plus - v);
    let flux = left - right;
    let p = dt * (0.5 * G) * ((hb - ha) * (hb + ha));
    let advected = left * a.flow - right * b.flow;
    let foam = flux * if flux > 0. { a.foam } else { b.foam };
    da.water -= flux;
    db.water += flux;
    da.impulse -= advected + axis * (minus * p);
    db.impulse += advected - axis * (plus * p);
    da.air -= foam;
    db.air += foam;
    // Convergence at a bore. Keep it signed so a uniform flow is silent.
    let compression = 0.5 * k * (u - v);
    da.compression += compression;
    db.compression += compression;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_flux_on_a_tilted_dry_bank_at_rest() {
        for h in [-1.5_f32, 0., 2.8] {
            for z in -90..=90 {
                let cell = |b: f32| Cell {
                    bed: b,
                    level: h.max(b),
                    ..Default::default()
                };
                let mut a = Change::default();
                let mut b = Change::default();
                face::<true>(cell(-1.8), cell(z as f32 * 0.027), &mut a, &mut b, 0.1);
                assert_eq!(a.water, 0.);
                assert_eq!(b.water, 0.);
                assert_eq!(a.impulse, Vec2::ZERO);
                assert_eq!(b.impulse, Vec2::ZERO);
            }
        }
    }

    /// Thacker's planar oscillation. A parabola of water translates
    /// x(t)=A cos(ωt) in a parabolic bowl b(x)=d(x/L)². The waterline has
    /// moving endpoints, and the free surface inside is exactly linear.
    fn swing(n: usize) -> (f64, f32) {
        let span = 40.;
        let d = 2.;
        let amplitude = 9_f32;
        let dx = span * 4. / n as f32;
        let omega = (2. * G * d).sqrt() / span;
        let period = std::f32::consts::TAU / omega;
        let steps = (period * 6. / (dx * 0.4)).ceil() as usize;
        let dt = period / steps as f32;
        let x = |i: usize| (i as f32 + 0.5) * dx - 2. * span;
        let bed = |q: f32| d * (q / span).powi(2);
        let mut water = (0..n)
            .map(|i| {
                let b = bed(x(i));
                Cell {
                    bed: b,
                    level: b + (d - bed(x(i) - amplitude)).max(0.),
                    ..Default::default()
                }
            })
            .collect::<Vec<_>>();
        let mut work = vec![Change::default(); n];
        let volume = |v: &[Cell]| v.iter().map(|c| f64::from(c.depth())).sum::<f64>();
        let initial = volume(&water);
        let mut worst = 0_f32;
        let mut e = 0_f64;
        for tick in 1..=steps {
            for i in 1..n {
                let (a, b) = work.split_at_mut(i);
                face::<false>(water[i - 1], water[i], &mut a[i - 1], &mut b[0], dt / dx);
            }
            for (c, delta) in water.iter_mut().zip(&mut work) {
                c.apply(std::mem::take(delta), 0.);
                assert!(c.level.is_finite() && c.flow.is_finite() && c.level >= c.bed);
            }
            let center = amplitude * (omega * dt * tick as f32).cos();
            let computed = water
                .iter()
                .enumerate()
                .map(|(i, c)| f64::from(x(i) * c.depth()))
                .sum::<f64>()
                / initial;
            worst = worst.max((computed as f32 - center).abs());
            e = e.max((volume(&water) / initial - 1.).abs());
        }
        eprintln!(
            "Parabolic bowl dx={dx:.4} m, worst centroid error {worst:.4} m, mass drift {e:.7}"
        );
        (e, worst)
    }

    #[test]
    fn oscillation_converges_with_two_moving_waterlines() {
        let (e0, a) = swing(128);
        let (e1, b) = swing(256);
        let (e2, c) = swing(512);
        assert!(e0.max(e1).max(e2) < 0.0001);
        assert!(c < b * 0.75 && b < a * 0.75);
        assert!(b < 0.9);
    }
}
