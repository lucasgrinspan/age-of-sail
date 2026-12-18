//! A voyage is a launch and a sparse input stream. The simulator still
//! has to sail it, including every gust, wave, control delay and contact.
//! We intentionally omit render state so a voyage can be shot from any view.
use super::{Options, orders::Program};
use anyhow::{Context, Result, ensure};
use passage::{HZ, Issued, Launch, SeaState};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Front {
    pub tick: u64,
    pub target: SeaState,
    pub seconds: f32,
    /// Only G advances the preset selector. F3 remembers its duration.
    pub preset: Option<usize>,
}

impl Front {
    fn valid(self) -> bool {
        self.preset.is_none_or(|i| i < 4)
            && crate::forecast::Forecast::valid(self.target, self.seconds)
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Log {
    pub orders: Vec<Issued>,
    pub weather: Vec<Front>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Voyage {
    version: u32,
    hz: u64,
    ticks: u64,
    launch: Launch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    drill: Option<super::drill::Drill>,
    course: Option<f32>,
    canvas: Option<f32>,
    wake_physics: bool,
    wind_shadows: bool,
    deck_water: bool,
    log: Log,
}

impl Voyage {
    fn restore(self, options: &mut Options) -> Result<()> {
        ensure!(
            self.version == 1 && self.hz == HZ,
            "unsupported voyage version or tick rate"
        );
        let l = self.launch;
        ensure!((1..=4096).contains(&l.ships), "invalid fleet size");
        ensure!(
            self.course.is_none_or(f32::is_finite)
                && self.canvas.is_none_or(|x| (0. ..=1.).contains(&x)),
            "invalid launch orders"
        );
        let weather = &self.log.weather;
        ensure!(
            weather.is_sorted_by_key(|f| f.tick)
                && weather.iter().all(|f| f.tick <= self.ticks && f.valid()),
            "invalid weather sequence"
        );
        let commands = &self.log.orders;
        ensure!(
            commands.is_sorted_by_key(|c| c.tick)
                && commands.iter().all(|c| c.tick <= self.ticks && c.ship == 0),
            "invalid crew sequence"
        );
        let program = Program::recorded(self.log, self.ticks);
        program.validate(l)?;
        options.drill = self.drill;
        options.scenario = l.scenario;
        options.ship = Some(l.hull);
        options.fleet = Some(l.ships);
        options.outfit = l.outfit;
        options.seed = l.seed;
        options.course = self.course;
        options.canvas = self.canvas;
        options.wake_physics = self.wake_physics;
        options.wind_shadows = self.wind_shadows;
        options.deck_water = self.deck_water;
        options.orders = Some(program);
        Ok(())
    }
}

pub fn restore(path: &Path, options: &mut Options) -> Result<()> {
    decode(&fs::read(path)?, options)
}

pub fn decode(bytes: &[u8], options: &mut Options) -> Result<()> {
    let voyage: Voyage = serde_json::from_slice(bytes)?;
    voyage.restore(options)
}

/// Write a complete file before publishing it. Multiple sessions in the
/// same directory cannot overwrite each other's recordings.
pub fn save(dir: &Path, options: &Options, ticks: u64, log: &Log) -> Result<PathBuf> {
    let voyage = Voyage {
        version: 1,
        hz: HZ,
        ticks,
        launch: options.launch(),
        drill: options.drill,
        course: options.course,
        canvas: options.canvas,
        wake_physics: options.wake_physics,
        wind_shadows: options.wind_shadows,
        deck_water: options.deck_water,
        log: log.clone(),
    };
    fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut temp, &voyage)?;
    temp.as_file().sync_all()?;
    let name = match voyage.drill {
        Some(super::drill::Drill::Shore) => "shore",
        Some(super::drill::Drill::Knockdown) => "knockdown",
        None => voyage.launch.scenario.id(),
    };
    for i in 1u64.. {
        let path = dir.join(format!("{name}-{i:03}.json"));
        match temp.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.error.kind() == ErrorKind::AlreadyExists => temp = e.file,
            Err(e) => return Err(e.error).context("publishing voyage"),
        }
    }
    unreachable!()
}
