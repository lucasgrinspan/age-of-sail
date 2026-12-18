//! Trace individual strips across a skipped frame and a change of chart.
use super::*;
use crate::{
    camera::{Camera, CameraMode},
    render::{Look, Renderer, readback::OUTPUT},
};
use glam::{DVec2, Vec4Swizzles};
use passage::{Launch, Scenario, Simulation};

fn read(gpu: &Gpu, points: &Buffer) -> anyhow::Result<Vec<[Vec4; 3]>> {
    crate::render::readback::read_buffer(gpu, points, 0, points.size())
}

#[test]
#[ignore = "requires a compute-capable graphics adapter"]
fn spray_keeps_its_momentum_when_the_ship_moves_or_rebases() -> anyhow::Result<()> {
    let gpu = Gpu::new(&Gpu::instance(), None)?;
    let mut sim = Simulation::new(Launch::new(Scenario::Chop));
    let mut r = Renderer::new(&gpu, [640, 360], OUTPUT, &sim);
    let render = |sim: &Simulation, r: &mut Renderer| {
        let view = Camera::new(sim, CameraMode::Beam).view(sim);
        r.warm_wake(&gpu, sim, view, Look::default());
    };
    for i in 0..840 {
        sim.step();
        if i >= 750 {
            render(&sim, &mut r);
        }
    }
    let before = read(&gpu, &r.sheets.points)?;
    let origin = sim.player().position;
    let t = sim.ocean.time();
    let shift = sim.rebase(DVec2::new(1024., -1024.));
    for _ in 0..3 {
        sim.step();
    }
    render(&sim, &mut r);
    let after = read(&gpu, &r.sheets.points)?;
    let center = sim.player().position - Vec3::new(shift.x, 0., shift.y);
    let dt = (sim.ocean.time() - t) as f32;
    let elapsed = (sim.ocean.time() * RATE).floor() as usize - (t * RATE).floor() as usize;
    let pairs = before
        .iter()
        .zip(after.iter().skip(elapsed * TRACKS as usize));
    let mut count = 0;
    let mut peak = 0f32;
    let mut error = 0f32;
    for (&[p, v, phase], &[next, velocity, clock]) in pairs {
        assert!(next.is_finite() && velocity.is_finite() && clock.is_finite());
        if p.w < 0.4 || next.w < 0.4 || phase.y < 0.07 {
            continue;
        }
        assert!((clock.y - phase.y - dt).abs() < 1e-5);
        assert!((velocity.y - v.y + 9.81 * dt).abs() < 1e-4);
        let predicted = origin + p.xyz() + 0.5 * dt * (v.xyz() + velocity.xyz());
        let actual = center + next.xyz();
        peak = peak.max(v.y.abs());
        error = error.max(actual.distance(predicted));
        count += 1;
    }
    eprintln!(
        "{count} parcels in flight, peak vertical speed {peak:.3} m/s, maximum trajectory error {error:.5} m"
    );
    assert!(count > 35 && peak > 0.8 && error < 0.01);
    Ok(())
}
