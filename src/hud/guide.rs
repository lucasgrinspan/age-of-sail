//! Trial picker and on-screen shortcuts. Keep hit areas from the most recent
//! drawing, including actual font metrics and the current display scale.
use super::*;
use crate::bridge::Outcome;
use winit::keyboard::KeyCode::{self, *};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Link {
    Key(KeyCode),
    Sail(Scenario),
    Watch(Scenario),
}

struct Hit {
    at: Vec2,
    size: Vec2,
    link: Link,
}

#[derive(Default)]
pub(super) struct Menu {
    help: bool,
    hits: Vec<Hit>,
    hot: Option<Link>,
}

impl Hud {
    fn link(&self, c: &Bridge, pixel: Vec2) -> Option<Link> {
        if c.weather.is_some() || self.menu.help != c.help || !(c.help || c.hud || c.paused) {
            return None;
        }
        self.menu.find(pixel / self.ink.scale)
    }

    /// Notify the window only when crossing a boundary. Hovering on a
    /// paused screen does not keep the rendering loop running.
    pub fn hover(&mut self, c: &Bridge, cursor: Option<Vec2>) -> Option<bool> {
        let link = cursor.and_then(|p| self.link(c, p));
        if self.menu.hot == link {
            return None;
        }
        self.menu.hot = link;
        Some(link.is_some())
    }

    /// A seek can span several thousand simulation ticks. Keep a progress
    /// display live and accept window events between batches.
    pub fn preparing(
        &mut self,
        gpu: &Gpu,
        size: [u32; 2],
        out: &wgpu::TextureView,
        drill: Drill,
        progress: f32,
    ) {
        self.menu.begin(false);
        let ui = &mut self.ink;
        ui.begin(size);
        let mid = ui.screen * 0.5;
        ui.fade(Vec2::ZERO, ui.screen, vec4(0.02, 0.071, 0.087, 1.), INK);
        ui.text(
            Body,
            mid - vec2(0., 93.),
            CENTER,
            17.,
            GOLD,
            "SEA TRIALS     /     CUTTER",
        );
        ui.text(Title, mid - vec2(0., 32.), CENTER, 48., IVORY, drill.name());
        ui.text(Title, mid + vec2(0., 14.), CENTER, 23., IVORY, drill.tip());
        ui.rect(mid + vec2(-226., 57.), vec2(452., 4.), DIM.with_w(0.22));
        ui.rect(mid + vec2(-226., 57.), vec2(452. * progress, 4.), MINT);
        ui.text(
            Body,
            mid + vec2(0., 94.),
            CENTER,
            18.,
            MINT,
            &format!(
                "Preparing   {:.0}%        Esc    Sea trials",
                progress * 100.
            ),
        );
        ui.show(gpu, out);
    }

    pub fn select(&self, c: &mut Bridge, pixel: Vec2) -> Option<Outcome> {
        Some(match self.link(c, pixel)? {
            Link::Sail(s) => c.select_trial(s, false),
            Link::Watch(s) => c.select_trial(s, true),
            Link::Key(key) => {
                let effect = c.key(key, true);
                c.key(key, false);
                effect
            }
        })
    }
}

const SIZE: Vec2 = vec2(924., 604.);
const ROW: f32 = 36.;

impl Menu {
    pub(super) fn begin(&mut self, help: bool) {
        self.help = help;
        self.hits.clear();
    }
    fn find(&self, p: Vec2) -> Option<Link> {
        self.hits
            .iter()
            .find(|b| {
                let q = p - b.at;
                q.cmpge(Vec2::ZERO).all() && q.cmplt(b.size).all()
            })
            .map(|b| b.link)
    }

    fn hit(&mut self, at: Vec2, size: Vec2, link: Link) -> bool {
        self.hits.push(Hit { at, size, link });
        self.hot == Some(link)
    }

    pub(super) fn shortcuts(&mut self, ui: &mut Ink, c: &Bridge) {
        let right = ui.screen.x - 30.;
        let mut shortcut = |x, y, em, tint, text: &str, key| {
            let hovered = self.hot == Some(Link::Key(key));
            let width = ui.text(
                Body,
                vec2(x, y),
                RIGHT,
                em,
                if hovered { MINT } else { tint },
                text,
            );
            let start = x - width;
            self.hit(
                vec2(start - 7., y - 17.),
                vec2(width + 14., 23.),
                Link::Key(key),
            );
            if hovered {
                ui.line(vec2(start, y + 4.), vec2(x, y + 4.), 1., MINT);
            }
            start - 23.
        };
        shortcut(right, 36., 17., IVORY, "F1    Orders & sea trials", F1);
        let mut x = shortcut(
            right,
            60.,
            15.,
            DIM,
            &format!("C   {}", c.camera.mode.name()),
            KeyC,
        );
        if c.sim.launch.in_bay() {
            x = shortcut(x, 60., 15., DIM, "F4   Chart", F4);
        }
        shortcut(x, 60., 15., DIM, "F3   Wind & sea", F3);
        if c.weather_remaining() > 0. && !c.show_sails() {
            ui.text(
                Body,
                vec2(right, 83.),
                RIGHT,
                16.,
                MINT,
                &format!("Weather change    {:.0} s", c.weather_remaining().ceil()),
            );
        } else if (c.options.drill.is_some() || c.sim.tick < 15 * HZ)
            && !c.playback.active()
            && !c.show_sails()
        {
            shortcut(right, 83., 16., GOLD, c.enter_label(), Enter);
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ink, c: &Bridge) {
        let compact = (SIZE.y + 14. - ui.screen.y).clamp(0., 40.);
        let size = SIZE - Vec2::Y * compact;
        let row = ROW - compact / 10.;
        let o = (ui.screen - size) * 0.5;
        ui.rect(Vec2::ZERO, ui.screen, INK.with_w(0.48));
        ui.rect(o, size, INK.with_w(0.967));
        ui.rect(o, vec2(SIZE.x, 1.3), GOLD);
        ui.text(Title, o + vec2(27., 52.), LEFT, 38., IVORY, "Sea trials");
        for (x, w, key, label) in [
            (
                219.,
                149.,
                KeyN,
                if c.look.no_flash {
                    "N    Lightning off"
                } else {
                    "N    Lightning on"
                },
            ),
            (379., 184., Enter, c.enter_label()),
            (574., 156., F3, "F3    Wind & sea"),
            (
                741.,
                155.,
                F1,
                if c.paused {
                    "F1    Return"
                } else {
                    "F1    Resume"
                },
            ),
        ] {
            let top = o + vec2(x, 19.);
            let size = vec2(w, 38.);
            let hot = self.hit(top, size, Link::Key(key));
            ui.rect(top, size, if hot { MINT } else { DIM.with_w(0.097) });
            ui.text(
                Body,
                top + vec2(w * 0.5, 25.),
                CENTER,
                18.,
                if hot { INK } else { IVORY },
                label,
            );
        }
        ui.body(o + vec2(31., 86.), 16., GOLD, "TAKE THE HELM");
        ui.text(Body, o + vec2(306., 86.), CENTER, 16., GOLD, "DEMO");
        ui.rect(
            o + vec2(355., 75.),
            vec2(1., 373. - compact),
            DIM.with_w(0.22),
        );
        let mut preview = c.sim.launch.scenario;
        for (i, s) in Scenario::ALL.into_iter().enumerate() {
            let p = o + vec2(24., 96. + i as f32 * row);
            let active = c.options.drill.is_none() && s == c.sim.launch.scenario;
            let sail = self.hit(p, vec2(246., row), Link::Sail(s));
            let watch = self.hit(p + vec2(252., 0.), vec2(60., row), Link::Watch(s));
            if sail || watch {
                preview = s;
            }
            if active || sail || watch {
                ui.rect(
                    p,
                    vec2(246., row - 2.),
                    MINT.with_w(if sail || watch { 0.21 } else { 0.055 }),
                );
            }
            if active {
                ui.rect(p, vec2(2., row - 2.), MINT);
            }
            ui.body(p + vec2(13., 23.), 18., GOLD, &((i + 1) % 10).to_string());
            ui.body(
                p + vec2(41., 23.),
                21.,
                if active || sail || watch { MINT } else { IVORY },
                s.name(),
            );
            let mid = p + vec2(282., 17.);
            ui.rect(
                mid - vec2(30., 15.),
                vec2(60., 30.),
                if watch { MINT } else { DIM.with_w(0.085) },
            );
            ui.tri(
                mid + vec2(-4., -6.),
                mid + vec2(7., 0.),
                mid + vec2(-4., 6.),
                if watch {
                    INK
                } else if active || sail {
                    MINT
                } else {
                    IVORY
                },
            );
        }

        for (j, (label, lines)) in KEYS.iter().enumerate() {
            let base = o + vec2(379. + j as f32 * 265., 86.);
            ui.body(base, 16., GOLD, label);
            for (i, (key, desc)) in lines.iter().enumerate() {
                let p = base + vec2(0., 32. + i as f32 * (25. - compact / 13.));
                ui.body(p, 17., DIM, key);
                ui.body(p + vec2(86., 0.), 18., IVORY, desc);
            }
        }
        let mut closeup = c
            .options
            .drill
            .filter(|_| !matches!(self.hot, Some(Link::Sail(_) | Link::Watch(_))));
        for (x, key, drill, brief) in [
            (26., F7, Drill::Shore, "Hold 334°"),
            (466., F8, Drill::Knockdown, "Reef with R"),
        ] {
            let top = o + vec2(x, 465. - compact);
            let extent = vec2(430., 38.);
            let hot = self.hit(top, extent, Link::Key(key));
            if hot {
                closeup = Some(drill);
            }
            let active = c.options.drill == Some(drill);
            ui.rect(
                top,
                extent,
                if hot {
                    MINT
                } else if active {
                    MINT.with_w(0.155)
                } else {
                    DIM.with_w(0.096)
                },
            );
            ui.body(
                top + vec2(14., 25.),
                18.,
                if hot { INK } else { GOLD },
                drill.key(),
            );
            ui.body(
                top + vec2(59., 25.),
                21.,
                if hot { INK } else { IVORY },
                drill.name(),
            );
            ui.text(
                Body,
                top + vec2(412., 25.),
                RIGHT,
                18.,
                if hot { INK } else { MINT },
                brief,
            );
        }
        let o = o + vec2(0., 46. - compact);
        ui.rect(o + vec2(26., 467.), vec2(870., 1.), DIM.with_w(0.26));
        let wind = preview.water().wind;
        let name = preview.name();
        let details = format!(
            "{}   /   {}   /   Wind from {} at {:.0} kn",
            name,
            preview.hull().name(),
            bearing((-wind.x).atan2(wind.y)),
            wind.length() * KNOTS
        );
        let details = closeup.map_or(details, |d| {
            format!(
                "{}   /   Cutter   /   Start at {:.0} s",
                d.name(),
                d.start()
            )
        });
        ui.body(o + vec2(29., 495.), 18., MINT, &details);
        ui.body(o + vec2(564., 495.), 16., DIM, "Compass");
        ui.body(o + vec2(656., 495.), 16., GOLD, "Apparent wind");
        ui.body(o + vec2(799., 495.), 16., MINT, "Your order");
        ui.text(
            Title,
            o + vec2(28., 530.),
            LEFT,
            22.,
            IVORY,
            closeup.map_or(tip(preview), Drill::tip),
        );
    }
}

const KEYS: [(&str, [(&str, &str); 14]); 2] = [
    (
        "ORDERS",
        [
            ("A   D", "Port or starboard"),
            ("Compass", "Click to set course"),
            ("Space", "Hold course"),
            ("T", "Crew or direct helm"),
            ("W   S", "Make or shorten sail"),
            ("Z   R   X", "Full, reef, furl"),
            ("I", "Pick sails, drag bars"),
            ("[   ]", "Select sail"),
            ("Up  Down", "Set or take in"),
            ("Q   E", "Trim selected sail"),
            ("V   F", "Auto one or all"),
            ("K", "Square yards"),
            ("Tab", "Change hull"),
            ("B", "Change outfit"),
        ],
    ),
    (
        "VIEW & VOYAGE",
        [
            ("0 - 9", "Launch a trial"),
            ("C", "Cycle camera"),
            ("Home", "Chase camera"),
            ("Drag", "Look around"),
            ("Wheel", "Zoom"),
            ("H    P", "HUD, pixel filter"),
            ("M    N", "Sound, lightning"),
            ("G    L", "Weather, light"),
            ("F2   F4", "Forces, bay chart"),
            ("F5", "Replay this run"),
            ("F6", "Save voyage"),
            ("F11", "Fullscreen"),
            ("Backspace", "Restart trial"),
            ("Esc", "Pause or resume"),
        ],
    ),
];

fn tip(trial: Scenario) -> &'static str {
    match trial {
        Scenario::Race => {
            "Use F4 to see the flood carry you north. The tide turns against you at 45 seconds."
        }
        Scenario::Calm => "Sail north through five gates. Keep red to port and green to starboard.",
        Scenario::Chop => {
            "At 14 seconds, hold A. Watch the yards swing as the bow crosses the wind."
        }
        Scenario::Storm => {
            "Press C three times. Look down as a wave comes over the bow near 30 seconds."
        }
        Scenario::Swell => {
            "Try the quarterdeck view. Turn across the swell, then run down the waves."
        }
        Scenario::Squall => {
            "Wind rises at 16 seconds. Reef with R at 28 seconds. Watch your speed and heel."
        }
        Scenario::Night => {
            "Turn across the moon’s path. Look astern to see the wake glow as the rudder bites."
        }
        Scenario::Crossing => {
            "Hold north until the brig passes. Try the forecastle view as her wake lifts the cutter."
        }
        Scenario::Lee => {
            "Watch the frigate take your wind. After 13 seconds turn to 336° and cross her stern."
        }
        Scenario::Fleet => {
            "Try the survey camera. Steer through the squadron as the others keep station."
        }
    }
}
