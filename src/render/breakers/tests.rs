use super::*;
use crate::{
    camera::{Camera, CameraMode},
    render::{Look, Renderer, readback::OUTPUT},
};
use passage::{Launch, Scenario, Simulation};

use crate::render::readback::read_buffer;

#[test]
#[ignore = "requires a compute-capable graphics adapter"]
fn moving_crests_are_bounded_after_wrap_and_rebase() -> anyhow::Result<()> {
    let gpu = Gpu::new(&Gpu::instance(), None)?;
    let mut sim = Simulation::new(Launch::new(Scenario::Storm));
    let mut r = Renderer::new(&gpu, [800, 450], OUTPUT, &sim);
    for scenario in [
        Scenario::Calm,
        Scenario::Chop,
        Scenario::Swell,
        Scenario::Storm,
    ] {
        r.reset();
        sim = Simulation::new(Launch::new(scenario));
        let mut peak = 0;
        let mut rate = 0.;
        let mut fastest = 0f32;
        let mut highest = 0f32;
        let mut lift = 0f32;
        let mut max_points = 0;
        let mut count = 0;
        for tick in 0..2100 {
            sim.step();
            if !(320..401).contains(&tick) && tick % 2 == 1 {
                continue;
            }
            if tick == 361 {
                sim.rebase(DVec2::new(1024., -1024.));
            }
            let view = Camera::new(&sim, CameraMode::Beam).view(&sim);
            r.warm_wake(&gpu, &sim, view, Look::default());
            if tick % 30 != 0 {
                continue;
            }
            let b = &r.breakers;
            let args = read_buffer::<u32>(&gpu, &b.arguments, 0, b.arguments.size())?;
            let mut total = 0;
            for j in 0..b.count {
                let slot = (b.latest + SLOTS - j) % SLOTS;
                let pts = args[5 * SLOTS + slot];
                max_points = max_points.max(pts);
                assert!(pts <= CAPACITY, "{pts} vertices exceeded pool");
                let indices = args[5 * slot];
                assert!(indices <= pts * 18 && indices % 6 == 0);
                total += indices / 3;
            }
            peak = peak.max(total);
            rate += total as f32;
            count += 1;
            if tick % 300 == 0 || tick == 360 {
                let n = args[5 * SLOTS + b.latest];
                if n > 0 {
                    let points = read_buffer::<[Vec4; 3]>(
                        &gpu,
                        &b.vertices,
                        b.latest as u64 * u64::from(CAPACITY) * 48,
                        u64::from(n) * 48,
                    )?;
                    for [x, u, q] in points {
                        assert!(
                            x.is_finite()
                                && u.is_finite()
                                && q.is_finite()
                                && (0. ..=1.001).contains(&u.w)
                        );
                        fastest = fastest.max(u.truncate().length());
                        highest = highest.max(x.y);
                        lift = lift.max(u.y);
                    }
                }
                let grid = &b.grids[b.latest % 2];
                let wave = read_buffer::<[Vec4; 3]>(&gpu, grid, 0, grid.size())?;
                assert!(wave.iter().flatten().all(|v| v.is_finite()));
            }
        }
        eprintln!(
            "{scenario:?} {count} samples, peak {max_points} points per slice, {:.0} mean and {peak} peak triangles over 1s, max {fastest:.3} m/s, launch {lift:.3} m/s up from up to {highest:.3} m",
            rate / count as f32
        );
        if scenario == Scenario::Calm {
            assert_eq!(peak, 0);
        }
        if scenario == Scenario::Storm {
            assert!(peak > 1000 && lift > 1.);
        }
    }
    Ok(())
}
