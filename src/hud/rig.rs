//! Sail plan, direct canvas selection and individual sheet/brace orders.
//! Geometry for the table and tracks is shared by painting and hit testing.
use super::*;
use passage::Order;
use vessel::{SailKind, SailState, SailStatus};

const WIDTH: f32 = 354.;
const HEADING: f32 = 34.;

#[derive(Clone, Copy)]
enum Control {
    Area,
    Trim,
}

/// One order can be dragged beyond the ends of the track. The original
/// sail retains the grab until the button is released or a key intervenes.
#[derive(Clone, Copy)]
pub struct SailDrag {
    sail: usize,
    control: Control,
    start: f32,
    width: f32,
}

impl SailDrag {
    pub fn update(self, c: &mut Bridge, x: f32) {
        let t = ((x - self.start) / self.width).clamp(0., 1.);
        let i = self.sail;
        let order = match self.control {
            Control::Area => Order::Sail(i, (100. * t).round() * 0.01),
            Control::Trim => {
                let limit = c.sim.player().spec.sails[i].limit;
                let angle = (t * 2. - 1.) * limit;
                // A short detent at zero makes it easy to square a yard.
                Order::Trim(
                    i,
                    Some(if angle.abs() < 1.5_f32.to_radians() {
                        0.
                    } else {
                        angle
                    }),
                )
            }
        };
        c.issue(order);
    }
}

struct Plan {
    top: Vec2,
    row: f32,
    foot: Vec2,
    bottom: f32,
    compact: bool,
}

impl Plan {
    fn new(screen: Vec2, n: usize) -> Self {
        let top = vec2(screen.x - 25. - WIDTH, 90.);
        let compact = screen.y < 654.;
        let footer = if compact { 99. } else { 147. };
        let row = ((screen.y - 155. - top.y - HEADING - footer) / n as f32).clamp(15., 25.);
        let foot = top + vec2(0., HEADING + row * n as f32);
        Self {
            top,
            row,
            foot,
            bottom: foot.y + footer,
            compact,
        }
    }

    fn track(&self, control: Control) -> (Vec2, f32) {
        let i = match control {
            Control::Area => 0.,
            Control::Trim => 1.,
        };
        if self.compact {
            (self.foot + vec2(77., 20. + i * 28.), WIDTH - 179.)
        } else {
            (self.foot + vec2(125., 48. + i * 45.), WIDTH - 147.)
        }
    }

    fn button(&self) -> Vec2 {
        vec2(self.top.x + WIDTH - 99., self.bottom - 36.)
    }
}

pub(super) fn click(
    c: &mut Bridge,
    screen: Vec2,
    point: Vec2,
    scale: f32,
    pick: impl FnOnce() -> Option<usize>,
) -> Option<(Cue, Option<SailDrag>)> {
    let n = c.sim.player().sails.len();
    let layout = Plan::new(screen, n);
    let p = point - layout.top;
    let sail = if (0. ..WIDTH).contains(&p.x) && (layout.top.y..layout.bottom).contains(&point.y) {
        if p.y >= HEADING && point.y < layout.foot.y {
            ((p.y - HEADING) / layout.row) as usize
        } else {
            let b = point - layout.button();
            if (0. ..85.).contains(&b.x) && (0. ..27.).contains(&b.y) {
                c.sail_list = true;
                c.issue(Order::Trim(c.selected, None));
                return Some((Cue::Brace, None));
            }
            for control in [Control::Area, Control::Trim] {
                let (start, width) = layout.track(control);
                let d = point - start;
                if d.y.abs() <= 12. && (-6. ..=width + 6.).contains(&d.x) {
                    let grab = SailDrag {
                        sail: c.selected,
                        control,
                        start: start.x * scale,
                        width: width * scale,
                    };
                    c.sail_list = true;
                    grab.update(c, point.x * scale);
                    let cue = match control {
                        Control::Area => Cue::Canvas,
                        Control::Trim => Cue::Brace,
                    };
                    return Some((cue, Some(grab)));
                }
            }
            return None;
        }
    } else {
        pick()?
    };
    if sail >= n {
        return None;
    }
    c.selected = sail;
    c.sail_list = true;
    Some((Cue::Brace, None))
}

pub(super) fn show(ui: &mut Ink, c: &Bridge) {
    let ship = c.sim.player();
    let plan = Plan::new(ui.screen, ship.sails.len());
    let o = plan.top;
    let row = plan.row;
    let i = c.selected;
    let sheet = &ship.sails[i];
    let spec = &ship.spec.sails[i];
    let corners = spec.posed_corners(sheet.angle, sheet.set);
    let center = corners.iter().copied().sum::<Vec3>() * 0.25;
    let world = ship.position + ship.orientation * center;
    let clip = c.camera.view(&c.sim).vp(ui.screen.x / ui.screen.y) * world.extend(1.);
    if clip.w > 0. && (clip.xy() / clip.w).abs().max_element() < 0.97 {
        let pos = (clip.xy() / clip.w * vec2(0.5, -0.5) + 0.5) * ui.screen;
        let dest = o + vec2(0., HEADING + row * (i as f32 + 0.5));
        if pos.x < o.x - 12. {
            let edge = pos + (dest - pos).normalize_or_zero() * 9.;
            ui.line(edge, dest, 2.4, INK.with_w(0.57));
            ui.line(edge, dest, 1.1, GOLD.with_w(0.94));
            ui.disk(pos, 8.3, INK.with_w(0.69));
            ui.ring(pos, 8., 1.1, GOLD);
            ui.disk(pos, 3.5, IVORY);
        }
    }
    ui.rect(o, vec2(WIDTH, plan.bottom - o.y), INK.with_w(0.91));
    ui.rect(o, vec2(WIDTH, 1.2), GOLD.with_w(0.66));
    ui.body(o + vec2(14., 23.), 16., GOLD, "RIG");
    ui.body(o + vec2(56., 23.), 15., IVORY, "Pick a sail");
    ui.text(Body, o + vec2(185., 23.), CENTER, 15., DIM, "Set");
    ui.text(Body, o + vec2(262., 23.), RIGHT, 15., DIM, "Trim");
    ui.text(Body, o + vec2(WIDTH - 14., 23.), RIGHT, 15., DIM, "State");
    for (j, sail_spec) in ship.spec.sails.iter().enumerate() {
        let p = o + vec2(14., HEADING + row * (j as f32 + 0.70));
        let sail = &ship.sails[j];
        let tint = if i == j {
            ui.rect(
                vec2(o.x, p.y - row * 0.7),
                vec2(WIDTH, row),
                GOLD.with_w(0.093),
            );
            ui.rect(vec2(o.x, p.y - row * 0.7), vec2(3., row), GOLD);
            GOLD
        } else if sail.set <= 0.001 {
            DIM.with_w(0.66)
        } else {
            IVORY
        };
        let sz = row.min(18.);
        ui.body(p, sz, tint, sail_spec.name);
        let x = o.x + 164.;
        ui.rect(vec2(x, p.y - 6.), vec2(42., 3.), DIM.with_w(0.23));
        ui.rect(vec2(x, p.y - 6.), vec2(42. * sail.set, 3.), tint);
        ui.rect(
            vec2(x + 42. * sail.target - 0.5, p.y - 8.),
            vec2(1.4, 7.),
            MINT,
        );
        ui.text(
            Body,
            vec2(o.x + 262., p.y),
            RIGHT,
            sz,
            if sail.trim.is_some() { MINT } else { tint },
            &degrees(sail.angle),
        );
        let status = ship.sail_status(j);
        let wet = ship.sail_immersion(j).unwrap();
        let immersion;
        ui.text(
            Body,
            vec2(o.x + WIDTH - 14., p.y),
            RIGHT,
            sz,
            if wet > 0.005 {
                MINT
            } else {
                match status {
                    SailStatus::Aback => PORT,
                    SailStatus::Luffing => GOLD,
                    _ => tint,
                }
            },
            if wet > 0.005 {
                immersion = format!("Wet {:.0}%", wet * 100.);
                &immersion
            } else {
                status.name()
            },
        );
    }
    ui.rect(
        plan.foot + vec2(10., 3.),
        vec2(WIDTH - 20., 1.),
        DIM.with_w(0.39),
    );
    let square = spec.kind == SailKind::Square;
    if !plan.compact {
        dial(ui, plan.foot + vec2(62., 60.), square, sheet, spec.limit);
    }
    let value = |x: f32| format!("{:.0}%", x * 100.);
    let amount = if (sheet.set - sheet.target).abs() < 0.005 {
        value(sheet.target)
    } else {
        format!("{}  /  {}", value(sheet.set), value(sheet.target))
    };
    let angle = match sheet.trim {
        Some(to) if (to - sheet.angle).abs() > 0.01 => {
            format!("{}  /  {}", degrees(sheet.angle), degrees(to))
        }
        Some(to) => degrees(to),
        None => format!("Crew   {}", degrees(sheet.angle)),
    };
    let brace = |r: f32| 0.5 + 0.5 * r / spec.limit;
    for (control, label, readout, actual, ordered) in [
        (Control::Area, "Set", amount, sheet.set, Some(sheet.target)),
        (
            Control::Trim,
            if square { "Brace" } else { "Sheet" },
            angle,
            brace(sheet.angle),
            sheet.trim.map(brace),
        ),
    ] {
        let (p, w) = plan.track(control);
        let (left, right) = if plan.compact {
            (vec2(o.x + 14., p.y + 5.), vec2(o.x + WIDTH - 14., p.y + 5.))
        } else {
            (p - vec2(0., 14.), p + vec2(w, -14.))
        };
        ui.body(left, 16., GOLD, label);
        ui.text(
            Body,
            right,
            RIGHT,
            16.,
            if ordered.is_some() { MINT } else { IVORY },
            &readout,
        );
        let zero = match control {
            Control::Area => 0.,
            Control::Trim => 0.5,
        };
        ui.line(p, p + Vec2::X * w, 3., DIM.with_w(0.57));
        let mark = |t: f32| p + Vec2::X * (t * w);
        for j in 0..=10 {
            let q = mark(j as f32 * 0.1);
            let d = Vec2::Y * if j % 5 == 0 { 5. } else { 2.5 };
            ui.line(q - d, q + d, 1.1, DIM);
        }
        ui.line(mark(zero), mark(actual), 3., IVORY);
        ui.disk(mark(actual), 3.4, IVORY);
        if let Some(order) = ordered {
            let to = mark(order);
            ui.disk(to, 5.6, INK);
            ui.ring(to, 5.4, 2.1, MINT);
        }
    }
    let f = ship.orientation.conjugate() * sheet.force * 0.001;
    let origin = vec2(o.x + 14., plan.bottom - 17.);
    for (j, (label, load)) in [("Drive", -f.z), ("Side", f.x)].into_iter().enumerate() {
        let load = if load.abs() < 0.05 { 0. } else { load };
        let p = origin + vec2(j as f32 * 119., 0.);
        ui.body(p, 15., DIM, label);
        ui.text(
            Body,
            p + vec2(106., 0.),
            RIGHT,
            15.,
            if j == 0 && load < 0. { PORT } else { IVORY },
            &format!("{load:+.1} kN"),
        );
    }
    let button = plan.button();
    let active = sheet.trim.is_none();
    ui.rect(
        button,
        vec2(85., 27.),
        MINT.with_w(if active { 0.15 } else { 0.06 }),
    );
    ui.text(
        Body,
        button + vec2(42.5, 18.),
        CENTER,
        16.,
        if active { MINT } else { IVORY },
        "V   Auto",
    );
}

fn degrees(rad: f32) -> String {
    let angle = rad.to_degrees().round() as i32;
    if angle == 0 {
        "0°".to_owned()
    } else {
        format!("{angle:+}°")
    }
}

/// View down the mast. The gold vane points downwind, the white chord
/// follows the actual angle and camber, the mint line is the manual order.
fn dial(ui: &mut Ink, p: Vec2, square: bool, sheet: &SailState, limit: f32) {
    let r = 46.;
    ui.disk(p, r, INK.with_w(0.76));
    ui.ring(p, r, 1., DIM.with_w(0.68));
    ui.line(p - Vec2::Y * 36., p + Vec2::Y * 35., 1., DIM.with_w(0.52));
    let bow = p - Vec2::Y * 41.;
    ui.tri(bow, bow + vec2(-3.8, 7.), bow + vec2(3.8, 7.), IVORY);
    let along = |a: f32| {
        if square {
            vec2(a.cos(), -a.sin())
        } else {
            vec2(a.sin(), a.cos())
        }
    };
    for side in [-1., 1.] {
        if !square && side < 0. {
            continue;
        }
        for j in -6..=6 {
            let a = j as f32 * limit / 6.;
            let d = along(a) * side;
            let len = if j % 6 == 0 { 6. } else { 2.8 };
            ui.line(p + d * 43., p + d * (43. - len), 1., DIM.with_w(0.55));
        }
    }
    let chord = |angle: f32| {
        let d = along(angle);
        if square {
            (p - 31. * d, p + 31. * d)
        } else {
            (p - d * 13., p + d * 33.)
        }
    };
    if let Some(target) = sheet.trim {
        let (a, b) = chord(target);
        ui.line(a, b, 1.9, MINT);
    }
    let (a, b) = chord(sheet.angle);
    let normal = -along(sheet.angle).perp();
    let mut last = a;
    let color = if sheet.set > 0.003 { IVORY } else { DIM };
    for j in 1..=12 {
        let t = j as f32 / 12.;
        let q = a.lerp(b, t) + normal * (t * (1. - t) * 31. * sheet.billow);
        ui.line(last, q, 2.2, color);
        last = q;
    }
    ui.disk(if square { p } else { a }, 2.7, IVORY);
    ui.disk(b, 2.6, if sheet.trim.is_some() { MINT } else { IVORY });
    if let Some(d) = sheet.airflow.try_normalize() {
        let tip = p - d * 28.;
        let base = p - d * 49.;
        ui.tri(tip, base + 6. * d.perp(), base - 6. * d.perp(), GOLD);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Options;
    use clap::Parser;

    #[test]
    fn drag_orders_go_only_to_the_selected_sail_and_only_an_order_takes_over() {
        for (screen, scale) in [(vec2(960., 580.), 0.62), (vec2(1600., 900.), 2.4)] {
            let mut c = Bridge::new(Options::parse_from([
                "age-of-sail",
                "-s",
                "swell",
                "--demo",
                "--rig-list",
            ]));
            let n = c.sim.player().sails.len();
            let layout = Plan::new(screen, n);
            assert!(layout.bottom < screen.y - 148.);
            let lower = layout.foot - vec2(-30., 4.);
            let row = click(&mut c, screen, lower, scale, || {
                panic!("table has priority")
            });
            assert!(row.unwrap().1.is_none());
            assert_eq!(c.selected, n - 1);
            let mid = screen * 0.5;
            click(&mut c, screen, mid, scale, || Some(6)).unwrap();
            assert_eq!(c.selected, 6);
            assert!(c.playback.active());

            let start = c.sim.player().sails.clone();
            let (a, span) = layout.track(Control::Area);
            let grab = click(&mut c, screen, a, scale, || None).unwrap().1.unwrap();
            assert!(!c.playback.active());
            assert_eq!(c.sim.player().sails[6].target, 0.);
            grab.update(&mut c, scale * (a.x + span * 0.24));
            assert!((c.sim.player().sails[6].target - 0.24).abs() < 1e-6);

            let (p, width) = layout.track(Control::Trim);
            let grab = click(&mut c, screen, p, scale, || None).unwrap().1.unwrap();
            let limit = c.sim.player().spec.sails[6].limit;
            let trim = |c: &Bridge| c.sim.player().sails[6].trim;
            assert_eq!(trim(&c), Some(-limit));
            grab.update(&mut c, (p.x + width * 0.5) * scale);
            assert_eq!(trim(&c), Some(0.));
            grab.update(&mut c, (p.x + width + 1.) * scale);
            assert_eq!(trim(&c), Some(limit));
            for (s, old) in c.sim.player().sails.iter().zip(&start) {
                assert_eq!(s.set, old.set);
                assert_eq!(s.angle, old.angle);
            }
            click(
                &mut c,
                screen,
                layout.button() + Vec2::splat(5.),
                scale,
                || None,
            )
            .unwrap();
            assert_eq!(trim(&c), None);
            for (i, (s, old)) in c.sim.player().sails.iter().zip(&start).enumerate() {
                if i != 6 {
                    assert_eq!(s.target, old.target);
                    assert_eq!(s.trim, old.trim);
                }
            }
        }
    }

    #[test]
    fn the_main_course_can_back_and_refill_on_its_own() {
        let mut c = Bridge::new(Options::parse_from([
            "age-of-sail",
            "--orders",
            "trials/brace.orders",
        ]));
        for second in [8, 13, 18, 22, 27] {
            while c.sim.tick < second * HZ {
                c.step();
            }
            let ship = c.sim.player();
            let sail = &ship.sails[5];
            assert_eq!(c.selected, 5);
            let drive = ship.forward().dot(sail.force) * 0.001;
            let backed = matches!(second, 13 | 18);
            let status = if backed {
                SailStatus::Aback
            } else {
                SailStatus::Drawing
            };
            assert_eq!(ship.sail_status(5), status);
            assert!(if backed { drive < -0.6 } else { drive > 1.0 });
            assert!(sail.airflow.length() > 2.);
            assert!(
                ship.sails
                    .iter()
                    .enumerate()
                    .all(|(i, s)| i == 5 || s.trim.is_none())
            );
            eprintln!(
                "t{second} main course {status:?} {drive:+.2} kN at {:.0}% canvas",
                sail.set * 100.
            );
        }
    }
}
