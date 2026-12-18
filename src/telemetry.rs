//! A fixed-tick counterpart to a movie. Replay the same orders without
//! opening graphics or audio devices. Each row is the state visible at
//! that tick, before applying any orders for the next integration step.
use super::{Options, bridge::Bridge, record::start_tick};
use anyhow::{Context, Result};
use glam::Vec3Swizzles;
use passage::HZ;
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};

pub fn record(options: Options, path: &Path) -> Result<()> {
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let file = File::create(path).with_context(|| format!("Creating {}", path.display()))?;
    let mut data = BufWriter::new(file);
    write_ticks(&mut data, options)?;
    data.flush()?;
    eprintln!("Wrote {}", path.display());
    Ok(())
}

fn write_ticks(mut out: impl Write, options: Options) -> std::io::Result<()> {
    let count = (f64::from(options.duration) * HZ as f64).round().max(1.) as u64;
    let mut c = Bridge::new(options);
    for _ in 0..start_tick(&c) {
        c.step();
    }
    writeln!(
        out,
        "tick,seconds,east_m,up_m,south_m,heading_deg,roll_deg,pitch_deg,tilt_deg,turn_deg_s,log_m_s,sog_m_s,helm,rudder_deg,canvas_pct,wet_sail_m2,deck_m3,clearance_m,grounded"
    )?;
    for row in 0..count {
        if row > 0 {
            c.step();
        }
        let s = c.sim.player();
        let p = c.sim.absolute_xz(0).unwrap();
        let tick = c.sim.tick;
        write!(
            out,
            "{tick},{:.6},{:.5},{:.5},{:.5},",
            tick as f64 / HZ as f64,
            p.x,
            s.position.y,
            p.y
        )?;
        for value in [
            s.heading().to_degrees(),
            s.roll().to_degrees(),
            s.pitch().to_degrees(),
            c.mast_tilt(),
            s.heading_rate().to_degrees(),
            s.log_speed(),
            s.velocity.xz().length(),
            s.orders.helm,
            s.rudder.to_degrees(),
            s.canvas() * 100.,
            s.submerged_sail_area(),
        ] {
            write!(out, "{value:.5},")?;
        }
        if let Some(water) = s.deck_water() {
            write!(out, "{:.6}", water.volume())?;
        }
        write!(out, ",")?;
        if let Some(gap) = c.sim.under_keel() {
            write!(out, "{gap:.5}")?;
        }
        writeln!(out, ",{}", u8::from(c.sim.grounded))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn a_seek_reports_the_same_rows_as_a_continuous_run() {
        let mut options = Options::parse_from([
            "test",
            "--telemetry",
            "run.csv",
            "--demo",
            "--duration",
            "1.5",
        ]);
        let mut all = Vec::new();
        write_ticks(&mut all, options.clone()).unwrap();
        options.time = 1.25;
        options.duration = 0.25;
        let mut part = Vec::new();
        write_ticks(&mut part, options).unwrap();
        let all = String::from_utf8(all).unwrap();
        let part = String::from_utf8(part).unwrap();
        assert_eq!(part.lines().count(), 16);
        assert_eq!(all.lines().count(), 91);
        assert!(part.lines().skip(1).eq(all.lines().skip(76)));
        let fields = |row: &str| row.split(',').count();
        assert!(all.lines().all(|row| fields(row) == 19));
        assert!(part.lines().nth(1).unwrap().starts_with("75,1.250000,"));
        assert!(part.lines().last().unwrap().ends_with(",0.000000,,0"));
    }
}
