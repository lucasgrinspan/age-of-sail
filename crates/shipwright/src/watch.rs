//! A few scale figures at working stations. Feet stay on the cambered deck
//! while the upper body braces against heel. Arm joints solve toward the
//! rotating helm and the halyards rather than playing a fixed pose.

use crate::{Mesh, deck, hull::Lines, paint::*};
use glam::{Quat, Vec3, vec3};
use vessel::{HullClass, Ship};

const NAVY: Paint = Paint::solid(0x233e55);
const BREECHES: Paint = Paint::solid(0x394454);
const HAIR: Paint = Paint::solid(0x472e25);
const SCARF: Paint = Paint::solid(0xaf3524);
const SKIN: Paint = Paint::solid(0xce875a);

struct Station {
    feet: Vec3,
    dir: Vec3,
    side: f32,
    pin: Vec3,
}

fn halyard(hull: &Lines<'_>, i: usize) -> Station {
    let spec = hull.spec;
    let small = spec.class == HullClass::Cutter;
    let side = if i.is_multiple_of(2) && !small {
        -1.
    } else {
        1.
    };
    let station = 0.5 + spec.masts[i].at(spec.freeboard).z / spec.length;
    let has_boom = spec
        .sails
        .iter()
        .any(|s| s.mast == i && s.kind == vessel::SailKind::Gaff);
    let dir = if small {
        Vec3::Z
    } else if has_boom {
        -Vec3::X * side
    } else {
        Vec3::NEG_Z
    };
    let x = side * (0.1 * spec.beam).clamp(0.58, 0.98);
    let feet = hull.deck(station - dir.z * 1.23 / spec.length, x - dir.x * 0.69);
    let pin = hull.deck(station, x) + Vec3::Y * 0.84;
    Station {
        feet,
        dir,
        side,
        pin,
    }
}

/// A nearby ship's lookout is a few pixels high. Give each station the
/// same colours and posture, but share it with every instance of the hull.
pub(super) fn silhouettes(m: &mut Mesh, hull: &Lines<'_>) {
    let helm = if hull.spec.class == HullClass::Cutter {
        hull.deck(0.868, -0.35)
    } else {
        hull.deck((deck::wheel(hull).z + 0.46) / hull.spec.length + 0.5, 0.)
    };
    for i in 0..=hull.spec.masts.len() {
        let (feet, dir) = if i == 0 {
            (helm, Vec3::NEG_Z)
        } else {
            let worker = halyard(hull, i - 1);
            (worker.feet, worker.dir)
        };
        let coat = shirt(i);
        let belt = feet + Vec3::Y * 0.82;
        let neck = feet + Vec3::Y * 1.38 + dir * 0.11;
        let cap = neck + Vec3::Y * 0.29;
        m.spar(feet, belt, 0.23, 0.16, 4, BREECHES);
        m.spar(belt, neck, 0.21, 0.29, 4, coat);
        m.rod(neck, cap, 0.16, SKIN);
        let hat = if i == 0 { TAR } else { SCARF };
        let radius = if i == 0 { 0.27 } else { 0.17 };
        m.rod(cap - Vec3::Y * 0.11, cap, radius, hat);
        m.disc(cap, Vec3::Y, radius, 5, hat);
        m.line(
            neck - Vec3::Y * 0.13,
            neck + dir * 0.37 - Vec3::Y * 0.25,
            0.15,
            coat,
        );
    }
}

pub(super) fn build(m: &mut Mesh, ship: &Ship, time: f64) {
    let hull = Lines::new(&ship.spec);
    let up = ship.orientation.conjugate() * Vec3::Y;
    let balance = vec3(up.x, 0., up.z).clamp_length_max(0.49);
    let phase = ((time * 1.9) % (std::f64::consts::TAU * 10.)) as f32;
    let sway = Vec3::X * (0.054 * phase.sin());
    let small = ship.spec.class == HullClass::Cutter;
    if small {
        let p = deck::tiller(&hull);
        let arm = Quat::from_rotation_y(ship.rudder) * vec3(0., 0.22, -1.47);
        let handle = p + arm;
        m.rod(p - Vec3::Y * 0.78, p, 0.109, TAR);
        m.spar(p, handle, 0.092, 0.053, 6, OAK);
        m.rod(handle, handle - 0.18 * arm, 0.059, BRASS);
        let feet = hull.deck(0.868, -0.35 + 0.52 * arm.x);
        let hands = [feet + vec3(-0.24, 0.92, -0.29), p + 0.81 * arm];
        figure(m, feet, Vec3::NEG_Z, 0.47 * balance + sway, hands, 0);
    } else {
        let hub = deck::wheel(&hull);
        let grip = wheel(m, hub, -5.6 * ship.rudder);
        let feet = hull.deck((hub.z + 0.46) / ship.spec.length + 0.5, 0.);
        figure(m, feet, Vec3::NEG_Z, 0.48 * balance + sway, grip, 0);
    }
    for (i, mast) in ship.spec.masts.iter().enumerate() {
        let work = ship
            .sails
            .iter()
            .zip(&ship.spec.sails)
            .filter(|(_, sail)| sail.mast == i)
            .map(|(s, _)| (s.target - s.set).abs())
            .fold(0., f32::max);
        let action = (work * 5.).min(1.);
        let Station {
            feet,
            dir,
            side,
            pin,
        } = halyard(&hull, i);
        let t = phase + 1.75 * i as f32;
        let haul = (0.064 + action * 0.27) * (2. * t).sin();
        let hand = feet + dir * 0.39 + Vec3::Y * (1.128 + haul);
        let grip = [hand + Vec3::Y * 0.183, hand - Vec3::Y * 0.119];
        let lean = 0.43 * balance + dir * (0.06 + 0.39 * haul) + Vec3::X * 0.038 * t.sin();
        figure(m, feet, dir, lean, grip, i + 1);
        let upper = mast.at(mast.height * 0.446);
        let block = upper + Vec3::X * side * 0.046 * ship.spec.beam;
        m.rod(upper, block, 0.067, IRON);
        m.spar(block, block - Vec3::Y * 0.21, 0.069, 0.098, 6, WALNUT);
        m.disc(block - Vec3::Y * 0.21, Vec3::NEG_Y, 0.098, 6, BRASS);
        m.line(block, grip[0], 0.021, HEMP);
        m.line(grip[0], grip[1], 0.021, HEMP);
        m.line(grip[1], pin, 0.021, HEMP);
    }
}

fn wheel(m: &mut Mesh, hub: Vec3, angle: f32) -> [Vec3; 2] {
    let at = |a: f32| vec3(a.sin(), a.cos(), 0.);
    let step = std::f32::consts::TAU / 10.;
    for i in 0..10 {
        let theta = angle + i as f32 * step;
        let axis = at(theta);
        let rim = hub + axis * 0.527;
        m.rod(hub, rim, 0.027, WALNUT);
        m.rod(rim, hub + at(theta + step) * 0.527, 0.045, PINE);
        m.spar(rim, hub + axis * 0.679, 0.024, 0.041, 5, WALNUT);
        m.rod(hub + axis * 0.679, hub + axis * 0.712, 0.043, BRASS);
        m.disc(hub + axis * 0.712, axis, 0.043, 5, BRASS);
    }
    m.spar(
        hub - Vec3::Z * 0.061,
        hub + Vec3::Z * 0.062,
        0.136,
        0.136,
        9,
        OAK,
    );
    m.disc(hub + Vec3::Z * 0.063, Vec3::Z, 0.134, 9, BRASS);
    let move_hand = 0.28 * angle.tanh();
    [-1., 1.].map(|s| hub + at(s * 1.12 + move_hand) * 0.527 + Vec3::Z * 0.036)
}

fn shirt(role: usize) -> Paint {
    match role {
        0 => NAVY,
        2 => Paint::solid(0x5d8494),
        _ => WHITE,
    }
}

fn figure(m: &mut Mesh, p: Vec3, facing: Vec3, lean: Vec3, hands: [Vec3; 2], role: usize) {
    let right = facing.cross(Vec3::Y);
    let mate = role == 0;
    let shirt = shirt(role);
    let skin = match role {
        1 => Paint::solid(0x974d35),
        3 => Paint::solid(0xb96a41),
        _ => SKIN,
    };
    let pelvis = p + 0.26 * lean + Vec3::Y * 0.824;
    let shoulders = p + lean + Vec3::Y * 1.34;
    let neck = shoulders + 0.074 * Vec3::Y;
    let hip = pelvis - facing * 0.05;
    let waist = hip.lerp(shoulders, 0.38);
    for (i, sign) in [-1., 1.].into_iter().enumerate() {
        let out = right * sign;
        let ankle = p + 0.213 * out + sign * facing * 0.097 + Vec3::Y * 0.118;
        let knee = ankle.lerp(hip + out * 0.125, 0.47) + facing * 0.098;
        let shoe = ankle + facing * 0.055 - Vec3::Y * 0.068;
        m.slab(shoe, right * 0.074, Vec3::Y * 0.064, facing * 0.142, TAR);
        m.spar(
            ankle - Vec3::Y * 0.053,
            knee + Vec3::Y * 0.044,
            0.074,
            0.094,
            5,
            if mate { TAR } else { BREECHES },
        );
        m.spar(
            knee - Vec3::Y * 0.04,
            hip + out * 0.105,
            0.101,
            0.13,
            5,
            BREECHES,
        );
        let shoulder = shoulders + out * 0.208;
        let hand = hands[i];
        let reach = hand - shoulder;
        let mid = shoulder.lerp(hand, 0.5);
        let pole = (out * 0.71 - Vec3::Y).reject_from_normalized(reach.normalize_or(Vec3::NEG_Z));
        let bend = (0.335_f32.powi(2) - 0.25 * reach.length_squared())
            .max(0.)
            .sqrt();
        let elbow = mid + pole.normalize_or_zero() * bend;
        let seam = if mate {
            shoulder - Vec3::Y * 0.026
        } else {
            shoulder + Vec3::Y * 0.049
        };
        m.spar(seam, elbow.lerp(hand, 0.1), 0.107, 0.084, 5, shirt);
        m.spar(
            elbow.lerp(shoulder, 0.112),
            hand,
            0.084,
            0.051,
            5,
            if mate { shirt } else { skin },
        );
        m.rod(
            hand.lerp(elbow, 0.27),
            hand.lerp(elbow, 0.17),
            0.079,
            if mate { GILT } else { skin },
        );
        let palm = hand + (hand - elbow).normalize_or(Vec3::NEG_Z) * 0.054;
        m.spar(hand.lerp(elbow, 0.15), palm, 0.07, 0.058, 6, skin);
        m.disc(palm, palm - elbow, 0.058, 6, skin);
        if mate {
            let epaulet = shoulder + Vec3::Y * 0.087;
            m.spar(shoulder, epaulet, 0.122, 0.105, 7, BRASS);
            m.disc(epaulet, Vec3::Y, 0.105, 7, GILT);
            // Gold braid, over the shoulder and down the outer fringe.
            m.slab(
                epaulet - out * 0.068,
                right * 0.095,
                Vec3::Y * 0.009,
                facing * 0.056,
                GILT,
            );
            for j in -2..=2 {
                let angle = j as f32 * 0.68;
                let dir = out * angle.cos() + facing * angle.sin();
                m.line(epaulet + dir * 0.103, shoulder + dir * 0.126, 0.014, GILT);
            }
        } else {
            let sleeve = elbow.lerp(shoulder, 0.12);
            m.rod(elbow, sleeve, 0.092, WHITE);
        }
    }
    // The belted waist is narrower than the shoulders and the skirts.
    let jacket = |center: Vec3, width: f32, depth: f32| {
        [
            (1., 0.60),
            (0.61, 1.),
            (-0.61, 1.),
            (-1., 0.60),
            (-1., -0.6),
            (-0.61, -1.),
            (0.61, -1.),
            (1., -0.60),
        ]
        .map(|(x, z)| center + right * width * x + facing * depth * z)
    };
    let hem = jacket(hip - Vec3::Y * 0.109, 0.229, 0.157);
    let lower = jacket(waist - Vec3::Y * 0.039, 0.173, 0.115);
    let belt = jacket(waist + Vec3::Y * 0.047, 0.186, 0.119);
    let upper = jacket(shoulders, 0.224, 0.148);
    let collar = jacket(neck, 0.104, 0.102);
    for (a, b, paint) in [
        (hem, lower, shirt),
        (lower, belt, SCARF),
        (belt, upper, shirt),
        (upper, collar, shirt),
    ] {
        for i in 0..8 {
            let j = (i + 1) % 8;
            m.quad(a[i], a[j], b[j], b[i], paint);
        }
    }
    if mate {
        for side in [-1., 1.] {
            let seam = shoulders + facing * 0.15;
            m.tri(
                seam + side * right * 0.112,
                seam + side * right * 0.029,
                waist + facing * 0.13,
                GILT,
            );
            m.tri(
                waist - facing * 0.122,
                hip - facing * 0.168 + right * side * 0.136,
                hip - facing * 0.19 + right * side * 0.069 - Vec3::Y * 0.219,
                NAVY,
            );
        }
    } else {
        let behind = neck - facing * 0.124;
        m.tri(
            behind - right * 0.124,
            behind + right * 0.124,
            shoulders - facing * 0.157 - Vec3::Y * 0.162,
            SCARF,
        );
    }
    m.rod(
        neck - Vec3::Y * 0.058,
        neck + Vec3::Y * 0.045,
        0.13,
        if mate { WHITE } else { SCARF },
    );
    let jaw = neck + Vec3::Y * 0.024 + facing * 0.031;
    let brow = neck + Vec3::Y * 0.192 + facing * 0.032;
    let chin = jacket(jaw, 0.082, 0.091);
    let cheek = jacket(brow - Vec3::Y * 0.093, 0.117, 0.119);
    let hairline = jacket(brow + Vec3::Y * 0.021, 0.119, 0.119);
    for i in 0..8 {
        let j = (i + 1) % 8;
        m.quad(
            chin[i],
            chin[j],
            cheek[j],
            cheek[i],
            if (4..=6).contains(&i) { HAIR } else { skin },
        );
        m.quad(
            cheek[i],
            cheek[j],
            hairline[j],
            hairline[i],
            if i < 3 { skin } else { HAIR },
        );
    }
    let nape = neck - facing * 0.107 + Vec3::Y * 0.044;
    let hair = brow - facing * 0.093 + Vec3::Y * 0.024;
    m.spar(nape, hair, 0.086, 0.118, 8, HAIR);
    m.disc(nape, nape - hair, 0.086, 8, HAIR);
    if mate {
        let end = shoulders - facing * 0.189 - Vec3::Y * 0.091;
        m.spar(nape - facing * 0.026, end, 0.059, 0.031, 6, HAIR);
        m.disc(end, end - nape, 0.031, 6, HAIR);
        let ribbon = nape - facing * 0.044 - Vec3::Y * 0.037;
        m.rod(ribbon, ribbon + Vec3::Y * 0.025, 0.062, SCARF);
    }
    let nose = brow + facing * 0.118 - Vec3::Y * 0.076;
    let tip = nose + facing * 0.036;
    let bridge = nose + Vec3::Y * 0.063;
    for side in [-1., 1.] {
        let ala = nose + side * right * 0.022;
        m.tri(ala, bridge, tip, skin);
        m.tri(ala, nose, tip, skin.shade(0.8));
        let eye = nose + side * right * 0.046 + Vec3::Y * 0.036;
        m.slab(eye, right * 0.015, Vec3::Y * 0.009, facing * 0.004, TAR);
        let ear = brow + right * side * 0.115 - facing * 0.038 - Vec3::Y * 0.052;
        m.slab(ear, right * 0.014, Vec3::Y * 0.029, facing * 0.021, skin);
    }
    let hat = brow + Vec3::Y * 0.013;
    if mate {
        tricorn(m, hat, facing, right);
    } else {
        m.spar(hat, hat + Vec3::Y * 0.091, 0.158, 0.123, 7, SCARF);
        m.spar(
            hat + Vec3::Y * 0.09,
            hat + Vec3::Y * 0.13 - facing * 0.035,
            0.124,
            0.033,
            7,
            OXIDE,
        );
        m.disc(
            hat + Vec3::Y * 0.13 - facing * 0.035,
            Vec3::Y,
            0.036,
            7,
            OXIDE,
        );
    }
}

/// Turn the felt up toward the crown. The corners dip below the sides,
/// giving the braid an arc in silhouette at the helm.
fn tricorn(m: &mut Mesh, hat: Vec3, facing: Vec3, right: Vec3) {
    let brim = [
        hat + facing * 0.263,
        hat - facing * 0.19 + right * 0.255,
        hat - facing * 0.19 - right * 0.255,
    ];
    let crown = hat + Vec3::Y * 0.148;
    for i in 0..3 {
        let (a, b) = (brim[i], brim[(i + 1) % 3]);
        let at = |t: f32| {
            let curve = 4. * t * (1. - t);
            let arc = a.lerp(b, t);
            let lower = arc.lerp(hat, -0.11 * curve) + Vec3::Y * (0.046 - 0.024 * curve);
            let upper = arc.lerp(hat, 0.135) + Vec3::Y * (0.094 + 0.031 * curve);
            (lower, upper)
        };
        for j in 0..4 {
            let (a, c) = at(j as f32 / 4.);
            let (b, d) = at((j + 1) as f32 / 4.);
            m.quad(a, b, d, c, INK);
            m.tri(hat, a, b, TAR);
            m.tri(c, d, crown, TAR);
            m.rod(c, d, 0.011, GILT);
        }
    }
}
