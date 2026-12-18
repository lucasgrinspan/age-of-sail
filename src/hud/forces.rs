//! Project the solver's own forces, not a second approximation based on
//! canvas area. Reference magnitudes differ between sails, strips and helm.
//! The panel reports signed components in the ship's horizontal frame.
use super::*;
use glam::Vec2Swizzles;
use vessel::Applied;

fn arrow(ui: &mut Ink, from: Vec2, to: Vec2, color: Vec4) {
    let d = to - from;
    let length = d.length();
    if length < 2. {
        return;
    }
    let along = d / length;
    let width = (length * 0.23).clamp(2., 5.);
    let normal = along.perp() * width;
    let end = to - along * width * 1.85;
    let outline = INK.with_w(0.78);
    ui.line(from, end, 4.4, outline);
    ui.tri(
        to + along * 2.,
        end + normal * 1.42 - along,
        end - normal * 1.42 - along,
        outline,
    );
    ui.line(from, end, 2.1, color);
    ui.tri(to, end + normal, end - normal, color);
    ui.disk(from, 3.1, outline);
    ui.disk(from, 1.95, color);
}

pub(super) fn show(ui: &mut Ink, c: &Bridge) {
    let ship = c.sim.player();
    let Some(trace) = ship.trace() else {
        return;
    };
    let vp = c.camera.view(&c.sim).vp(ui.screen.x / ui.screen.y);
    let forward = ship.forward().with_y(0.).normalize_or(Vec3::NEG_Z);
    let right = forward.cross(Vec3::Y);
    let p0 = ship.position;
    let display_size = ui.screen;
    let screen = |point: Vec3| {
        let clip = vp * point.extend(1.);
        let uv = clip.xy() / clip.w * vec2(0.5, -0.5) + 0.5;
        (clip.w > 0.5 && uv.min_element() > 0. && uv.max_element() < 1.)
            .then_some(uv * display_size)
    };
    let scale = ship.spec.length;
    let weight = ship.spec.displacement() * 9.81;
    let draw = |ui: &mut Ink, load: Applied, reference: f32, tint: Vec4| {
        let position = p0 + load.arm;
        let r = (load.force.length() / reference).sqrt().min(1.65);
        let tip = position + load.force.normalize_or_zero() * (r * scale * 0.15);
        if let (Some(a), Some(b)) = (screen(position), screen(tip)) {
            arrow(ui, a, b, tint);
        }
    };
    for &load in trace.waterplane() {
        draw(ui, load, weight / 8., MINT);
    }
    draw(ui, trace.rudder, weight * 0.032, PORT);
    let mut total = Vec3::ZERO;
    for i in 0..ship.sails.len() {
        let load = ship.sail_load(i).unwrap();
        total += load.force;
        draw(ui, load, weight * 0.00076, GOLD);
    }

    let origin = vec2(25., 117.);
    let expanded = ui.screen.y >= 703.;
    let flow = ship.deck_water().filter(|_| ui.screen.y >= 812.);
    let size = vec2(
        276.,
        if flow.is_some() {
            517.
        } else if expanded {
            383.
        } else {
            273.
        },
    );
    ui.rect(origin, size, INK.with_w(0.91));
    ui.rect(origin, vec2(size.x, 1.2), MINT.with_w(0.77));
    ui.body(origin + vec2(15., 26.), 16., IVORY, "APPLIED LOADS");
    let end = origin.x + size.x - 15.;
    ui.text(Body, vec2(end, origin.y + 26.), RIGHT, 15., DIM, "F2");
    let rows = [
        ("Sail drive", GOLD, total.dot(forward) * 0.001, "kN"),
        ("Sail side force", GOLD, total.dot(right) * 0.001, "kN"),
        (
            "Rudder side force",
            PORT,
            trace.rudder.force.dot(right) * 0.001,
            "kN",
        ),
        (
            "Surge assist",
            IVORY,
            trace.assist.dot(forward) * 0.001,
            "kN",
        ),
        ("Heave", DIM, ship.velocity.y, "m/s"),
        ("Pitch", DIM, ship.pitch().to_degrees(), "°"),
        ("Turn", DIM, ship.heading_rate().to_degrees(), "°/s"),
    ];
    for (i, (name, color, value, unit)) in rows.into_iter().enumerate() {
        let y = origin.y + 51. + i as f32 * 22.;
        ui.body(vec2(origin.x + 15., y), 17., color, name);
        ui.text(
            Body,
            vec2(end, y),
            RIGHT,
            17.,
            IVORY,
            &format!("{value:+.1} {unit}"),
        );
    }

    ui.rect(
        origin + vec2(15., 184.),
        vec2(size.x - 30., 1.),
        DIM.with_w(0.34),
    );
    ui.body(origin + vec2(15., 206.), 15., MINT, "WATERPLANE");
    ui.text(
        Body,
        vec2(end, origin.y + 206.),
        RIGHT,
        15.,
        DIM,
        "Bow to stern",
    );
    let center = origin.y + 236.;
    let spacing = (size.x - 30.) / 7.;
    // Looking down, bow left, starboard up. The short ticks
    // show one fourteenth of the weight at each station.
    for (i, pair) in trace.waterplane().as_chunks::<2>().0.iter().enumerate() {
        let x = origin.x + 15. + spacing * i as f32;
        for (entry, s) in pair.iter().zip([1., -1.]) {
            let length = (entry.force.y * 14. / weight * 11.).clamp(0., 24.);
            let dx = spacing - 4.;
            let y = center + s;
            ui.rect(
                vec2(x + 2., y + s.min(0.) * length),
                vec2(dx, length),
                MINT.with_w(0.69),
            );
            ui.rect(vec2(x + 2., y + s * 11.), vec2(dx, 1.), IVORY.with_w(0.51));
        }
    }
    ui.line(
        vec2(origin.x + 15., center),
        vec2(end, center),
        1.,
        DIM.with_w(0.54),
    );
    if expanded {
        let q = origin + vec2(15., 271.);
        ui.rect(q, vec2(size.x - 30., 1.), DIM.with_w(0.34));
        let mut row = |y: f32, name: &str, value: String| {
            ui.body(q + vec2(0., y), 17., DIM, name);
            ui.text(Body, vec2(end, q.y + y), RIGHT, 17., IVORY, &value);
        };
        let motion = |v: Vec2| {
            if v.length_squared() < 0.0009 {
                return "0.0 kn".to_owned();
            }
            format!(
                "{}    {:.1} kn",
                bearing(v.x.atan2(-v.y)),
                v.length() * KNOTS
            )
        };
        let water = c.sim.weather();
        row(23., "Over ground", motion(ship.velocity.xz()));
        row(45., "Current to", motion(water.current));
        let wet = ship.submerged_sail_area();
        if wet > 0.05 {
            row(
                67.,
                "Sails in sea",
                format!(
                    "{wet:.1} m²    {:.1} kN",
                    trace.canvas_water.length() * 0.001
                ),
            );
        } else {
            row(67., "Tide", format!("{:+.2} m", water.tide));
        }
        if let Some(bed) = c.sim.ground_reaction().filter(|b| b.count > 0) {
            let kn = 0.001 * bed.impulse.y / passage::STEP;
            row(89., "Bed load", format!("{kn:.1} kN"));
        } else if let Some(gap) = c.sim.under_keel() {
            row(89., "Under keel", format!("{:.2} m", gap.max(0.)));
        } else if c.sim.ships().len() > 1 && c.sim.wakes_enabled() {
            let incident = c.sim.wake_sample(0, ship.position.xz());
            row(
                89.,
                "Incident wake",
                format!("{:+.0} cm", 100. * incident.height),
            );
        } else {
            let wave = c.sim.ocean.sample(ship.position.xz()).height - water.tide;
            row(89., "Wave elevation", format!("{wave:+.2} m"));
        }
    }
    if let Some(flow) = flow {
        deck_plan(ui, ship, flow, origin + vec2(15., 381.), size.x - 30.);
    }
}

/// Top-down depth map, following the same station order as the load bars.
fn deck_plan(ui: &mut Ink, ship: &vessel::Ship, flow: &vessel::DeckWater, o: Vec2, width: f32) {
    let spec = &ship.spec;
    let end = o.x + width;
    ui.rect(o, vec2(width, 1.), DIM.with_w(0.34));
    ui.body(o + vec2(0., 22.), 15., MINT, "WATER ON DECK");
    let volume = flow.volume();
    let label = if volume < 0.0005 {
        "Dry".to_owned()
    } else if volume < 1. {
        format!("{:.0} L", volume * 1000.)
    } else {
        format!("{volume:.2} m³")
    };
    ui.text(Body, vec2(end, o.y + 22.), RIGHT, 17., IVORY, &label);
    let [nx, nz] = flow.size();
    let mid = o + vec2(0., 66.);
    let scale = width / spec.length;
    let size = flow.cell_size().yx() * scale;
    for (k, c) in flow.cells().iter().enumerate() {
        if c.depth < 0.0005 {
            continue;
        }
        let h = (c.depth / 0.19).sqrt().clamp(0., 1.);
        let color = vec4(0.06, 0.30, 0.57, 0.82)
            .lerp(MINT, h)
            .lerp(IVORY, c.foam * h * 0.61);
        let q = vec2((k / nx) as f32, nx as f32 * 0.5 - 1. - (k % nx) as f32);
        ui.rect(mid + q * size, size + Vec2::splat(0.12), color);
    }
    let rail = |s: f32, side: f32| mid + vec2(s * width, side * spec.deck_half_width(s) * scale);
    for side in [-1., 1.] {
        for i in 0..nz {
            ui.line(
                rail(i as f32 / nz as f32, side),
                rail((i + 1) as f32 / nz as f32, side),
                1.3,
                DIM,
            );
        }
    }
    ui.line(rail(1., -1.), rail(1., 1.), 1.3, DIM);
    for m in &spec.masts {
        let q = mid + vec2((0.5 + m.z / spec.length) * width, 0.);
        ui.disk(q, 3., INK);
        ui.ring(q, 3., 1., GOLD);
    }
    let discharge = |rate: f32| {
        if rate < 1. {
            format!("{:.0} L/s", rate * 1000.)
        } else {
            format!("{rate:.1} m³/s")
        }
    };
    ui.body(
        o + vec2(0., 121.),
        16.,
        DIM,
        &format!("In   {}", discharge(flow.inflow())),
    );
    ui.text(
        Body,
        vec2(end, o.y + 121.),
        RIGHT,
        16.,
        DIM,
        &format!("Out   {}", discharge(flow.outflow())),
    );
}
