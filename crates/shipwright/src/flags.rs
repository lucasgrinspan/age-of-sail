//! The ensign follows the gaff. The pennant is a vane at the masthead.
//! Gravity pulls both down in light air and the trailing edge ripples
//! faster than the hoist, which is fixed to its halyard.

use crate::{Lod, Mesh, paint::*};
use glam::Vec3;
use vessel::{SailKind, Ship};

pub(super) fn build(m: &mut Mesh, ship: &Ship, lod: Lod, time: f64) {
    if lod == Lod::Horizon {
        return;
    }
    let spec = &ship.spec;
    let local = ship.orientation.conjugate();
    let up = local * Vec3::Y;
    let wind = local * ship.apparent_wind.with_y(0.);
    let speed = wind.length();
    let direction = wind.normalize_or(Vec3::Z);
    let cross = up.cross(direction);
    let taut = speed / (speed * speed + 4.6).sqrt();
    // With no air the folds still have some thickness. The cloth hangs
    // vertically in world space even if the mainmast is pitching hard.
    let flow = direction * taut + (Vec3::Z * 0.135 - up * 0.93) * (1. - taut);
    let phase = (time * 6.8 % (20. * std::f64::consts::PI)) as f32;
    let wave = |u: f32, v: f32| {
        let sweep = phase - 9.4 * u + 1.3 * v;
        let ripple = 0.076 * sweep.sin() + 0.018 * (1.9 * sweep + 1.3 * v).sin();
        let lift = 0.045 * (0.7 * phase - 7. * u).sin() - 0.09 * (1. - u);
        let fold = 0.056 * (5. * u - 1.3 * v).sin();
        u * (flow + cross * (taut * ripple + (1. - taut) * fold) + up * (taut * lift))
    };
    let length = spec.length;
    if let Some(mast) = spec
        .masts
        .iter()
        .max_by(|a, b| a.height.total_cmp(&b.height))
    {
        let truck = mast.at(mast.height);
        let n = lod.pick(18, 8, 4, 2);
        let points = |i: i32| {
            let u = i as f32 / n as f32;
            let p = truck + 0.194 * length * wave(u, 0.);
            (p, p - Vec3::Y * (length * (0.021 - 0.018 * u)))
        };
        for i in 0..n {
            let (a, b) = points(i);
            let (d, c) = points(i + 1);
            let paint = if i == 1 || i == 2 && n > 8 {
                CHEVRON
            } else {
                SCARLET
            };
            m.quad(a, b, c, d, paint);
        }
    }

    // As the peak is lowered the halyard takes a larger share of the flag.
    // This keeps the cloth clear of the water even with bare poles.
    let Some((sail, state)) = spec
        .sails
        .iter()
        .zip(&ship.sails)
        .find(|(s, _)| s.kind == SailKind::Gaff)
    else {
        return;
    };
    let [a, b, c, d] = sail.posed_corners(state.angle, state.set);
    let peak = b + (b - a) * 0.060;
    let end = c + (c - d) * 0.046;
    let mast = spec.masts[sail.mast];
    let throat = mast.at((sail.corners[1].y + spec.freeboard).min(mast.height));
    let hoist = peak.lerp(throat, 0.34 * (1. - state.set));
    let size = 0.137 * length;
    let down = (end - hoist).normalize_or(Vec3::NEG_Y);
    let (nx, ny) = lod.pick((12, 6), (6, 4), (4, 2), (1, 1));
    let point = |i: i32, j: i32| {
        let (u, v) = (i as f32 / nx as f32, j as f32 / ny as f32);
        let notch = u * (1. - 0.20 * (1. - 2. * (v - 0.5).abs()));
        hoist + size * (wave(notch, v) + down * (0.564 * v))
    };
    m.line(hoist, end, spec.beam * 0.0028, HEMP);
    for i in 0..nx {
        for j in 0..ny {
            let paint = if i * 3 < nx && j * 2 < ny {
                if lod == Lod::Close && (i == 1 || j == 1) {
                    IVORY
                } else {
                    Paint::flag(0x20384d)
                }
            } else if lod == Lod::Close && i == nx - 3 || lod == Lod::Mid && i == nx - 2 {
                CHEVRON
            } else {
                SCARLET
            };
            m.quad(
                point(i, j),
                point(i, j + 1),
                point(i + 1, j + 1),
                point(i + 1, j),
                paint,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;
    use vessel::{HullClass, ShipSpec};

    #[test]
    fn pennant_tracks_the_world_wind_through_roll_and_yaw() {
        let mut spec = ShipSpec::new(HullClass::Cutter);
        spec.sails.retain(|s| s.kind != SailKind::Gaff);
        let mut ship = Ship::new(spec.into(), Vec3::ZERO, 0.);
        ship.orientation = Quat::from_rotation_y(0.82) * Quat::from_rotation_z(-0.45);
        let mut mesh = Mesh::default();
        let mast = ship.spec.masts[0];
        let truck = mast.at(mast.height);
        for (wind, direction) in [
            (Vec3::ZERO, Vec3::NEG_Y),
            (Vec3::X * 11., Vec3::X),
            (-Vec3::X * 16., Vec3::NEG_X),
        ] {
            ship.apparent_wind = wind;
            mesh.clear();
            build(&mut mesh, &ship, Lod::Close, 0.75);
            let tip = Vec3::from_array(mesh.vertices.last().unwrap().position);
            let axis = ship.orientation * (tip - truck).normalize();
            assert!(axis.dot(direction) > 0.95);
        }
    }
}
