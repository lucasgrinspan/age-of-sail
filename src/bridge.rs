//! Captain's controls. Key edges produce orders. Holding a key changes
//! orders on the simulation clock, independent of OS key repeat and FPS.
use super::{
    Options,
    drill::Drill,
    forecast::Forecast,
    logbook::{self, Front, Log},
    orders::{self, Playback, Program},
};
use age_of_sail::{
    camera::Camera,
    render::{Look, Sun, lightning},
};
use glam::Vec3Swizzles;
use passage::{HZ, HullClass, Order, Outfit, STEP, Scenario, Simulation};
use soundscape::{Cue, Scene};
use std::collections::{HashSet, VecDeque};
use winit::keyboard::KeyCode::{self, *};

#[derive(Default)]
pub struct Outcome {
    pub restart: bool,
    pub cue: Option<Cue>,
    pub mute: bool,
}

/// Short presses on the wheel request a modest change of course. For
/// sustained helm use the ship's actual turn, with a little lead to brake.
struct Turn {
    sign: f32,
    minimum: f32,
    tick: u64,
}

pub struct Bridge {
    pub options: Options,
    // Stock drills carry fixed seeds. Switching back to a normal trial
    // restores the captain's original seed and instrument preferences.
    before_drill: Option<(u64, bool, bool)>,
    pub sim: Simulation,
    pub camera: Camera,
    pub look: Look,
    pub selected: usize,
    pub notice: String,
    pub help: bool,
    pub weather: Option<Forecast>,
    weather_duration: f32,
    weather_until: f64,
    pub hud: bool,
    pub paused: bool,
    pub sail_list: bool,
    pub track: VecDeque<glam::Vec2>,
    pub muted: bool,
    pub display_speed: f32,
    pub least_clearance: Option<f32>,
    pub first_contact: Option<u64>,
    pub peak_tilt: f32,
    pub reef_at: Option<u64>,
    pub playback: Playback,
    log: Log,
    last_call: Option<(Cue, u64)>,
    notice_tick: u64,
    sail_tick: Option<u64>,
    weather_index: usize,
    held: HashSet<KeyCode>,
    turn: Option<Turn>,
    next_canvas: u64,
    next_sail: u64,
    next_brace: u64,
    thunder: bool,
}

fn cycle<T: std::marker::Copy + Eq>(list: &[T], old: T) -> T {
    let index = list.iter().position(|item| *item == old).unwrap_or(0);
    list[(index + 1) % list.len()]
}

const TRIAL_KEYS: [KeyCode; Scenario::ALL.len()] = [
    Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Digit0,
];

impl Bridge {
    pub fn new(options: Options) -> Self {
        let mut sim = options.simulation();
        sim.trace_forces(options.forces);
        let program = options
            .orders
            .clone()
            .or_else(|| options.demo.then(|| Program::trial(sim.launch.scenario)));
        let camera = options.camera(&sim);
        let look = options.look();
        let display_speed = sim.player().log_speed();
        let weather_index = match sim.launch.scenario {
            Scenario::Calm => 0,
            Scenario::Swell => 2,
            Scenario::Storm => 3,
            _ => 1,
        };
        Self {
            sim,
            before_drill: options.drill.map(|_| (42, false, false)),
            playback: Playback::new(program),
            log: Log::default(),
            last_call: None,
            camera,
            look,
            selected: 0,
            notice: String::new(),
            notice_tick: 0,
            sail_tick: None,
            sail_list: options.rig_list,
            track: VecDeque::new(),
            paused: false,
            help: options.guide,
            weather: None,
            weather_duration: 18.,
            weather_until: 0.,
            hud: !options.no_hud,
            muted: options.silent,
            held: HashSet::new(),
            turn: None,
            next_canvas: 0,
            next_sail: 0,
            next_brace: 0,
            weather_index,
            display_speed,
            least_clearance: None,
            first_contact: None,
            peak_tilt: 0.,
            reef_at: None,
            thunder: false,
            options,
        }
    }

    pub fn announce(&mut self, text: impl Into<String>) {
        self.notice = text.into();
        self.notice_tick = self.sim.tick;
    }
    pub fn mast_tilt(&self) -> f32 {
        let up = self.sim.player().orientation * glam::Vec3::Y;
        up.y.clamp(-1., 1.).acos().to_degrees()
    }

    pub fn announcement(&self) -> &str {
        if self.sim.tick - self.notice_tick < HZ * 3 {
            &self.notice
        } else {
            ""
        }
    }
    pub fn show_chart(&self) -> bool {
        self.options.chart && self.sim.launch.in_bay() && !self.options.forces
    }

    pub fn show_sails(&self) -> bool {
        self.sail_list || self.sail_tick.is_some_and(|t| self.sim.tick - t < HZ * 5)
    }
    pub fn stopped(&self) -> bool {
        self.paused || self.help || self.weather.is_some()
    }

    pub fn open_weather(&mut self) {
        self.clear_keys();
        self.help = false;
        self.weather = Some(Forecast::new(
            self.sim.ocean.target(),
            self.sim.ocean.time(),
            self.weather_duration,
        ));
    }

    pub fn apply_weather(&mut self) {
        let Some(editor) = self.weather.take() else {
            return;
        };
        let (target, seconds) = editor.finish();
        self.order_weather(target, seconds, None);
    }

    fn order_weather(&mut self, target: passage::SeaState, seconds: f32, preset: Option<usize>) {
        if self.playback.recorded() {
            self.take_over();
        }
        self.set_weather(Front {
            tick: self.sim.tick,
            target,
            seconds,
            preset,
        });
    }

    fn set_weather(&mut self, front: Front) {
        self.log.weather.push(front);
        self.weather_until = self.sim.ocean.time() + f64::from(front.seconds);
        self.sim.set_weather(front.target, front.seconds);
        if let Some(i) = front.preset {
            self.weather_index = i;
            self.announce(format!(
                "Forecast   {}",
                ["Glassy water", "Short chop", "Long swell", "Storm"][i]
            ));
        } else {
            self.weather_duration = front.seconds;
            self.announce("Setting new weather");
        }
    }

    pub fn weather_remaining(&self) -> f32 {
        (self.weather_until - self.sim.ocean.time()).max(0.) as f32
    }
    pub fn sound(&self) -> Scene {
        let v = self.camera.view(&self.sim);
        let weather = self.sim.weather();
        let ship = self.sim.player();
        let right = (v.target - v.eye).cross(v.up).normalize_or_zero();
        let mut s = Scene::from_ship(ship, right, weather.rain, weather.storm);
        s.distance = ship.position.distance(v.eye);
        if let Some(surf) = self.sim.surf() {
            let listener = v.eye - self.sim.chart_offset().extend(0.).xzy();
            let mut moment = 0.;
            for hit in surf.impacts() {
                let ray = hit.position - listener;
                let power = hit.power() / (1. + ray.length_squared() / 1024.);
                s.shore += power;
                moment += power * right.dot(ray.normalize_or_zero());
            }
            s.shore_pan = moment / s.shore.max(0.001);
        }
        s
    }
    pub fn issue(&mut self, order: Order) {
        self.take_over();
        self.command(order);
    }

    fn command(&mut self, order: Order) {
        if let Some(call) = self.sim.issue(0, order) {
            if self.options.drill == Some(Drill::Knockdown)
                && matches!(call.order, Order::Canvas(v) if v<=0.35)
            {
                self.reef_at.get_or_insert(call.tick);
            }
            self.log.orders.push(call);
        }
    }

    /// An order from a human always takes precedence. If a timed hard-over
    /// command was in effect, don't leave the helm latched indefinitely.
    fn take_over(&mut self) {
        if self.playback.active() {
            self.playback = Playback::default();
            self.options.demo = false;
            self.options.orders = None;
            if self.sim.heading_order().is_none() && self.sim.player().orders.helm != 0. {
                let command = if self.sim.player().orders.direct {
                    Order::Helm(0.)
                } else {
                    Order::Course(self.sim.player().heading())
                };
                self.command(command);
            }
        }
    }

    fn wheel(&mut self) {
        let port = self.held.contains(&KeyA) || self.held.contains(&ArrowLeft);
        let starboard = self.held.contains(&KeyD) || self.held.contains(&ArrowRight);
        use std::f32::consts::{PI, TAU};
        let wrap = |v: f32| (v + PI).rem_euclid(TAU) - PI;
        let p = self.sim.player();
        if port != starboard {
            let sign = if port { -1. } else { 1. };
            let base = self
                .sim
                .heading_order()
                .filter(|h| wrap(*h - p.heading()).abs() < 0.47)
                .unwrap_or(p.heading());
            if self.turn.as_ref().is_none_or(|old| old.sign != sign) {
                self.turn = Some(Turn {
                    sign,
                    minimum: base + sign * 5f32.to_radians(),
                    tick: self.sim.tick,
                });
            }
            self.issue(Order::Helm(sign));
        } else if p.orders.direct {
            self.turn = None;
            self.issue(Order::Helm(0.));
        } else {
            let mut next = p.heading() + p.heading_rate() * 0.50;
            if let Some(turn) = self.turn.take()
                && !port
                && self.sim.tick - turn.tick <= HZ
                && wrap(turn.minimum - next) * turn.sign > 0.
            {
                next = turn.minimum;
            }
            self.issue(Order::Course(next));
        }
    }

    pub fn clear_keys(&mut self) {
        let steering = [KeyA, KeyD, ArrowLeft, ArrowRight]
            .iter()
            .any(|k| self.held.contains(k));
        self.held.clear();
        self.turn = None;
        if steering {
            self.wheel();
        }
    }

    pub fn course(&mut self, angle: f32) {
        self.clear_keys();
        self.issue(Order::Course(angle));
        self.announce(format!("Steady on  {}", super::hud::bearing(angle)));
    }

    fn adjust(&mut self, key: KeyCode, pressed: bool) {
        let i = self.selected;
        let now = self.sim.tick;
        match key {
            KeyW | KeyS if pressed || now >= self.next_canvas => {
                let delta = if key == KeyW { 0.10 } else { -0.10 };
                let target = (self.sim.player().target_canvas() + delta).clamp(0., 1.);
                self.issue(Order::Canvas(target));
                self.next_canvas = now + if pressed { 19 } else { 7 };
                self.announce(format!(
                    "{}   {:.0}%",
                    if delta > 0. {
                        "Make sail"
                    } else {
                        "Shorten sail"
                    },
                    target * 100.
                ));
            }
            ArrowUp | ArrowDown if pressed || now >= self.next_sail => {
                let sail = &self.sim.player().sails[i];
                let amount = if key == ArrowUp { 0.2 } else { -0.2 };
                self.issue(Order::Sail(i, sail.target + amount));
                self.next_sail = now + if pressed { 17 } else { 8 };
                self.sail_tick = Some(now);
            }
            KeyQ | KeyE if pressed || now >= self.next_brace => {
                let sail = &self.sim.player().sails[i];
                let sign = if key == KeyE { 1. } else { -1. };
                let angle = sail.trim.unwrap_or(sail.angle)
                    + sign
                        * if pressed {
                            3f32.to_radians()
                        } else {
                            STEP * 1.34
                        };
                self.issue(Order::Trim(i, Some(angle)));
                self.next_brace = now + if pressed { 9 } else { 1 };
                self.sail_tick = Some(now);
            }
            _ => {}
        }
    }

    fn next_pass(&self) -> f32 {
        if self.options.course == Some(334.) {
            333.
        } else {
            334.
        }
    }

    pub fn enter_label(&self) -> &'static str {
        if self.playback.active() {
            return "Enter    Take over";
        }
        match self.options.drill {
            Some(Drill::Shore) if self.next_pass() == 333. => "Enter    Try 333°",
            Some(Drill::Shore) => "Enter    Try 334°",
            Some(Drill::Knockdown) => "Enter    Retry drill",
            None => "Enter    Watch demo",
        }
    }

    fn select_drill(&mut self, drill: Drill, pass: Option<f32>) -> Outcome {
        let previous =
            self.before_drill
                .unwrap_or((self.options.seed, self.options.forces, self.sail_list));
        let mut options = self.options.clone();
        drill.install(&mut options);
        if drill == Drill::Shore && pass.is_some() {
            options.course = pass;
        }
        options.light = None;
        options.azimuth = 0.;
        let outcome = self.relaunch(options, None, false);
        self.options.time = drill.start();
        self.before_drill = Some(previous);
        self.hud = true;
        self.options.no_hud = false;
        outcome
    }

    /// A demo and a hand-steered launch share exactly the same starting
    /// conditions. Keep the user's display, sound and physics preferences.
    pub fn select_trial(&mut self, scenario: Scenario, demo: bool) -> Outcome {
        let mut options = self.options.clone();
        if let Some((seed, forces, rig)) = self.before_drill {
            options.drill = None;
            options.seed = seed;
            options.forces = forces;
            options.rig_list = rig;
        }
        options.demo = demo;
        options.orders = None;
        options.scenario = scenario;
        options.chart = options.scenario == Scenario::Race && !options.forces;
        options.light = None;
        options.azimuth = 0.;
        options.fleet = None;
        options.ship = None;
        options.course = None;
        options.canvas = None;
        options.camera = Default::default();
        options.pan = 0.;
        options.orbit = 0.;
        options.zoom = 1.;
        options.elevation = 0.;
        options.outfit = Outfit::Standard;
        self.relaunch(options, None, false)
    }

    fn relaunch(&mut self, mut options: Options, message: Option<&str>, replay: bool) -> Outcome {
        options.time = 0.;
        options.guide = false;
        options.weather_panel = false;
        options.no_hud = !self.hud;
        options.pixel = self.look.pixel;
        options.silent = self.muted;
        options.no_flash = self.look.no_flash;
        let mut next = Self::new(options);
        if replay {
            next.before_drill = self.before_drill;
            next.camera = self.camera.clone();
            next.camera.snap(&next.sim);
            next.look = self.look;
            next.sail_list = self.sail_list;
        }
        *self = next;
        if let Some(msg) = message {
            self.announce(msg);
        }
        Outcome {
            restart: true,
            ..Outcome::default()
        }
    }

    pub fn key(&mut self, key: KeyCode, pressed: bool) -> Outcome {
        let mut result = Outcome::default();
        if self.weather.is_some() {
            if pressed {
                match key {
                    F3 | Escape => self.weather = None,
                    Enter | NumpadEnter => self.apply_weather(),
                    _ => self.weather.as_mut().unwrap().key(key),
                }
            }
            return result;
        }
        if !pressed {
            if self.held.remove(&key) && matches!(key, KeyA | KeyD | ArrowLeft | ArrowRight) {
                self.wheel();
            }
            return result;
        }
        if self.help
            && !TRIAL_KEYS.contains(&key)
            && !matches!(
                key,
                F1 | F3 | F5 | F6 | F7 | F8 | Escape | Enter | KeyB | KeyN | Tab | Backspace
            )
        {
            return result;
        }
        if !self.held.insert(key) {
            return result;
        }

        if matches!(key, F7 | F8) {
            return self.select_drill(
                if key == F7 {
                    Drill::Shore
                } else {
                    Drill::Knockdown
                },
                None,
            );
        }
        if key == F3 {
            self.open_weather();
            return result;
        }
        if key == F1 || (self.help && key == Escape) {
            self.clear_keys();
            self.help = !self.help;
            return result;
        }
        if key == Escape {
            self.clear_keys();
            self.paused = !self.paused;
            return result;
        }
        if key == F6 {
            let path = std::path::Path::new("captures");
            self.hud = true;
            self.help = false;
            match logbook::save(path, &self.options, self.sim.tick, &self.log) {
                Ok(file) => {
                    let message = format!("Saved   {}", file.display());
                    eprintln!("{message}");
                    self.announce(message);
                }
                Err(e) => {
                    eprintln!("Saving voyage failed: {e:#}");
                    self.announce("Could not save in captures/");
                }
            }
            return result;
        }
        if key == Enter && self.playback.active() {
            self.take_over();
            self.help = false;
            self.announce("You have the helm");
            return result;
        }
        if let Some(slot) = TRIAL_KEYS.iter().position(|k| *k == key) {
            return self.select_trial(Scenario::ALL[slot], false);
        }
        if matches!(key, Tab | Backspace | KeyB | Enter | F5) {
            if let Some(drill) = self.options.drill
                && matches!(key, Backspace | Enter)
            {
                let pass = if key == Enter {
                    Some(self.next_pass())
                } else {
                    self.options.course
                };
                return self.select_drill(drill, pass);
            }
            let mut options = self.options.clone();
            if matches!(key, Tab | KeyB) {
                options.drill = None;
            }
            let mut message = None;
            if key == F5 {
                options.demo = false;
                // F5 during a replay starts the same voyage over. Once the
                // player takes over, the new log contains just that branch.
                if !self.playback.recorded() {
                    options.orders = Some(Program::recorded(
                        std::mem::take(&mut self.log),
                        self.sim.tick,
                    ));
                }
                message = Some("Replaying your orders");
            } else if key != Backspace {
                options.demo = key == Enter;
                options.orders = None;
            }
            if key == Tab {
                options.ship = Some(cycle(&HullClass::ALL, self.sim.launch.hull));
                message = Some(options.ship.unwrap().name());
            } else if key == KeyB {
                options.outfit = cycle(&Outfit::ALL, self.sim.launch.outfit);
                message = Some(options.outfit.name());
            }
            return self.relaunch(options, message, key == F5);
        }
        let tick = self.sim.tick;
        match key {
            KeyA | KeyD | ArrowLeft | ArrowRight => {
                self.wheel();
                result.cue = Some(Cue::Helm);
            }
            Space => {
                self.course(self.sim.player().heading());
                result.cue = Some(Cue::Helm);
            }
            KeyT => {
                self.issue(Order::Direct(!self.sim.player().orders.direct));
                self.wheel();
                self.announce(if self.sim.player().orders.direct {
                    "Direct helm"
                } else {
                    "Helmsman on watch"
                });
            }
            KeyW | KeyS | ArrowUp | ArrowDown | KeyQ | KeyE => {
                self.adjust(key, true);
                result.cue = Some(if matches!(key, KeyQ | KeyE) {
                    Cue::Brace
                } else {
                    Cue::Canvas
                });
            }
            KeyZ | KeyX | KeyR => {
                let (target, call) = match key {
                    KeyZ => (1., "All plain sail"),
                    KeyR => (0.35, "Reef to 35%"),
                    _ => (0., "Furl all sail"),
                };
                self.issue(Order::Canvas(target));
                self.announce(call);
                result.cue = Some(Cue::Canvas);
            }
            BracketLeft | BracketRight => {
                let n = self.sim.player().sails.len();
                self.selected = (self.selected + if key == BracketLeft { n - 1 } else { 1 }) % n;
                self.sail_tick = Some(tick);
            }
            KeyI => {
                self.sail_tick = None;
                self.sail_list = !self.sail_list;
            }
            KeyK => {
                self.issue(Order::SquareYards);
                self.announce("Square yards, ease sheets");
                result.cue = Some(Cue::Brace);
            }
            KeyF => {
                self.issue(Order::AutoTrim);
                self.announce("Crew trimming all sails");
                result.cue = Some(Cue::Brace);
            }
            KeyV => {
                self.issue(Order::Trim(self.selected, None));
                self.sail_tick = Some(tick);
                result.cue = Some(Cue::Brace);
            }
            KeyC | Home => {
                let mode = if key == KeyC {
                    self.camera.mode.next()
                } else {
                    Default::default()
                };
                self.camera = Camera::new(&self.sim, mode);
                self.camera.pan_rate = self.options.pan.to_radians();
                self.announce(mode.name());
            }
            KeyG => {
                let index = (self.weather_index + 1) % 4;
                self.order_weather(Scenario::ALL[index].water(), 24., Some(index));
            }
            KeyL => {
                self.look.sun = match self.look.sun {
                    None => Some(Sun::Dusk),
                    Some(Sun::Dusk) => Some(Sun::Moon),
                    Some(Sun::Moon) => Some(Sun::Morning),
                    Some(Sun::Morning) => Some(Sun::Day),
                    _ => None,
                };
                self.announce(match self.look.sun {
                    Some(Sun::Dusk) => "Dusk",
                    Some(Sun::Morning) => "Morning",
                    Some(Sun::Moon) => "Moonlight",
                    Some(Sun::Day) => "Afternoon",
                    _ => "Trial light",
                });
            }
            F4 => {
                if self.sim.launch.in_bay() {
                    self.options.chart = !self.show_chart();
                    if self.options.chart {
                        self.options.forces = false;
                        self.sim.trace_forces(false);
                        self.hud = true;
                    }
                } else {
                    self.announce("Pilot chart    ·    Try 1 or 0");
                }
            }
            F2 => {
                self.options.chart = false;
                self.options.forces = !self.options.forces;
                self.sim.trace_forces(self.options.forces);
                if self.options.forces {
                    self.hud = true;
                }
            }
            KeyP => self.look.pixel = !self.look.pixel,
            KeyH => self.hud = !self.hud,
            KeyM => {
                self.muted = !self.muted;
                result.mute = true;
                self.announce(if self.muted { "Muted" } else { "Sound on" });
            }
            KeyN => {
                self.look.no_flash = !self.look.no_flash;
                self.announce(if self.look.no_flash {
                    "Lightning off"
                } else {
                    "Lightning on"
                });
            }
            _ => {}
        }
        result
    }

    /// Commands execute at the same tick whether playing or recording.
    pub fn step(&mut self) -> Option<Cue> {
        let mut cue = None;
        // On a given tick the weather changes only update the sea.
        // Sail and wheel orders observe last tick's ship until sim.step().
        while let Some(front) = self.playback.forecast(self.sim.tick) {
            self.set_weather(front);
        }
        while let Some(order) = self.playback.next(self.sim.tick) {
            self.command(order);
            if let Order::Trim(index, _) | Order::Sail(index, _) = order {
                self.selected = index;
                self.sail_tick = Some(self.sim.tick);
            }
            let (msg, sound) = orders::describe(order);
            self.announce(msg);
            // A held brace or a dragged slider generates many tick
            // orders, but the crew acknowledges one continuous operation.
            if self
                .last_call
                .is_none_or(|(last, t)| last != sound || self.sim.tick - t > HZ / 5)
            {
                cue = Some(sound);
            }
            self.last_call = Some((sound, self.sim.tick));
        }
        for key in [KeyW, KeyS, KeyQ, KeyE, ArrowUp, ArrowDown] {
            if self.held.contains(&key) {
                self.adjust(key, false);
            }
        }
        if self.sim.launch.in_bay() && self.sim.tick.is_multiple_of(HZ / 2) {
            if self.track.len() == 480 {
                self.track.pop_front();
            }
            self.track
                .push_back(self.sim.player().position.xz() - self.sim.chart_offset());
        }
        let cleared = self.sim.gates;
        self.sim.step();
        if self.options.drill == Some(Drill::Shore)
            && let Some(gap) = self.sim.under_keel()
        {
            self.least_clearance = Some(self.least_clearance.unwrap_or(gap).min(gap));
            if self.sim.grounded {
                self.first_contact.get_or_insert(self.sim.tick);
            }
        } else if self.options.drill == Some(Drill::Knockdown) {
            self.peak_tilt = self.peak_tilt.max(self.mast_tilt());
        } else if self.sim.gates != cleared {
            self.announce(if self.sim.gates == passage::bay::CHANNEL.len() {
                "Clear of the bay"
            } else {
                "Gate cleared"
            });
        }
        self.camera.step(&self.sim, STEP);
        self.display_speed += (self.sim.player().log_speed() - self.display_speed) * 0.055;
        let t = self.sim.ocean.time();
        let storm = self.sim.weather().storm;
        let thunder = !self.look.no_flash && lightning(t - 2.7, storm).0 > 0.003;
        let edge = thunder && !self.thunder;
        self.thunder = thunder;
        if edge { Some(Cue::Thunder) } else { cue }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    fn launch(id: &str) -> Bridge {
        Bridge::new(Options::parse_from(["age-of-sail", "-s", id]))
    }
    fn advance(c: &mut Bridge, ticks: u64) {
        for _ in 0..ticks {
            c.step();
        }
    }
    fn tap(c: &mut Bridge, key: KeyCode) {
        c.key(key, true);
        c.key(key, false);
    }

    #[test]
    fn chooser_launches_the_same_trial_under_hand_or_with_crew_orders() {
        let mut helm = launch("fleet");
        let mut demo = launch("chop");
        for (scenario, digit) in Scenario::ALL.into_iter().zip(TRIAL_KEYS) {
            tap(&mut helm, F1);
            tap(&mut demo, F1);
            assert!(helm.help && demo.help);
            if !helm.look.no_flash {
                tap(&mut helm, KeyN);
            }
            if !demo.look.no_flash {
                tap(&mut demo, KeyN);
            }
            tap(&mut helm, digit);
            assert!(demo.select_trial(scenario, true).restart);
            assert!(helm.look.no_flash && demo.look.no_flash);
            assert!(!helm.stopped() && !demo.stopped());
            assert!(!helm.playback.active() && demo.playback.active());
            assert_eq!(demo.sim.launch.scenario, scenario);
            assert_eq!(helm.sim.launch.scenario, scenario);
            assert_eq!(demo.sim.ships().len(), helm.sim.ships().len());
            assert_eq!(demo.sim.player().position, helm.sim.player().position);
            assert_eq!(demo.sim.player().orientation, helm.sim.player().orientation);
            assert_eq!(demo.sim.player().canvas(), helm.sim.player().canvas());
            tap(&mut demo, Enter);
            assert!(!demo.playback.active());
        }
    }

    #[test]
    fn hull_and_rig_interaction_defaults_survive_trial_changes() {
        let mut c = launch("fleet");
        assert!(c.sim.wakes_enabled());
        tap(&mut c, Digit8);
        assert!(c.sim.wakes_enabled());
        tap(&mut c, Digit9);
        assert!(c.sim.wind_shadows_enabled());
        assert_eq!(c.sim.launch.scenario, Scenario::Lee);
        assert_eq!(c.sim.ships().len(), 2);
        let opt = Options::parse_from([
            "sail",
            "-s",
            "lee",
            "--wake-physics",
            "false",
            "--wind-shadows",
            "false",
        ]);
        let mut c = Bridge::new(opt);
        tap(&mut c, Digit8);
        assert!(!c.sim.wakes_enabled());
        assert!(!c.sim.wind_shadows_enabled());
    }

    #[test]
    fn weather_edits_are_atomic_and_keep_the_ship() {
        let mut bridge = launch("chop");
        advance(&mut bridge, 10 * HZ);
        let position = bridge.sim.player().position;
        let original = bridge.sim.ocean.target();
        tap(&mut bridge, F3);
        assert!(bridge.stopped());
        tap(&mut bridge, Digit4);
        tap(&mut bridge, Escape);
        assert!(!bridge.stopped());
        assert_eq!(bridge.sim.ocean.target(), original);
        tap(&mut bridge, F3);
        tap(&mut bridge, Digit3);
        tap(&mut bridge, Home); // wind off, swell unchanged
        tap(&mut bridge, Enter);
        assert_eq!(bridge.sim.tick, 10 * HZ);
        assert_eq!(bridge.sim.player().position, position);
        assert_eq!(bridge.sim.ocean.target().wind.length(), 0.);
        assert!(bridge.sim.weather().wind.length() > 5.);
        assert!(!bridge.stopped());
        advance(&mut bridge, 20 * HZ);
        assert_eq!(bridge.sim.weather().wind.length(), 0.);
        assert!(bridge.sim.ocean.target().swell[0].height > 9.);
        tap(&mut bridge, F3);
        tap(&mut bridge, Digit4);
        tap(&mut bridge, Enter);
        advance(&mut bridge, 20 * HZ);
        assert_eq!(bridge.sim.weather().storm, 1.);
        assert!(bridge.sim.player().position.is_finite());
    }

    #[test]
    fn pilotage_overlays_and_number_shortcuts() {
        let mut c = launch("chop");
        tap(&mut c, Digit0);
        assert_eq!(c.sim.launch.scenario, Scenario::Race);
        assert!(c.show_chart());
        tap(&mut c, F2);
        assert!(!c.show_chart());
        assert!(c.sim.player().trace().is_some());
        tap(&mut c, F4);
        assert!(c.show_chart());
        assert!(c.sim.player().trace().is_none());
        advance(&mut c, 2 * HZ);
        assert_eq!(c.track.len(), 4);
        tap(&mut c, Digit9);
        tap(&mut c, F4);
        assert_eq!(c.sim.launch.scenario, Scenario::Lee);
        assert!(!c.show_chart() && c.track.is_empty());
    }

    #[test]
    fn demonstrations_issue_only_playable_orders() {
        for s in Scenario::ALL {
            let mut c = launch(s.id());
            tap(&mut c, Enter);
            assert!(c.playback.active());
            let mut peak_speed = 0f32;
            let mut lowest = f32::INFINITY;
            let mut helms = Vec::new();
            let mut max_heel = 0f32;
            let mut grounded = false;
            let mut previous = c.sim.gates;
            let mut crossings = Vec::new();
            while c.sim.tick < 210 * HZ && (c.playback.active() || c.sim.tick < 85 * HZ) {
                c.step();
                if c.sim.tick.is_multiple_of(5 * HZ) {
                    helms.push((
                        c.sim.tick / HZ,
                        c.sim.player().heading().to_degrees().round() as u32,
                        (10. * c.display_speed).round() as i32,
                    ));
                }
                peak_speed = peak_speed.max(c.display_speed);
                max_heel = max_heel.max(c.sim.player().roll().to_degrees().abs());
                if c.sim.tick >= 14 * HZ {
                    lowest = lowest.min(c.display_speed);
                }
                grounded |= c.sim.grounded;
                if c.sim.gates != previous {
                    previous = c.sim.gates;
                    crossings.push(c.sim.tick as f32 / HZ as f32);
                }
            }
            assert!(!c.playback.active());
            eprintln!(
                "{s:?} {lowest:.1}..{peak_speed:.1} m/s, peak heel {max_heel:.1}°, gates {crossings:?}, headings and speed (dm/s) {helms:?}"
            );
            assert!(!grounded && max_heel < 70. && peak_speed > 1.);
            if c.sim.launch.in_bay() {
                assert_eq!(c.sim.gates, passage::bay::CHANNEL.len());
            }
            if s == Scenario::Chop {
                assert!((165..195).contains(&helms[6].1));
                assert!((c.sim.player().heading().cos()) > 0.98);
            }
        }
    }

    #[test]
    fn taking_over_during_a_turn_cancels_later_orders() {
        let mut c = launch("chop");
        tap(&mut c, Enter);
        advance(&mut c, HZ * 15);
        assert_eq!(c.sim.player().orders.helm, -1.);
        tap(&mut c, KeyC);
        assert!(c.playback.active());
        tap(&mut c, KeyR);
        assert!(!c.playback.active());
        let course = c.sim.heading_order().unwrap();
        advance(&mut c, HZ * 25);
        assert_eq!(c.sim.heading_order(), Some(course));
        assert!((c.sim.player().target_canvas() - 0.35).abs() < 0.01);
    }

    #[test]
    fn square_yards_act_through_aerodynamics() {
        let mut c = Bridge::new(Options::parse_from([
            "sail",
            "--orders",
            "trials/back.orders",
        ]));
        let mut slowest = f32::INFINITY;
        for sec in 1..=65 {
            advance(&mut c, HZ);
            if (20..=35).contains(&sec) {
                if sec == 21 {
                    assert!(c.sim.player().sails.iter().all(|s| s.trim.is_some()));
                }
                slowest = slowest.min(c.display_speed.abs());
                eprintln!(
                    "{sec}s heading {:.0} speed {:.2}",
                    c.sim.player().heading().to_degrees(),
                    c.display_speed
                );
            }
        }
        assert!(slowest < 1.);
        assert!(c.sim.player().sails.iter().all(|s| s.trim.is_none()));
        assert!(c.display_speed > 3.);
    }

    #[test]
    fn response() {
        for ticks in [6, 15, 30, 60, 120, 240] {
            let mut c = launch("chop");
            advance(&mut c, 12 * HZ);
            let course = c.sim.player().heading().to_degrees();
            let travel =
                |heading: f32| (heading.to_degrees() - course + 180.).rem_euclid(360.) - 180.;
            c.key(KeyD, true);
            advance(&mut c, ticks);
            let at = travel(c.sim.player().heading());
            c.key(KeyD, false);
            let target = travel(c.sim.heading_order().unwrap());
            advance(&mut c, 3 * HZ);
            let settled = travel(c.sim.player().heading());
            eprintln!(
                "held {:.2}s, turn {:.1}°, order {:.1}°, 3s later {:.1}°",
                ticks as f32 / 60.,
                at,
                target,
                settled
            );
            assert!(target > 4. && (settled - target).abs() < 7.);
            if ticks >= 120 {
                assert!(settled > 25.);
            }
        }
    }

    #[test]
    fn tack_in_real_waves() {
        let mut c = launch("chop");
        advance(&mut c, 14 * HZ);
        c.key(KeyA, true);
        let mut slowest = f32::INFINITY;
        for _ in 0..22 {
            advance(&mut c, HZ);
            slowest = slowest.min(c.display_speed);
        }
        assert!(slowest < 4.0 && c.display_speed > 5.);
        assert!((105.0..173.0).contains(&c.sim.player().heading().to_degrees()));
    }

    #[test]
    fn key_edges_do_not_override_sister_sails() {
        let mut c = launch("chop");
        tap(&mut c, BracketRight);
        c.key(ArrowDown, true);
        c.key(ArrowDown, true);
        assert!((c.sim.player().sails[1].target - 0.8).abs() < 0.001);
        c.key(ArrowDown, false);
        tap(&mut c, KeyQ);
        let sails = &c.sim.player().sails;
        assert!(sails[1].trim.is_some() && sails[0].trim.is_none());
        assert!(sails[0].target > 0.999);
        tap(&mut c, KeyF);
        assert!(c.sim.player().sails.iter().all(|s| s.trim.is_none()));
        tap(&mut c, KeyR);
        assert!((c.sim.player().target_canvas() - 0.35).abs() < 0.001);
        assert!(c.sim.player().canvas() > 0.999);
        advance(&mut c, HZ * 10);
        assert!((c.sim.player().canvas() - 0.35).abs() < 0.01);
    }

    #[test]
    fn pause_and_relaunch_release_helm_and_held_canvas_keys() {
        let mut c = launch("calm");
        c.key(KeyA, true);
        c.key(KeyS, true);
        assert!(c.sim.player().orders.helm < 0.);
        tap(&mut c, Escape);
        assert!(c.stopped());
        assert_eq!(c.sim.player().orders.helm, 0.);
        assert!(c.held.is_empty());
        tap(&mut c, Digit4);
        assert!(!c.stopped());
        assert_eq!(c.sim.launch.scenario, Scenario::Storm);
        advance(&mut c, HZ * 2);
        assert!((c.sim.player().target_canvas() - Scenario::Storm.canvas()).abs() < 0.002);
    }
}

#[cfg(test)]
mod drill_tests;
#[cfg(test)]
mod replay_tests;
