//! Local sailing chart. All tracks and marks live in launch space. Clicking
//! orders the bearing of a point at that instant, with no course corrections.
use super::*;
use passage::bay::{self, CHANNEL, CURRENTS, ISLANDS};

pub(super) const GRID: [u32; 2] = [512, 640];
const TOP_LEFT: Vec2 = vec2(-241., -552.);
const EXTENT: Vec2 = vec2(512., 640.);

pub(super) fn soundings() -> Vec<half::f16> {
    use rayon::prelude::*;
    let mut data = vec![half::f16::ZERO; (GRID[0] * GRID[1]) as usize];
    data.par_chunks_mut(GRID[0] as usize)
        .enumerate()
        .for_each(|(j, row)| {
            let p = TOP_LEFT + vec2(0.5, j as f32 + 0.5);
            for (i, d) in row.iter_mut().enumerate() {
                *d = half::f16::from_f32(bay::sounding(p + vec2(i as f32, 0.)));
            }
        });
    data
}

struct Sheet {
    origin: Vec2,
    size: Vec2,
}
impl Sheet {
    fn new(screen: Vec2) -> Self {
        let h = (screen.y - 386.).min(425.);
        Self {
            origin: vec2(38., 147.),
            size: EXTENT * (h / EXTENT.y),
        }
    }
    fn plot(&self, p: Vec2) -> Vec2 {
        self.origin + (p - TOP_LEFT) * self.size / EXTENT
    }
    fn on_sheet(&self, p: Vec2) -> bool {
        let t = (p - self.origin) / self.size;
        t.min_element() >= 0. && t.max_element() <= 1.
    }
    fn ray(&self, ui: &mut Ink, from: Vec2, bearing: f32, color: Vec4) {
        let unit = dir(bearing);
        for i in 1..=25 {
            let a = from + (9. * i as f32 + 3.) * unit;
            let b = a + unit * 5.;
            if !self.on_sheet(b) {
                break;
            }
            ui.line(a, b, 1.6, color);
        }
    }
}

pub(super) fn heading(ui: &Ink, c: &Bridge, p: Vec2) -> Option<f32> {
    let s = Sheet::new(ui.screen);
    let vessel = s.plot(c.sim.player().position.xz() - c.sim.chart_offset());
    let d = p - vessel;
    (s.on_sheet(p) && d.length() > 4.).then(|| d.x.atan2(-d.y).to_degrees().round().to_radians())
}

pub(super) fn show(ui: &mut Ink, gpu: &Gpu, c: &Bridge) {
    let s = Sheet::new(ui.screen);
    let ship = c.sim.player();
    let pos = ship.position.xz() - c.sim.chart_offset();
    let v = s.plot(pos);
    let here = c.sim.weather();
    let sea = c.sim.ocean.weather(ship.position.xz());
    let tight = s.size.x < 246.;
    let font = if tight { 14. } else { 16. };
    let frame = s.origin - vec2(12., 33.);
    let size = s.size + vec2(24., 89.);
    let edge = frame + size;
    ui.rect(frame, size, INK.with_w(0.93));
    ui.rect(frame, vec2(size.x, 1.4), MINT);
    ui.body(
        frame + vec2(12., 23.),
        font,
        MINT,
        if tight {
            "PILOTAGE"
        } else {
            "PILOTAGE     /     NORTH UP"
        },
    );
    ui.text(
        Body,
        vec2(edge.x - 12., frame.y + 23.),
        RIGHT,
        font,
        DIM,
        "F4",
    );
    ui.chart(gpu, s.origin, s.size, here.tide, ship.spec.loaded_draft());

    for i in -2..=2 {
        let a = s.plot(vec2(i as f32 * 100., TOP_LEFT.y));
        ui.line(a, a + Vec2::Y * s.size.y, 0.8, IVORY.with_w(0.115));
    }
    for j in -5..=0 {
        let a = s.plot(vec2(TOP_LEFT.x, j as f32 * 100.));
        ui.line(a, a + Vec2::X * s.size.x, 0.8, IVORY.with_w(0.115));
    }
    // Length is compressed to keep arrows apart in a strong race.
    let spacing = if tight { 64 } else { 44 };
    for j in (-(512i32)..60).step_by(spacing) {
        for i in (-210i32..250).step_by(spacing) {
            let p = vec2(i as f32, j as f32);
            let at = s.plot(p);
            let velocity = CURRENTS.sample(p, sea.current, here.tide);
            let speed = velocity.length();
            if speed < 0.025 || at.distance(v) < 19. || bay::sounding(p) + here.tide < 1. {
                continue;
            }
            if CHANNEL.iter().any(|g| {
                (g.center - p)
                    .abs()
                    .cmplt(vec2(g.half_width + 9., 14.))
                    .all()
            }) {
                continue;
            }
            let axis = velocity / speed;
            let right = axis.perp();
            let len = (speed.sqrt() * 5.1 + 5.7).min(15.8) * s.size.x.min(250.) / 250.;
            let a = at - axis * len * 0.5;
            let b = at + axis * len * 0.5;
            if !s.on_sheet(a) || !s.on_sheet(b) {
                continue;
            }
            let f = (speed * 0.47).min(1.);
            let color = vec4(0.42, 0.84, 0.91, 0.43 + 0.28 * f);
            ui.line(a, b - axis * 1.3, 1.2, color);
            let d = 2.5 + 1.8 * f;
            ui.tri(
                b,
                b - (axis + right * 0.55) * d,
                b - (axis - right * 0.55) * d,
                color,
            );
        }
    }

    let beacon = s.plot(ISLANDS[0].along(-0.575, 0.71));
    ui.ring(beacon, 4., 1.4, GOLD);
    ui.disk(beacon, 1.7, IVORY);
    let bar = s.origin + vec2(13., s.size.y - 13.);
    let end = bar + vec2(100. * s.size.x / EXTENT.x, 0.);
    ui.line(bar, end, 1.6, IVORY);
    for p in [bar, end] {
        ui.line(p, p - Vec2::Y * 5., 1.6, IVORY);
    }
    ui.text(Body, bar - Vec2::Y * 7., LEFT, 12., IVORY, "100 m");

    for (i, gate) in CHANNEL.iter().enumerate() {
        let [a, b] = gate.marks().map(|p| s.plot(p));
        let now = i == c.sim.gates;
        let alpha = if i < c.sim.gates { 0.42 } else { 1. };
        ui.line(
            a,
            b,
            if now { 2.5 } else { 1. },
            if now { GOLD } else { IVORY.with_w(alpha * 0.6) },
        );
        for (p, tone) in [(a, PORT), (b, MINT)] {
            ui.disk(p, 4.7, INK);
            ui.disk(p, 3.4, tone.with_w(alpha));
            if now {
                ui.ring(p, 5.5, 1.2, GOLD);
            }
        }
        ui.text(
            Body,
            b + vec2(9., 4.),
            LEFT,
            14.,
            if now { GOLD } else { IVORY.with_w(alpha) },
            &(i + 1).to_string(),
        );
    }
    let mut a = v;
    for &p in c.track.iter().rev() {
        let b = s.plot(p);
        if s.on_sheet(a) && s.on_sheet(b) && a.distance(b) > 0.04 {
            ui.line(a, b, 1.75, GOLD.with_w(0.77));
        }
        a = b;
    }
    if s.on_sheet(v) {
        if let Some(course) = c.sim.heading_order() {
            s.ray(ui, v, course, MINT);
        }
        let axis = dir(ship.heading());
        let side = axis.perp();
        for (color, l) in [(INK, 1.48), (IVORY, 1.)] {
            ui.tri(
                v + axis * 8.7 * l,
                v + (side * 4.7 - axis * 6.) * l,
                v - (side * 4.7 + axis * 6.) * l,
                color,
            );
        }
    }
    let row = s.origin + vec2(0., s.size.y + 22.);
    let drift = here.current;
    let set = if drift.length() < 0.025 {
        "Slack water".to_owned()
    } else {
        format!(
            "Set {}   {:.1} kn",
            bearing(drift.x.atan2(-drift.y)),
            drift.length() * KNOTS
        )
    };
    if tight {
        ui.body(row, font, IVORY, &set);
        ui.body(row + vec2(0., 21.), font, GOLD, "Click to steer");
    } else {
        ui.body(row, font, IVORY, &set);
        ui.text(
            Body,
            row + vec2(s.size.x, 0.),
            RIGHT,
            font,
            DIM,
            &format!("Tide {:+.1} m", here.tide),
        );
        ui.body(row + vec2(0., 22.), font, GOLD, "Click to steer");
        let h = c.sim.under_keel().unwrap_or_default();
        ui.text(
            Body,
            row + vec2(s.size.x, 22.),
            RIGHT,
            font,
            if h < 0.3 { PORT } else { IVORY },
            &format!("{h:.1} m under keel"),
        );
    }
}
