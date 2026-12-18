//! Finite-volume solution of ∇·(K ∇φ) = 0. K is the water depth times
//! the local mobility. The two right-hand sides correspond to independent
//! unit east and south pressure gradients. Solve for their departures
//! from the far-field potentials x and z, in grid units. A single solve
//! then covers any bearing and speed for a given water level.
use glam::{DVec2, Vec4, dvec2};

#[derive(Clone, Copy, Default)]
struct Row {
    west: f64,
    east: f64,
    north: f64,
    south: f64,
    center: f64,
    inv: f64,
}

// A dry neighbour closes the face, including on an island that cuts
// the domain edge. Otherwise the two half-cells are resistors in series.
fn face(a: f64, b: f64) -> f64 {
    if a <= 0. || b <= 0. {
        0.
    } else {
        2. * a * b / (a + b)
    }
}

fn system(n: usize, k: &[f64]) -> (Vec<Row>, Vec<DVec2>) {
    let mut m = vec![Row::default(); n * n];
    let mut r = vec![DVec2::ZERO; n * n];
    for i in n + 1..n * (n - 1) - 1 {
        if i % n == 0 || (i + 1) % n == 0 || k[i] <= 0. {
            continue;
        }
        let west = face(k[i], k[i - 1]);
        let east = face(k[i], k[i + 1]);
        let north = face(k[i], k[i - n]);
        let south = face(k[i], k[i + n]);
        let center = west + east + north + south;
        if center == 0. {
            continue;
        }
        // Incomplete LDLᵀ on the five diagonals. The small floor also
        // pins an arbitrary potential in a disconnected single-cell pond.
        let d = center - west * west * m[i - 1].inv - north * north * m[i - n].inv;
        m[i] = Row {
            west,
            east,
            north,
            south,
            center,
            inv: 1. / d.max(center * 0.01),
        };
        r[i] = dvec2(east - west, south - north);
    }
    (m, r)
}

fn condition(m: &[Row], n: usize, r: &[DVec2], z: &mut [DVec2]) -> DVec2 {
    let span = n..m.len() - n;
    for i in span.clone() {
        let a = m[i];
        z[i] = (r[i] + z[i - 1] * a.west + z[i - n] * a.north) * a.inv;
    }
    let mut rho = DVec2::ZERO;
    for i in span.rev() {
        let a = m[i];
        z[i] += (z[i + 1] * a.east + z[i + n] * a.south) * a.inv;
        rho += r[i] * z[i];
    }
    rho
}

// Preconditioned conjugate gradients, independent step sizes for both
// pressure gradients. The outer ring has zero correction, even when
// the same chart is centred on different absolute coordinates.
fn potentials(n: usize, k: &[f64]) -> (Vec<DVec2>, usize) {
    let (m, mut r) = system(n, k);
    let mut phi = vec![DVec2::ZERO; n * n];
    let mut z = phi.clone();
    let mut d = phi.clone();
    let mut rho = condition(&m, n, &r, &mut z);
    let tolerance = rho * 1e-12 + DVec2::splat(1e-19);
    let mut beta = DVec2::ZERO;
    let mut iterations = 0;
    while rho.cmpgt(tolerance).any() && iterations < n + 12 {
        for i in n..n * n - n {
            d[i] = z[i] + d[i] * beta;
        }
        let mut denom = DVec2::ZERO;
        for i in n..n * n - n {
            let a = m[i];
            z[i] = d[i] * a.center
                - d[i - 1] * a.west
                - d[i + 1] * a.east
                - d[i - n] * a.north
                - d[i + n] * a.south;
            denom += z[i] * d[i];
        }
        let tiny = DVec2::splat(1e-25);
        let step = rho / denom.max(tiny);
        for i in n..n * n - n {
            phi[i] += step * d[i];
            r[i] -= step * z[i];
        }
        let next = condition(&m, n, &r, &mut z);
        beta = next / rho.max(tiny);
        rho = next;
        iterations += 1;
    }
    (phi, iterations)
}

pub(super) fn bake(n: usize, heights: &[f32], tide: f32) -> Vec<Vec4> {
    let h: Vec<_> = heights
        .iter()
        .map(|&v| f64::from((v + tide).max(0.)))
        .collect();
    // Linear bottom resistance increases on the last few metres of
    // shoal. Damp currents on the foreshore as the tide uncovers it.
    let k: Vec<_> = h.iter().map(|&v| v * (v / 4.).min(1.).sqrt()).collect();
    let (phi, _iterations) = potentials(n, &k);
    let mut out = vec![Vec4::new(1., 0., 0., 1.); n * n];
    for i in n + 1..n * (n - 1) - 1 {
        if i % n == 0 || (i + 1) % n == 0 {
            continue;
        }
        if h[i] <= 0. {
            out[i] = Vec4::ZERO;
            continue;
        }
        // Reconstruct the velocity at the cell centre from conservative
        // discharges through its two faces, not through dry neighbours.
        let velocity = |stride: usize, axis: DVec2| {
            let a = i - stride;
            let b = i + stride;
            let left = (axis + phi[i] - phi[a]) * face(k[a], k[i]);
            let right = (axis + phi[b] - phi[i]) * face(k[b], k[i]);
            ((left + right) * (0.5 / h[i])).as_vec2()
        };
        let x = velocity(1, DVec2::X);
        let z = velocity(n, DVec2::Y);
        out[i] = Vec4::new(x.x, x.y, z.x, z.y);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bay;
    use glam::vec2;
    #[test]
    fn flux_in_each_wet_cell_balances_on_the_chart() {
        let n = bay::CURRENT_GRID;
        let dx = bay::WIDTH / n as f32;
        let first = bay::CENTER - (bay::WIDTH - dx) * 0.5;
        let h = (0..n * n)
            .map(|i| {
                let p = first + vec2((i % n) as f32, (i / n) as f32) * dx;
                f64::from(bay::sounding(p))
            })
            .collect::<Vec<_>>();
        for tide in [-2.5, 0., 2.5] {
            let k = h
                .iter()
                .map(|&d| {
                    let x = (d + tide).max(0.);
                    x * (x / 4.).min(1.).sqrt()
                })
                .collect::<Vec<_>>();
            let (phi, count) = potentials(n, &k);
            let mut max = 0f64;
            let mut sq = 0f64;
            let mut wet = 0;
            for i in n + 1..n * (n - 1) - 1 {
                if k[i] == 0. || i % n == 0 || (i + 1) % n == 0 {
                    continue;
                }
                let mut flow = DVec2::ZERO;
                for (j, axis) in [
                    (i - 1, -DVec2::X),
                    (i + 1, DVec2::X),
                    (i - n, -DVec2::Y),
                    (i + n, DVec2::Y),
                ] {
                    let flux = face(k[i], k[j]) * (axis + phi[j] - phi[i]);
                    if h[j] + tide <= 0. {
                        assert_eq!(flux, DVec2::ZERO);
                    }
                    flow += flux;
                }
                assert!(flow.is_finite());
                max = max.max(flow.length());
                sq += flow.length_squared();
                wet += 1;
            }
            let rms = (sq / wet as f64).sqrt();
            eprintln!(
                "Chart at {tide:+.2} m, {count} iterations: net discharge/m RMS {rms:.7}, max {max:.7} m²/s"
            );
            assert!(rms < 0.0001 && max < 0.002);
        }
    }
}
