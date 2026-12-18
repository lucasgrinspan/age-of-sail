use age_of_sail::{
    camera::{Camera, CameraMode},
    render::{Look, Sun},
};
use anyhow::{Result, ensure};
use clap::{CommandFactory, FromArgMatches, Parser, parser::ValueSource};
use passage::{HullClass, Launch, Order, Outfit, Scenario, Simulation};
use std::path::PathBuf;

mod app;
mod bridge;
mod drill;
mod forecast;
mod hud;
mod logbook;
mod orders;
mod record;
mod telemetry;

fn size_arg(s: &str) -> Result<[u32; 2], String> {
    let (w, h) = s.split_once('x').ok_or("size should be WIDTHxHEIGHT")?;
    let parse = |n: &str| {
        n.parse::<u32>()
            .ok()
            .filter(|v| (64..=8192).contains(v))
            .ok_or("expected integer from 64 to 8192".to_owned())
    };
    Ok([parse(w)?, parse(h)?])
}

fn ship_arg(name: &str) -> Result<HullClass, String> {
    HullClass::ALL
        .into_iter()
        .find(|h| h.name().eq_ignore_ascii_case(name))
        .ok_or_else(|| "expected cutter, brig, or frigate".to_string())
}

fn finite(s: &str) -> Result<f32, String> {
    s.parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or("expected a finite number".to_owned())
}

#[derive(Clone, Parser)]
#[command(
    version,
    about = "Age of Sail · a real-time ocean and sailing laboratory"
)]
struct Options {
    /// Sea trial (calm, chop, swell, storm, squall, fleet, night, crossing, lee, race)
    #[arg(long, short, default_value = "chop")]
    scenario: Scenario,
    /// Start just before a close pass or a knockdown, with the instruments open
    #[arg(long, value_enum, conflicts_with_all=["scenario","ship","outfit","seed","fleet","orders","replay","course","canvas","demo"])]
    drill: Option<drill::Drill>,
    /// Demonstrate this trial with crew orders. Any steering or rig input takes over.
    #[arg(long, conflicts_with = "orders")]
    demo: bool,
    /// Play timed crew orders from a text file (see trials/)
    #[arg(long,value_parser=orders::load,value_name="FILE")]
    orders: Option<orders::Program>,
    /// Sail a voyage saved with F6, including the launch and weather changes
    #[arg(long,value_name="FILE",conflicts_with_all=["orders","demo","scenario","ship","outfit","fleet","seed","canvas","course","wake_physics","wind_shadows","deck_water"])]
    replay: Option<PathBuf>,
    /// Player's hull and rig (cutter, brig, frigate)
    #[arg(long,value_parser=ship_arg)]
    ship: Option<HullClass>,
    /// Rig and cargo fit (standard, trader, ballast, storm)
    #[arg(long, default_value = "standard")]
    outfit: Outfit,
    /// Couple ships through their wakes. Disable to trade detail for CPU time.
    #[arg(long, value_name = "BOOL", action = clap::ArgAction::Set, default_value_t = true)]
    wake_physics: bool,
    /// Apply the moving wind shadows of other ships to the rig
    #[arg(long, value_name = "BOOL", action = clap::ArgAction::Set, default_value_t = true)]
    wind_shadows: bool,
    /// Simulate and render water shipping onto the flagship's deck
    #[arg(long, value_name = "BOOL", action = clap::ArgAction::Set, default_value_t = true)]
    deck_water: bool,
    /// Total ships including your own
    #[arg(long)]
    fleet: Option<usize>,
    #[arg(long, default_value_t = 42)]
    seed: u64,
    #[arg(long, value_enum, default_value = "chase")]
    camera: CameraMode,
    /// Window or recording resolution
    #[arg(long,default_value="1600x900",value_parser=size_arg)]
    size: [u32; 2],
    /// Orbit offset in degrees
    #[arg(long,default_value_t=0.,value_parser=finite,allow_hyphen_values=true)]
    orbit: f32,
    /// Elevation offset in degrees
    #[arg(long,default_value_t=0.,value_parser=finite,allow_hyphen_values=true)]
    elevation: f32,
    /// Camera distance factor
    #[arg(long,default_value_t=1.,value_parser=finite)]
    zoom: f32,
    /// Camera orbit speed in degrees per second
    #[arg(long,default_value_t=0.,value_parser=finite,allow_hyphen_values=true)]
    pan: f32,
    /// Ask the helmsman to hold this compass heading in degrees
    #[arg(long,value_parser=finite,allow_hyphen_values=true)]
    course: Option<f32>,
    /// Starting fraction of exposed sail, from 0 to 1
    #[arg(long,value_parser=finite)]
    canvas: Option<f32>,
    /// Override lighting without changing sea state
    #[arg(long, value_enum)]
    light: Option<Sun>,
    /// Rotate the key light around the horizon, in degrees
    #[arg(long,default_value_t=0.,value_parser=finite,allow_hyphen_values=true)]
    azimuth: f32,
    /// Optional coarse pixel presentation
    #[arg(long)]
    pixel: bool,
    /// Start with instruments hidden
    #[arg(long)]
    no_hud: bool,
    /// Plot the pilotage channel, depth, current and course in the bay
    #[arg(long, conflicts_with = "forces")]
    chart: bool,
    /// Show forces at the waterline, rudder and centres of effort
    #[arg(long)]
    forces: bool,
    /// Pick sails and drag individual trim and area orders
    #[arg(long)]
    rig_list: bool,
    /// Start on the orders and trials guide
    #[arg(long)]
    guide: bool,
    /// Open the weather editor on the current regional forecast
    #[arg(long, conflicts_with = "guide")]
    weather_panel: bool,
    /// Mute the procedural audio
    #[arg(long)]
    silent: bool,
    /// Disable lightning and its thunder
    #[arg(long)]
    no_flash: bool,
    /// Use spatial antialiasing only
    #[arg(long)]
    no_temporal: bool,
    /// Exit the live window after this many frames
    #[arg(long, group = "output")]
    window_frames: Option<u32>,
    /// Write a single offscreen PNG frame
    #[arg(long, group = "output")]
    capture: Option<PathBuf>,
    /// Write an offscreen H.264 movie using FFmpeg
    #[arg(long, group = "output")]
    clip: Option<PathBuf>,
    /// Write the flagship's state at 60 Hz to CSV without opening a window or GPU
    #[arg(long, value_name = "FILE", group = "output")]
    telemetry: Option<PathBuf>,
    /// Measure complete GPU frames after warm-up
    #[arg(long, group = "output")]
    benchmark: Option<u32>,
    /// Advance this many seconds before the first frame
    #[arg(long,default_value_t=0.,value_parser=finite)]
    time: f32,
    /// Movie or telemetry duration in seconds
    #[arg(long,default_value_t=10.,value_parser=finite)]
    duration: f32,
    /// Recording frame rate
    #[arg(long, default_value_t = 30)]
    fps: u32,
    /// Include instruments in offscreen recordings
    #[arg(long)]
    hud: bool,
}

impl Options {
    fn from_cli(matches: &clap::ArgMatches) -> Self {
        let mut o = Self::from_arg_matches(matches).unwrap_or_else(|e| e.exit());
        if let Some(drill) = o.drill {
            let original = o.clone();
            drill.install(&mut o);
            let set = |key| matches.value_source(key) == Some(ValueSource::CommandLine);
            if set("time") {
                o.time = original.time;
            }
            if set("camera") {
                o.camera = original.camera;
            }
            if set("zoom") {
                o.zoom = original.zoom;
            }
            if set("elevation") {
                o.elevation = original.elevation;
            }
            if set("orbit") {
                o.orbit = original.orbit;
            }
            o.pan = original.pan;
            o.chart = original.chart;
            o.rig_list |= original.rig_list;
            o.forces = !o.chart;
        }
        o
    }
    fn launch(&self) -> Launch {
        let mut p = Launch::new(self.scenario);
        p.hull = self.ship.unwrap_or(p.hull);
        p.ships = self.fleet.unwrap_or(p.ships);
        p.seed = self.seed;
        p.outfit = self.outfit;
        p
    }
    fn simulation(&self) -> Simulation {
        let mut sim = Simulation::new(self.launch());
        sim.set_wakes(self.wake_physics);
        sim.set_wind_shadows(self.wind_shadows);
        sim.set_deck_water(0, self.deck_water);
        if let Some(course) = self.course {
            sim.issue(0, Order::Course(course.to_radians()));
        }
        if let Some(area) = self.canvas {
            sim.issue(0, Order::Canvas(area));
        }
        sim
    }
    fn camera(&self, sim: &Simulation) -> Camera {
        let mut camera = Camera::new(sim, self.camera);
        camera.orbit.x = self.orbit.to_radians();
        camera.pan_rate = self.pan.to_radians();
        camera.orbit.y = self.elevation.to_radians();
        camera.set_zoom(self.zoom);
        camera.snap(sim);
        camera
    }
    fn look(&self) -> Look {
        Look {
            pixel: self.pixel,
            no_flash: self.no_flash,
            no_temporal: self.no_temporal,
            sun: self.light,
            azimuth: self.azimuth,
        }
    }
}

fn main() -> Result<()> {
    let mut opt = Options::from_cli(&Options::command().get_matches());
    if let Some(path) = opt.replay.take() {
        use anyhow::Context;
        logbook::restore(&path, &mut opt).with_context(|| format!("Opening {}", path.display()))?;
    }
    if let Some(program) = &opt.orders {
        program.validate(opt.launch())?;
    }
    ensure!(
        (1..=4096).contains(&opt.launch().ships),
        "--fleet must be between 1 and 4096"
    );
    ensure!(
        (1..=240).contains(&opt.fps),
        "--fps must be between 1 and 240"
    );
    ensure!(
        opt.time >= 0. && opt.duration > 0.,
        "Expected nonnegative start time and positive duration"
    );
    ensure!(
        opt.canvas.is_none_or(|f| (0.0..=1.0).contains(&f)),
        "--canvas must be in [0,1]"
    );
    ensure!(opt.benchmark != Some(0), "Expected a positive frame count");
    if let Some(path) = opt.telemetry.take() {
        telemetry::record(opt, &path)
    } else if opt.capture.is_some() || opt.clip.is_some() || opt.benchmark.is_some() {
        record::render(opt)
    } else {
        let mut options = opt;
        if options.scenario == Scenario::Race && !options.forces {
            options.chart = true;
        }
        app::run(options)
    }
}
