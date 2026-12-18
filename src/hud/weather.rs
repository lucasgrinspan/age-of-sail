//! The input and paint paths share dimensions in Ink's logical units.
use super::*;
use crate::forecast::{Forecast, ROWS, RULES};

const SIZE: Vec2 = vec2(916., 558.);
const PAD: f32 = 30.;
const TOP: f32 = 136.;
const ROW: f32 = 41.;
const COLUMN: f32 = 294.;
const TRACK: f32 = 268.;
const APPLY: Vec2 = vec2(691., 489.);
const PRESET: Vec2 = vec2(403., 23.);
const TAB: f32 = 123.;
const COLORS: [Vec4; 3] = [GOLD, MINT, vec4(0.52, 0.74, 1., 1.)];

fn track(i: usize) -> Vec2 {
    vec2(
        PAD + COLUMN * (i / ROWS) as f32,
        TOP + ROW * (i % ROWS) as f32,
    )
}

impl Hud {
    fn weather_local(&self, pixel: Vec2) -> Vec2 {
        pixel / self.ink.scale - (self.ink.screen - SIZE) * 0.5
    }
    pub fn drag_weather(&self, c: &mut Bridge, p: Vec2) {
        if let Some(sheet) = &mut c.weather
            && sheet.dragging
        {
            sheet.scrub((self.weather_local(p).x - track(sheet.selected).x) / TRACK);
        }
    }
    pub fn click_weather(&self, c: &mut Bridge, p: Vec2) {
        let q = self.weather_local(p);
        if (APPLY.x..=APPLY.x + 195.).contains(&q.x) && (APPLY.y..=APPLY.y + 43.).contains(&q.y) {
            c.apply_weather();
        } else if (PAD..PAD + 120.).contains(&q.x) && (APPLY.y..=APPLY.y + 43.).contains(&q.y) {
            c.weather = None;
        } else if let Some(sheet) = &mut c.weather {
            let a = q - PRESET;
            if (0. ..TAB * 4.).contains(&a.x) && (0. ..35.).contains(&a.y) && a.x % TAB < TAB - 9. {
                sheet.preset((a.x / TAB) as usize);
                return;
            }
            for i in 0..RULES.len() {
                let offset = q - track(i);
                if (-5. ..=TRACK + 5.).contains(&offset.x) && (-4. ..=ROW - 4.).contains(&offset.y)
                {
                    sheet.selected = i;
                    sheet.dragging = offset.y >= 17.;
                    if sheet.dragging {
                        sheet.scrub(offset.x / TRACK);
                    }
                    return;
                }
            }
        }
    }
}

pub(super) fn show(ui: &mut Ink, c: &Bridge, editor: &Forecast) {
    let o = (ui.screen - SIZE) * 0.5;
    ui.rect(Vec2::ZERO, ui.screen, INK.with_w(0.48));
    ui.rect(o, SIZE, INK.with_w(0.968));
    ui.rect(o, vec2(SIZE.x, 1.3), GOLD);
    ui.text(Title, o + vec2(PAD, 52.), LEFT, 37., IVORY, "Wind & sea");
    ui.body(o + vec2(226., 47.), 16., DIM, "F3    /    Paused");
    for (i, name) in ["Glass", "Chop", "Swell", "Gale"].iter().enumerate() {
        let p = o + PRESET + Vec2::X * (TAB * i as f32);
        ui.rect(p, vec2(TAB - 9., 35.), DIM.with_w(0.105));
        ui.body(p + vec2(13., 23.), 16., GOLD, &(i + 1).to_string());
        ui.body(p + vec2(39., 23.), 18., IVORY, name);
    }
    let now = c.sim.weather();
    ui.body(o + vec2(PAD, 86.), 17., DIM, "At the ship");
    ui.body(
        o + vec2(135., 86.),
        17.,
        IVORY,
        &format!(
            "Wind from {}   {:.1} kn           Current to {}   {:.1} kn           Tide    {:+.2} m",
            bearing((-now.wind.x).atan2(now.wind.y)),
            now.wind.length() * KNOTS,
            bearing(now.current.x.atan2(-now.current.y)),
            now.current.length() * KNOTS,
            now.tide
        ),
    );
    ui.rect(
        o + vec2(PAD, 99.),
        vec2(SIZE.x - 2. * PAD, 1.),
        DIM.with_w(0.22),
    );
    for (col, title) in ["WIND & SKY", "WAVE TRAINS", "CURRENT & TIDE"]
        .iter()
        .enumerate()
    {
        ui.body(
            o + vec2(PAD + COLUMN * col as f32, 122.),
            16.,
            COLORS[col],
            title,
        );
    }
    for (i, rule) in RULES.iter().enumerate() {
        let p = o + track(i);
        let color = COLORS[i / ROWS];
        let selected = editor.selected == i;
        if selected {
            ui.rect(
                p - vec2(8., 3.),
                vec2(TRACK + 16., ROW - 2.),
                color.with_w(0.086),
            );
        }
        ui.body(
            p + vec2(0., 14.),
            18.,
            if selected { color } else { IVORY },
            rule.name,
        );
        ui.text(
            Body,
            p + vec2(TRACK, 14.),
            RIGHT,
            17.,
            color,
            &editor.display(i),
        );
        let a = p + vec2(0., 26.);
        let level = editor.amount(i) * TRACK;
        ui.rect(a, vec2(TRACK, 2.), DIM.with_w(0.26));
        ui.rect(a, vec2(level, 2.), color.with_w(0.82));
        let knob = a + vec2(level, 1.);
        if selected {
            ui.ring(knob, 7.6, 1., color);
        }
        ui.disk(knob, 4.35, color);
    }
    ui.rect(
        o + vec2(PAD, 474.),
        vec2(SIZE.x - 2. * PAD, 1.),
        DIM.with_w(0.27),
    );
    ui.body(o + vec2(PAD, 503.), 17., GOLD, "Esc    Cancel");
    let (color, controls) = if editor.steep_cross_sea() {
        (
            GOLD,
            "Knockdown risk. Lengthen the periods or ease sharpness.",
        )
    } else {
        (
            DIM,
            "Drag a slider, or use arrows to adjust and Tab to switch column.",
        )
    };
    ui.body(o + vec2(148., 503.), 17., color, controls);
    ui.body(o + vec2(PAD, 532.), 17., IVORY, RULES[editor.selected].hint);
    ui.rect(o + APPLY, vec2(195., 43.), MINT);
    ui.text(
        Body,
        o + APPLY + vec2(97.5, 28.),
        CENTER,
        19.,
        INK,
        "Enter    Set weather",
    );
}
