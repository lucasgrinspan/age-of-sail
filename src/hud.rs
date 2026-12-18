//! Wind is shown from its source, just as on a masthead vane. The inner
//! compass card rotates with the ship. The golden arrow is apparent wind.
mod forces;
mod guide;
mod ink;
mod pilot;
mod rig;
pub use rig::SailDrag;
use soundscape::Cue;
mod weather;
use super::{bridge::Bridge, drill::Drill};
use age_of_sail::render::gpu::Gpu;
use glam::{Vec2, Vec3, Vec3Swizzles, Vec4, Vec4Swizzles, vec2, vec4};
use ink::{
    CENTER,
    Face::{Body, Title},
    Ink, LEFT, RIGHT,
};
use passage::{HZ, KNOTS, Scenario};
use std::f32::consts::{PI, TAU};

const IVORY: Vec4 = vec4(1., 0.94, 0.80, 1.);
const GOLD: Vec4 = vec4(1., 0.67, 0.23, 1.);
const DIM: Vec4 = vec4(0.61, 0.73, 0.79, 1.);
const MINT: Vec4 = vec4(0.25, 0.94, 0.81, 1.);
const PORT: Vec4 = vec4(1., 0.33, 0.21, 1.);
const INK: Vec4 = vec4(0.004, 0.013, 0.022, 1.);

pub struct Hud {
    ink: Ink,
    menu: guide::Menu,
}

pub fn bearing(heading: f32) -> String {
    format!(
        "{:03}°",
        heading.to_degrees().round().rem_euclid(360.) as u32
    )
}
fn dir(angle: f32) -> Vec2 {
    let (x, y) = angle.sin_cos();
    vec2(x, -y)
}
fn point(angle: f32) -> &'static str {
    let a = (angle + PI).rem_euclid(TAU) - PI;
    match a.to_degrees().abs() as i32 {
        0..=31 => "Head to wind",
        32..=57 => "Close-hauled",
        58..=76 => "Close reach",
        77..=103 => "Beam reach",
        104..=151 => "Broad reach",
        _ => "Running",
    }
}

impl Hud {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Self {
        Self {
            ink: Ink::new(gpu, format),
            menu: guide::Menu::default(),
        }
    }
    /// Hit-testing and painting use the same positions in display units.
    pub fn click(
        &self,
        c: &mut Bridge,
        p: Vec2,
        renderer: &age_of_sail::render::Renderer,
    ) -> Option<(Cue, Option<SailDrag>)> {
        if !c.hud || c.help {
            return None;
        }
        let point = p / self.ink.scale;
        if c.show_chart()
            && let Some(heading) = pilot::heading(&self.ink, c, point)
        {
            c.course(heading);
            return Some((Cue::Helm, None));
        }
        let h = self.ink.screen.y;
        let d = point - vec2(100., h - 95.);
        if d.length() < 76. {
            let heading = c.sim.player().heading();
            c.course(if d.length() < 21. {
                heading
            } else {
                (heading + d.x.atan2(-d.y))
                    .to_degrees()
                    .round()
                    .to_radians()
            });
            return Some((Cue::Helm, None));
        }
        if !c.show_sails() || self.ink.screen.min_element() <= 0. {
            return None;
        }
        rig::click(c, self.ink.screen, point, self.ink.scale, || {
            renderer.sail_at(point / self.ink.screen)
        })
    }
    pub fn draw(&mut self, gpu: &Gpu, c: &Bridge, size: [u32; 2], out: &wgpu::TextureView) {
        self.menu.begin(c.help);
        if !c.hud && !c.help && !c.paused && c.weather.is_none() || size[0] < 320 || size[1] < 240 {
            return;
        }
        let ui = &mut self.ink;
        ui.begin(size);
        let w = ui.screen.x;
        let h = ui.screen.y;
        if let Some(editor) = &c.weather {
            weather::show(ui, c, editor);
        } else if (c.hud || c.paused) && !c.help {
            // Fade the edges of the view for contrast over sun glitter.
            ui.fade(
                vec2(0., 0.),
                vec2(w, 153.),
                INK.with_w(0.56),
                INK.with_w(0.),
            );
            ui.fade(
                vec2(0., h - 245.),
                vec2(w, 245.),
                INK.with_w(0.),
                INK.with_w(0.92),
            );
            ui.corner(Vec2::ZERO, vec2(520., 214.), INK.with_w(0.76));
            ui.corner(vec2(w, 0.), vec2(-396., 190.), INK.with_w(0.76));
            ui.corner(vec2(w, h), vec2(-400., -246.), INK.with_w(0.65));
            ui.corner(vec2(0., h), vec2(576., -242.), INK.with_w(0.58));
            if c.show_chart() {
                pilot::show(ui, gpu, c);
            } else {
                forces::show(ui, c);
            }
            Self::title(ui, c);
            self.menu.shortcuts(ui, c);

            Self::compass(ui, c);
            Self::controls(ui, c);
            if c.show_sails() {
                rig::show(ui, c);
            }
            let announce = c.announcement();
            if !announce.is_empty() || c.paused {
                let mid = vec2(w * 0.5, 62.);
                let paused_line;
                let line = if c.paused && announce.is_empty() {
                    "Paused"
                } else if c.paused {
                    paused_line = format!("Paused    /    {announce}");
                    &paused_line
                } else {
                    announce
                };
                let length = 10. * line.chars().count() as f32;
                ui.fade(
                    mid - vec2(length * 0.5 + 14., 31.),
                    vec2(length + 28., 44.),
                    INK.with_w(0.72),
                    INK.with_w(0.83),
                );
                ui.text(Title, mid, CENTER, 25., IVORY, line);
            }
        }
        if c.help {
            self.menu.show(ui, c);
        }
        ui.show(gpu, out);
    }

    fn title(ui: &mut Ink, c: &Bridge) {
        let trial = c.sim.launch;
        let index = Scenario::ALL
            .iter()
            .position(|s| *s == trial.scenario)
            .unwrap()
            + 1;
        let tag = c
            .options
            .drill
            .map_or_else(|| format!("{index:02}"), |d| d.key().to_owned());
        let mut sub = format!("{tag}    /    {}", trial.hull.name().to_uppercase());
        if trial.outfit != passage::Outfit::Standard {
            sub += &format!("    /    {}", trial.outfit.name().to_uppercase());
        }
        if trial.ships > 1 {
            sub += &format!("    /    {} SHIPS", trial.ships);
        }
        ui.body(vec2(31., 34.), 16., GOLD, &sub);
        ui.text(
            Title,
            vec2(30., 68.),
            LEFT,
            36.,
            IVORY,
            c.options.drill.map_or(trial.scenario.name(), Drill::name),
        );
        if c.options.drill == Some(Drill::Knockdown) {
            let mark = match c.reef_at {
                None => format!("{:.1} s    R  Reef", c.sim.ocean.time()),
                Some(at) => format!("Reef at {:.1} s", at as f64 / HZ as f64),
            };
            ui.body(
                vec2(31., 94.),
                17.,
                if c.peak_tilt > 90. { GOLD } else { MINT },
                &format!("{mark}    /    Peak tilt {:.0}°", c.peak_tilt),
            );
        } else if let Some(clearance) = c.sim.under_keel() {
            let n = c.sim.gates;
            let gates = &passage::bay::CHANNEL;
            if c.options.drill == Some(Drill::Shore) {
                let course = c.options.course.unwrap_or(334.);
                let least = c.least_clearance.unwrap_or(clearance);
                let text = if let Some(tick) = c.first_contact {
                    let status = if c.sim.grounded {
                        "Aground"
                    } else {
                        "First contact"
                    };
                    format!(
                        "{status} at {:.2} s    /    Backspace to retry",
                        tick as f64 / HZ as f64
                    )
                } else {
                    format!("Start {course:.0}°    /    Least clearance {least:.2} m")
                };
                ui.body(
                    vec2(31., 94.),
                    17.,
                    if c.sim.grounded {
                        PORT
                    } else if c.first_contact.is_some() || clearance < 1.5 {
                        GOLD
                    } else {
                        MINT
                    },
                    &text,
                );
            } else if c.sim.grounded {
                ui.body(vec2(31., 94.), 18., PORT, "Aground");
            } else if clearance < 1.5 {
                ui.body(
                    vec2(31., 94.),
                    18.,
                    GOLD,
                    &format!("Shoal water    {clearance:.1} m chart clearance"),
                );
            } else if let Some(gate) = gates.get(n) {
                let delta = gate.center + c.sim.chart_offset() - c.sim.player().position.xz();
                let north = delta.y < 0.;
                let t = if north {
                    format!(
                        "Gate {} of {}      {}     {:.0} m",
                        n + 1,
                        gates.len(),
                        bearing(delta.x.atan2(-delta.y)),
                        delta.length()
                    )
                } else {
                    format!("Gate {} missed    ·    Return south", n + 1)
                };
                ui.body(vec2(31., 94.), 18., if north { IVORY } else { GOLD }, &t);
            } else {
                ui.body(vec2(31., 94.), 18., MINT, "All marks cleared");
            }
        } else if trial.ships > 1
            && (trial.scenario == Scenario::Lee
                || c.sim.player().trace().is_some()
                || c.sim.wind_delta(0).length() > 0.2)
        {
            let disturbed = c.sim.player().apparent_wind.xz();
            let clear = disturbed - c.sim.wind_delta(0);
            let at = vec2(31., 94.);
            if !c.sim.wind_shadows_enabled() {
                ui.body(at, 17., DIM, "Wind shadows off");
            } else if clear.distance(disturbed) < 0.08 {
                ui.body(at, 17., MINT, "Clear air");
            } else if clear.length() > 0.25 && disturbed.length() > 0.25 {
                let shift = clear.angle_to(disturbed).to_degrees();
                let change = 100. * (disturbed.length() / clear.length() - 1.);
                ui.body(
                    at,
                    17.,
                    GOLD,
                    &format!(
                        "Wind shadow    {change:+.0}% apparent    {:+.0}° shift",
                        shift
                    ),
                );
            } else {
                ui.body(at, 17., GOLD, "Wind shadow    Light air");
            }
        }
    }
    fn compass(ui: &mut Ink, c: &Bridge) {
        let ship = c.sim.player();
        let weather = c.sim.weather();
        let heading = ship.heading();
        let h = ui.screen.y;
        let center = vec2(100., h - 95.);
        ui.disk(center, 73., INK.with_w(0.73));
        ui.ring(center, 72.5, 1.4, GOLD.with_w(0.78));
        ui.ring(center, 68., 0.9, GOLD.with_w(0.54));
        ui.ring(center, 38., 0.8, IVORY.with_w(0.31));
        for i in 0..72 {
            let d = dir(TAU * i as f32 / 72. - heading);
            let len = if i % 9 == 0 {
                10.
            } else if i % 3 == 0 {
                6.
            } else {
                3.
            };
            ui.line(
                center + d * (67. - len),
                center + d * 67.,
                if i % 3 == 0 { 1.6 } else { 1. },
                if i == 0 { GOLD } else { IVORY.with_w(0.72) },
            );
        }
        for (i, letter) in ["N", "E", "S", "W"].into_iter().enumerate() {
            let p = center + dir(i as f32 * PI * 0.5 - heading) * 48.;
            ui.text(
                Title,
                p + vec2(0., 5.),
                CENTER,
                18.,
                if i == 0 { GOLD } else { IVORY },
                letter,
            );
        }
        // A small turquoise diamond Mint marks your order.
        if let Some(course) = c.sim.heading_order() {
            let d = dir(course - heading);
            let p = center + d * 70.;
            let n = d.perp();
            ui.tri(p + d * 6., p + n * 4., p - n * 4., MINT);
            ui.tri(p - d * 6., p + n * 4., p - n * 4., MINT);
        }
        let from = -ship.apparent_wind.xz();
        // A fine pale mark shows the apparent wind in undisturbed air.
        let delta = c.sim.wind_delta(0);
        if delta.length_squared() >= 0.08 * 0.08 {
            let free = from + delta;
            let v = dir(free.x.atan2(-free.y) - heading);
            ui.line(center + v * 40., center + v * 71., 1.5, IVORY.with_w(0.74));
        }
        let arrow = dir(from.x.atan2(-from.y) - heading);
        let t = arrow.perp();
        let tip = center + arrow * 30.;
        ui.tri(
            tip,
            center + arrow * 62. + t * 6.,
            center + arrow * 50.,
            GOLD,
        );
        ui.tri(
            tip,
            center + arrow * 62. - t * 6.,
            center + arrow * 50.,
            GOLD.with_w(0.66),
        );
        ui.line(center + arrow * 50., center + arrow * 77., 1.9, GOLD);
        ui.tri(
            center + vec2(0., -29.),
            center + vec2(5., -18.),
            center + vec2(-5., -18.),
            IVORY,
        );
        ui.text(
            Title,
            center + vec2(1., 9.),
            CENTER,
            26.,
            IVORY,
            &bearing(heading),
        );
        let x = 194.;
        let speed = ui.text(
            Title,
            vec2(x, h - 85.),
            LEFT,
            53.,
            IVORY,
            &format!("{:.1}", c.display_speed * KNOTS),
        );
        ui.body(vec2(x + speed + 8., h - 87.), 18., GOLD, "kn");
        let wind_from = -weather.wind;
        let true_angle = wind_from.x.atan2(-wind_from.y) - heading;
        let advice = if c.display_speed < -0.85 {
            "Sternway  /  Helm reversed"
        } else if c.display_speed < 1. && true_angle.cos() > 0.86 && ship.canvas() > 0.1 {
            "Head to wind  /  Bear away"
        } else {
            point(true_angle)
        };
        ui.body(vec2(x + 1., h - 60.), 19., IVORY, advice);
        ui.body(
            vec2(x + 1., h - 35.),
            16.,
            DIM,
            &format!(
                "Wind  {}  {:.0} kn    /    Heel  {:.0}° {}",
                bearing(wind_from.x.atan2(-wind_from.y)),
                weather.wind.length() * KNOTS,
                ship.roll().abs().to_degrees(),
                if ship.roll() > 0. { "S" } else { "P" }
            ),
        );
    }
    fn controls(ui: &mut Ink, c: &Bridge) {
        let ship = c.sim.player();
        let w = ui.screen.x;
        let h = ui.screen.y;
        let left = w - 258.;
        let right = w - 35.;
        let len = right - left;
        let center = left + len * 0.5;
        let now = ship.canvas();
        let to = ship.target_canvas();
        ui.body(vec2(left, h - 127.), 15., GOLD, "CANVAS");
        let area = if (now - to).abs() > 0.008 {
            format!("{:.0}   /   {:.0}%", now * 100., to * 100.)
        } else {
            format!("{:.0}%", now * 100.)
        };
        ui.text(Body, vec2(right, h - 126.), RIGHT, 21., IVORY, &area);
        let y = h - 108.;
        ui.rect(vec2(left, y - 2.), vec2(len, 4.), DIM.with_w(0.43));
        ui.rect(vec2(left, y - 2.), vec2(len * now, 4.), IVORY);
        for i in 1..10 {
            ui.rect(
                vec2(left + len * i as f32 / 10. - 0.6, y - 2.),
                vec2(1.2, 4.),
                INK.with_w(0.78),
            );
        }
        let mark = left + len * to;
        ui.line(vec2(mark, y - 6.), vec2(mark, y + 6.), 2.5, MINT);
        ui.body(
            vec2(left, h - 72.),
            15.,
            GOLD,
            if ship.orders.direct { "TILLER" } else { "HELM" },
        );
        let helm = if let Some(to) = c.sim.heading_order() {
            format!("Hold  {}", bearing(to))
        } else if ship.orders.helm.abs() < 0.05 {
            "Amidships".to_string()
        } else if ship.orders.helm < 0. {
            "Port".to_string()
        } else {
            "Starboard".to_string()
        };
        ui.text(Body, vec2(right, h - 72.), RIGHT, 18., IVORY, &helm);
        let y = h - 48.;
        let span = len * 0.5 - 1.;
        let rudder = ship.rudder / ship.spec.handling.helm_limit;
        let command = ship.orders.helm;
        ui.line(vec2(left, y), vec2(right, y), 1.1, DIM.with_w(0.7));
        for i in -4..=4 {
            let x = center + i as f32 * span / 4.;
            let hh = if i == 0 { 8. } else { 3. };
            ui.line(vec2(x, y - hh), vec2(x, y + hh), 1.1, DIM);
        }
        ui.line(
            vec2(center, y),
            vec2(center + rudder * span, y),
            4.,
            if rudder < 0. { PORT } else { MINT },
        );
        ui.line(
            vec2(center + command * span, y - 6.),
            vec2(center + command * span, y + 6.),
            2.2,
            IVORY,
        );
        if c.playback.active() {
            let timer = c.sim.tick / HZ;
            let text = if w >= 1090. {
                format!(
                    "{}    {:02}:{:02}       Steer to take over",
                    if c.playback.recorded() {
                        "Replay"
                    } else {
                        "Demo"
                    },
                    timer / 60,
                    timer % 60
                )
            } else {
                "Enter    Take over".to_owned()
            };
            ui.text(Body, vec2(w * 0.5 + 32., h - 35.), CENTER, 17., MINT, &text);
        } else if c.sim.tick < 15 * HZ && w >= 1090. {
            let center = w * 0.5 + 28.;
            let keys = if w > 1250. {
                "A  D     Steer         W  S     Sail         I     Work the rig         Drag     Look"
            } else {
                "A  D     Steer         W  S     Sail         Drag     Look"
            };
            ui.text(Body, vec2(center, h - 34.), CENTER, 17., IVORY, keys);
        }
    }
}
