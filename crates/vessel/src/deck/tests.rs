use super::*;
use crate::HullClass;
use glam::Vec3Swizzles;

const STEP: f32 = 1. / 60.;

fn steady() -> Frame {
    Frame {
        gravity: Vec3::NEG_Y * G,
        alpha: Vec3::ZERO,
        omega: Vec3::ZERO,
        center: Vec3::ZERO,
        up: 1.,
    }
}

fn tank(nx: usize, nz: usize, dx: f32, field: impl Fn(Vec2) -> (f32, f32)) -> DeckWater {
    let mut deck = DeckWater {
        size: [nx, nz],
        spacing: Vec2::splat(dx),
        bed: Vec::new(),
        cells: Vec::new(),
        sites: Vec::new(),
        x_faces: Vec::new(),
        z_faces: Vec::new(),
        edges: Vec::new(),
        changes: vec![flow::Change::default(); nx * nz],
        volume: 0.,
        inflow: 0.,
        outflow: 0.,
        last_dt: STEP,
    };
    for j in 0..nz {
        for i in 0..nx {
            let idx = j * nx + i;
            let x = (i as f32 + 0.5 - 0.5 * nx as f32) * dx;
            let z = (j as f32 + 0.5 - 0.5 * nz as f32) * dx;
            let (bed, depth) = field(Vec2::new(x, z));
            deck.bed.push(bed);
            deck.cells.push(DeckCell {
                depth,
                ..Default::default()
            });
            deck.sites.push((idx, Vec3::new(x, bed, z)));
            if i + 1 < nx {
                deck.x_faces.push(idx);
            }
            if j + 1 < nz {
                deck.z_faces.push(idx);
            }
        }
    }
    deck.volume = deck.cells.iter().map(|cell| cell.depth as f64).sum::<f64>() as f32 * dx * dx;
    deck
}

#[test]
fn still_lake_crossing_a_sill_and_dry_island() {
    let mut deck = tank(40, 22, 0.125, |p| {
        let bank = (p.x.abs() - 1.25).max(p.y.abs() - 0.5).max(0.);
        let obstacle: f32 = if p.length() < 0.25 { 1. } else { 0.125 };
        let bed = bank.max(obstacle);
        (bed, (0.625 - bed).max(0.))
    });
    let initial = deck.clone();
    for _ in 0..180 {
        let impulse = deck.evolve(STEP, steady());
        assert!(impulse.force.xz().length() < 1e-5);
    }
    for (old, cell) in initial.cells.iter().zip(&deck.cells) {
        assert_eq!(old.depth, cell.depth);
        assert_eq!(cell.velocity, Vec2::ZERO);
    }
    assert_eq!(initial.volume, deck.volume);
}

#[test]
fn dam_break_converges_to_ritter_rarefaction() {
    let mut last_error = f32::INFINITY;
    for n in [80, 160, 320] {
        let dx = 12. / n as f32;
        let mut deck = tank(n, 1, dx, |p| (0., if p.x < 0. { 1. } else { 0. }));
        let mut expected = deck.volume;
        let ticks = 36;
        for _ in 0..ticks {
            deck.evolve(STEP, steady());
            expected -= deck.outflow * STEP;
            assert!((deck.volume - expected).abs() < 1e-5);
        }
        // Dry right bed, initial unit head to the left. The two ends of
        // this long channel remain outside the rarefaction fan.
        let time = ticks as f32 * STEP;
        let c = G.sqrt();
        let mut error = 0.;
        for &(i, p) in &deck.sites {
            let exact = ((2. * c - p.x / time) / (3. * c)).clamp(0., 1.).powi(2);
            error += dx * (deck.cells[i].depth - exact).abs();
        }
        assert!(error < last_error, "L1 error {error} at {n} cells");
        last_error = error;
        if n == 320 {
            let mid = deck.cells[n / 2];
            assert!((mid.depth - 4. / 9.).abs() < 0.03);
            assert!((mid.velocity.x - 2. * c / 3.).abs() < 0.12);
        }
    }
    assert!(last_error < 0.11);
}

#[test]
fn colliding_streams_spread_under_zero_apparent_weight() {
    let mut deck = tank(81, 1, 0.3, |p| {
        if p.x.abs() > 12. {
            (20., 0.)
        } else {
            (0., 0.2)
        }
    });
    for &(i, p) in &deck.sites {
        if deck.cells[i].depth > 0. && p.x != 0. {
            deck.cells[i].velocity.x = -3. * p.x.signum();
        }
    }
    let energy = |d: &DeckWater| {
        d.cells
            .iter()
            .map(|c| c.depth * c.velocity.length_squared())
            .sum::<f32>()
    };
    let initial = energy(&deck);
    let mut unloaded = steady();
    unloaded.gravity = Vec3::ZERO;
    let mut peak = 0_f32;
    for _ in 0..75 {
        let impulse = deck.evolve(STEP, unloaded);
        assert_eq!(impulse.force.y, 0.);
        assert!(energy(&deck) <= initial);
        peak = deck.cells.iter().map(|c| c.depth).fold(peak, f32::max);
    }
    // Without pressure from the rapidly rising bore the opposing
    // streams concentrate in the middle column and keep piling up.
    assert!((0.4..2.).contains(&peak), "peak depth {peak}");
}

#[test]
fn pressure_on_fittings_and_bed_shear_balance_layer_momentum() {
    let mut deck = tank(34, 14, 0.2, |p| {
        if p.x.abs() > 3. || p.y.abs() > 1. || p.length() < 0.3 {
            (2., 0.)
        } else {
            (0., if p.x < 0. { 0.25 } else { 0.125 })
        }
    });
    for c in &mut deck.cells {
        if c.depth > 0. {
            c.velocity = Vec2::new(1.2, -0.8);
        }
    }
    let momentum = |d: &DeckWater| d.cells.iter().map(|c| c.depth * c.velocity).sum::<Vec2>();
    let initial = momentum(&deck);
    let mut reaction = Vec2::ZERO;
    for _ in 0..60 {
        reaction += deck.evolve(STEP, steady()).force.xz();
        assert!((momentum(&deck) + reaction - initial).length() < 0.001);
    }
}

#[test]
fn moving_layer_loads_the_low_side() {
    let mut deck = tank(40, 12, 0.125, |p| {
        if p.x.abs() > 2. || p.y.abs() > 0.5 {
            (1., 0.)
        } else {
            (0., 0.125)
        }
    });
    let mut frame = steady();
    frame.gravity.x = 2.;
    let mut torque = 0.;
    for _ in 0..32 {
        torque += deck.evolve(STEP, frame).torque.z;
    }
    let centroid = deck
        .sites
        .iter()
        .map(|&(i, p)| p.x * deck.cells[i].depth)
        .sum::<f32>()
        * deck.spacing.x
        * deck.spacing.y
        / deck.volume;
    assert!(centroid > 0.18);
    assert!(torque < 0.);
}

#[test]
fn one_offset_column_has_analytic_added_mass_and_moment() {
    let spec = ShipSpec::new(HullClass::Cutter).with_load(3000., Vec3::new(1., -1., 1.));
    let ship = Ship::new(spec.into(), Vec3::ZERO, 0.);
    let mut deck = tank(1, 1, 2., |_| (1., 0.5));
    let p = Vec3::new(1.5, 1., -4.);
    deck.sites[0].1 = p;
    let mass = SEA_DENSITY * deck.volume;
    let body = ship.inertia;
    let arm = (p - body.center).cross(Vec3::Y);
    let inv = 1. / body.mass + arm.dot(body.inverse * arm);
    let expected = G * mass / (1. + mass * inv);
    let frame = deck.frame(&ship, &Loads::default());
    let impulse = deck.evolve(STEP, frame);
    let scale = SEA_DENSITY * deck.spacing.x * deck.spacing.y / STEP;
    assert!((impulse.force.y * scale + expected).abs() < 0.01);
    let actual = scale * impulse.torque;
    assert!((actual.x - p.z * expected).abs() < 0.05);
    assert!((actual.z + p.x * expected).abs() < 0.05);
}

#[test]
fn brief_unloading_keeps_the_sheet_and_inversion_sheds_it() {
    let mut deck = tank(8, 4, 0.3, |_| (0., 0.08));
    let initial = deck.volume;
    let mut airborne = steady();
    airborne.gravity = 4. * Vec3::Y;
    for _ in 0..4 {
        let impulse = deck.evolve(STEP, airborne);
        assert_eq!(impulse.force.y, 0.);
    }
    for _ in 0..10 {
        deck.evolve(STEP, steady());
    }
    assert_eq!(deck.volume, initial);
    let mut upside_down = steady();
    upside_down.gravity = G * Vec3::Y;
    upside_down.up = -1.;
    let mut shed = 0.;
    for _ in 0..60 {
        let impulse = deck.evolve(STEP, upside_down);
        shed += deck.outflow * STEP;
        assert_eq!(impulse.force.y, 0.);
    }
    assert!((initial - shed).abs() < 1e-6);
    assert_eq!(deck.volume, 0.);
    assert!(
        deck.cells
            .iter()
            .all(|c| c.depth == 0. && c.velocity == Vec2::ZERO && c.foam == 0.)
    );
}
