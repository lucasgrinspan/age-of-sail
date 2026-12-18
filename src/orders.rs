//! Small text files of helm and rig orders. No positions, attitudes, speeds,
//! wind overrides or hidden assistance. The crew executes them at tick edges.
use crate::logbook::{Front, Log};
use anyhow::{Context, Result, bail, ensure};
use passage::{HZ, Issued, Launch, Order, Scenario, ShipSpec};
use soundscape::Cue;
use std::sync::Arc;

#[derive(Clone)]
pub struct Program {
    log: Arc<Log>,
    until: Option<u64>,
}

pub fn load(path: &str) -> Result<Program, String> {
    let read = || -> Result<Program> {
        let text = std::fs::read_to_string(path)?;
        Program::parse(&text)
    };
    read().map_err(|e| format!("{path} · {e:#}"))
}

impl Program {
    pub fn trial(scenario: Scenario) -> Self {
        let text = match scenario {
            Scenario::Calm => include_str!("../trials/calm.orders"),
            Scenario::Chop => include_str!("../trials/chop.orders"),
            Scenario::Swell => include_str!("../trials/swell.orders"),
            Scenario::Storm => include_str!("../trials/storm.orders"),
            Scenario::Squall => include_str!("../trials/squall.orders"),
            Scenario::Fleet => include_str!("../trials/fleet.orders"),
            Scenario::Night => include_str!("../trials/night.orders"),
            Scenario::Crossing => include_str!("../trials/crossing.orders"),
            Scenario::Lee => include_str!("../trials/lee.orders"),
            Scenario::Race => include_str!("../trials/race.orders"),
        };
        Self::parse(text).expect("verified built-in orders")
    }

    fn parse(text: &str) -> Result<Self> {
        let mut lines = Vec::new();
        for (i, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap().trim();
            if line.is_empty() {
                continue;
            }
            let command = parse_command(line).with_context(|| format!("line {}", i + 1))?;
            if let Some(Issued { tick, .. }) = lines.last() {
                ensure!(
                    command.tick >= *tick,
                    "time moves backwards on line {}",
                    i + 1
                );
            }
            lines.push(command);
        }
        ensure!(!lines.is_empty(), "no orders in this file");
        Ok(Self {
            log: Arc::new(Log {
                orders: lines,
                weather: vec![],
            }),
            until: None,
        })
    }

    pub fn recorded(log: Log, tick: u64) -> Self {
        Self {
            log: Arc::new(log),
            until: Some(tick),
        }
    }

    pub fn validate(&self, launch: Launch) -> Result<()> {
        let count = launch.outfit.fit(ShipSpec::new(launch.hull)).sails.len();
        for call in &self.log.orders {
            let finite = match call.order {
                Order::Sail(_, x) | Order::Canvas(x) | Order::Course(x) | Order::Helm(x) => {
                    x.is_finite()
                }
                Order::Trim(_, a) => a.is_none_or(f32::is_finite),
                _ => true,
            };
            ensure!(finite, "non-finite order at tick {}", call.tick);
            if let Order::Sail(i, _) | Order::Trim(i, _) = call.order {
                ensure!(
                    i < count,
                    "sail {} does not exist on this rig ({count} sails)",
                    i.saturating_add(1)
                );
            }
        }
        Ok(())
    }
}

/// Each line starts with elapsed simulation seconds. Fractions are rounded
/// once, to the nearest tick. The rest of the simulation uses integer time.
fn parse_command(line: &str) -> Result<Issued> {
    let mut words = line.split_whitespace();
    let seconds: f64 = words.next().context("expected time")?.parse()?;
    ensure!(
        seconds.is_finite() && (0.0..(u64::MAX / HZ) as f64).contains(&seconds),
        "invalid time"
    );
    let tick = (seconds * HZ as f64).round() as u64;
    let number = |s: &str| -> Result<f32> {
        let x: f32 = s.parse()?;
        ensure!(x.is_finite(), "expected a finite number");
        Ok(x)
    };
    let percent = |s: &str| -> Result<f32> {
        let n = number(s)?;
        ensure!(
            (0.0..=100.).contains(&n),
            "expected a percentage from 0 to 100"
        );
        Ok(n * 0.01)
    };
    let sail = |s: &str| -> Result<usize> {
        s.parse::<usize>()?
            .checked_sub(1)
            .context("sails are numbered from 1")
    };
    let order = match words.collect::<Vec<_>>().as_slice() {
        ["helm", value] => {
            let h = number(value)?;
            ensure!(h.abs() <= 1., "helm range is -1 to 1");
            Order::Helm(h)
        }
        ["course", value] => Order::Course(number(value)?.to_radians()),
        ["canvas", value] => Order::Canvas(percent(value)?),
        ["sail", index, value] => Order::Sail(sail(index)?, percent(value)?),
        ["trim", index, "auto"] => Order::Trim(sail(index)?, None),
        ["trim", index, value] => Order::Trim(sail(index)?, Some(number(value)?.to_radians())),
        ["square"] => Order::SquareYards,
        ["direct", "on"] => Order::Direct(true),
        ["direct", "off"] => Order::Direct(false),
        ["auto"] => Order::AutoTrim,
        _ => bail!("unknown order or wrong number of arguments"),
    };
    Ok(Issued {
        ship: 0,
        tick,
        order,
    })
}

#[derive(Default)]
pub struct Playback {
    program: Option<Program>,
    cursor: usize,
    weather: usize,
}

impl Playback {
    pub fn new(program: Option<Program>) -> Self {
        Self {
            program,
            cursor: 0,
            weather: 0,
        }
    }
    pub fn active(&self) -> bool {
        self.program.is_some()
    }
    pub fn recorded(&self) -> bool {
        self.program.as_ref().is_some_and(|p| p.until.is_some())
    }
    pub fn forecast(&mut self, tick: u64) -> Option<Front> {
        let front = *self.program.as_ref()?.log.weather.get(self.weather)?;
        if front.tick > tick {
            return None;
        }
        self.weather += 1;
        Some(front)
    }

    pub fn next(&mut self, tick: u64) -> Option<Order> {
        let program = self.program.as_ref()?;
        let p = &program.log.orders;
        let Some(&issued) = p.get(self.cursor) else {
            if program.until.is_none_or(|t| tick >= t) {
                self.program = None;
            }
            return None;
        };
        if issued.tick > tick {
            return None;
        }
        self.cursor += 1;
        if self.cursor == p.len() && program.until.is_none() {
            self.program = None;
        }
        Some(issued.order)
    }
}

pub fn describe(o: Order) -> (String, Cue) {
    match o {
        Order::Course(radians) => (
            format!("Steady on   {}", super::hud::bearing(radians)),
            Cue::Helm,
        ),
        Order::Helm(0.) => ("Helm amidships".into(), Cue::Helm),
        Order::Helm(h) => (
            format!(
                "{} helm   {:.0}%",
                if h < 0. { "Port" } else { "Starboard" },
                h.abs() * 100.
            ),
            Cue::Helm,
        ),
        Order::Canvas(0.) => ("Furl all sail".into(), Cue::Canvas),
        Order::Canvas(a) => (format!("Set {:.0}% canvas", a * 100.), Cue::Canvas),
        Order::Sail(i, a) => (format!("Sail {}   {:.0}%", i + 1, a * 100.), Cue::Canvas),
        Order::Trim(i, None) => (format!("Crew trim   Sail {}", i + 1), Cue::Brace),
        Order::Trim(i, Some(a)) => (
            format!("Trim sail {}   {:+.0}°", i + 1, a.to_degrees()),
            Cue::Brace,
        ),
        Order::AutoTrim => ("Crew trimming all sails".into(), Cue::Brace),
        Order::SquareYards => ("Square yards, ease sheets".into(), Cue::Brace),
        Order::Direct(d) => (
            (if d {
                "Direct helm"
            } else {
                "Helmsman on watch"
            })
            .into(),
            Cue::Helm,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_malformed_or_unavailable_orders() {
        for line in [
            "",
            "NaN helm 1",
            "-1 square",
            "0 sail 0 10",
            "0 course inf",
            "1 helm 2",
            "0 canvas 101",
            "2 auto\n1 auto",
            "0 go",
        ] {
            assert!(Program::parse(line).is_err(), "{line}");
        }
        let p = Program::parse("0 trim 75 24").unwrap();
        assert!(p.validate(Launch::default()).is_err());
    }
    #[test]
    fn same_tick_respects_source_order() {
        let mut playback = Playback::new(Some(
            Program::parse("0.5 canvas 60 # reef\n0.5 trim 1 -8\n1 trim 1 auto").unwrap(),
        ));
        assert!(playback.next(29).is_none());
        assert!(matches!(playback.next(30), Some(Order::Canvas(_))));
        assert!(matches!(playback.next(30), Some(Order::Trim(0, Some(_)))));
        assert_eq!(playback.next(60), Some(Order::Trim(0, None)));
        assert!(!playback.active());
    }
}
