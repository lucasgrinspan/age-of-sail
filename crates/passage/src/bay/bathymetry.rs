//! Tidal channels and the submerged shelves of Glasswater Bay.
//! Positions are launch-relative metres, east (+X) and south (+Z).
//! The chart is static. Water levels and the direction of the tide are
//! applied by the caller, so the flow solver and renderer see the same bed.
use super::{CENTER, CHANNEL, ISLANDS, WIDTH, ground};
use glam::{Vec2, vec2};

const BEACH: f32 = 5.;
const OFFSHORE: f32 = 22.;

fn ramp(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn bell(t: f32) -> f32 {
    (-t * t).exp()
}

fn smooth_min(a: f32, b: f32, width: f32) -> f32 {
    let h = (width - (a - b).abs()).max(0.);
    a.min(b) - h * h * (0.25 / width)
}

// X in metres as a cubic Hermite spline through each pair of marks.
// Tangents are eastward run per metre north, including the two approaches.
fn channel(north: f32) -> f32 {
    const SPINE: [(Vec2, f32); 8] = [
        (vec2(-35., 285.), 0.31),
        (Vec2::ZERO, 0.04),
        (CHANNEL[0].center, 0.43),
        (CHANNEL[1].center, 0.02),
        (CHANNEL[2].center, -0.59),
        (CHANNEL[3].center, 0.02),
        (CHANNEL[4].center, 0.65),
        (vec2(162., -770.), 0.25),
    ];
    let i = SPINE
        .partition_point(|(p, _)| -p.y < north)
        .clamp(1, SPINE.len() - 1);
    let (a, da) = SPINE[i - 1];
    let (b, db) = SPINE[i];
    let len = a.y - b.y;
    // Continue the end bends into the outer apron without a break in slope.
    let u = (north + a.y) / len;
    let v = 1. - u;
    a.x + (b.x - a.x) * u * u * (1. + 2. * v) + u * v * len * (da * v - db * u)
}

// Offset the large-scale shelves from the island axes, then round off the
// joins between facing banks. Only the beach follows every coastal notch.
fn shelf(p: Vec2) -> (f32, f32) {
    let q = p + vec2(
        14. * (p.y * 0.021 + p.x * 0.007).sin() + 5. * (p.x * 0.027 - p.y * 0.042).sin(),
        16. * (p.x * 0.019 - p.y * 0.012).cos() + 4. * (p.x * 0.039 + p.y * 0.033).sin(),
    );
    let mut d = WIDTH;
    for island in &ISLANDS {
        let r = ((q - island.center) / island.axes).length();
        let offshore = (r - 0.97) * island.axes.min_element();
        d = smooth_min(d, offshore, 76.);
    }
    let shoulder = ramp(-54., 300., d);
    let mut fraction = shoulder * shoulder.sqrt();
    // A tongue of sand projects SE from the headland into the first
    // bend. A lower bank steers the side entrance around the opposite arm.
    let spit =
        ramp(-167., -104., q.x) * ramp(52., 11., q.x) * bell((q.y + 145. - 0.56 * q.x) / 39.);
    let bar = ramp(66., 121., q.x) * ramp(255., 164., q.x) * bell((q.y + 58. + 0.64 * q.x) / 43.);
    fraction *= 1. - 0.98 * spit - 0.71 * bar;
    // The sheltered anchorage collects sediment between its two entrances.
    let inner = ramp(-198., 32., p.y) * ramp(235., -6., p.y) * ramp(235., 22., q.x.abs());
    fraction *= 1. - 0.84 * inner;
    // Long ridges and smaller ripples in the sand.
    let sand = 0.26 * (0.079 * q.x - 0.031 * q.y).sin()
        + 0.17 * (0.147 * q.y + 0.047 * q.x + 2.2 * (0.041 * q.x).cos()).sin();
    (5.55 + (OFFSHORE - 5.55) * fraction, sand)
}

// Scoured channel with gently rounded banks even where it crosses a
// deeper sounding. Positive part with a short cubic transition.
fn cut(bed: f32, sounding: f32, weight: f32) -> f32 {
    let delta = (sounding - bed).max(0.);
    let drop = if delta < 2. {
        delta * delta * (1. - 0.25 * delta)
    } else {
        delta
    };
    bed + drop * weight
}

/// Signed depth from chart datum. Above-water terrain is negative. Add
/// tide height to this value for the local water column.
pub fn depth(p: Vec2) -> f32 {
    let beach = -ground(p);
    if beach <= BEACH {
        return beach;
    }
    // Round the outer end of the charted beach profile into deep water.
    let t = ((beach - 12.) / 10.).max(0.);
    let shore = beach + t * t * (OFFSHORE - beach);
    let span = (p - CENTER).abs();
    let edge = 0.5 * WIDTH;
    let weight = ramp(edge, edge - 175., span.x) * ramp(edge, edge - 175., span.y);
    if weight == 0. {
        return shore;
    }
    // The fairway narrows at the second gate and fans out at the mouth.
    let s = -p.y;
    let (bank, sand) = shelf(p);
    let axis = channel(s);
    let width =
        63. - 30. * bell((s - 160.) / 81.) + 48. * ramp(305., 675., s) + 42. * ramp(0., -240., s);
    let sounding =
        6.82 + 9.18 * ramp(-2., 190., s) + 6. * ramp(183., 635., s) + 14.8 * ramp(0., -290., s);
    let fairway = cut(bank, sounding, bell((p.x - axis) / width));
    // The side entrance drains across a saddle into the outside of the
    // first bend. Both approaches broaden and deepen towards open water.
    let arm = 122. - 67. * ramp(29., 199., p.x) + 60. * ramp(200., 480., p.x);
    let extent = 27. + 63. * ramp(70., 412., p.x);
    let branch = bell((s - arm) / extent) * ramp(24., 84., p.x);
    let bed = cut(fairway, 10.8 + 11.2 * ramp(120., 485., p.x), branch);
    let bed = bed + sand * ramp(17., 7., bed);
    let bed = OFFSHORE + (bed - OFFSHORE) * weight;
    if bed >= OFFSHORE {
        return shore;
    }
    // The blend radius fits strictly between the 5 m grounding contour
    // and the 22 m background. Both join the shelf tangentially.
    let radius = (bed - BEACH) * (OFFSHORE - bed) / (OFFSHORE - BEACH);
    smooth_min(shore, bed, radius)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shoreline_keeps_the_grounding_profile() {
        for island in ISLANDS {
            for i in 0..128 {
                let angle = i as f32 * std::f32::consts::TAU / 128.;
                let edge = island.along(angle, 1.);
                let step = island.axes * Vec2::from_angle(angle) / island.axes.min_element();
                for metres in [-3., 0., 3., 7.] {
                    let p = edge + step * metres;
                    assert_eq!(depth(p), -ground(p), "coast at {p:?}");
                }
            }
        }
    }

    #[test]
    fn clear_anchorage_and_continuous_passage_through_the_marks() {
        for z in -50..=50 {
            for x in -50..=50 {
                let p = vec2(x as f32, z as f32);
                if p.length_squared() <= 50. * 50. {
                    assert!((5.0..=9.0).contains(&depth(p)), "anchorage at {p:?}");
                }
            }
        }
        for gate in CHANNEL {
            let [left, right] = gate.marks();
            for i in 0..=128 {
                let p = left.lerp(right, i as f32 / 128.);
                assert!(depth(p) >= 7., "gate at {p:?}");
            }
        }
        for pair in CHANNEL.windows(2) {
            let [l0, r0] = pair[0].marks();
            let [l1, r1] = pair[1].marks();
            for i in 0..=128 {
                let t = i as f32 / 128.;
                let left = l0.lerp(l1, t);
                let right = r0.lerp(r1, t);
                for j in 0..=8 {
                    let p = left.lerp(right, j as f32 / 8.);
                    assert!(depth(p) >= 7., "approach at {p:?}");
                }
            }
        }
        let bend = CHANNEL[1].center;
        assert!(depth(bend) > depth(bend - 65. * Vec2::X) + 7.);
        assert!(depth(vec2(190., -72.)) > 10.);
    }

    #[test]
    fn open_bed_is_smooth_and_fades_into_the_background() {
        let edge = WIDTH * 0.5;
        for z in -80_i32..=80 {
            for x in -80_i32..=80 {
                let p = CENTER + vec2(x as f32, z as f32) * (edge / 80.);
                let h = depth(p);
                assert!(h.is_finite() && h <= OFFSHORE);
                if -ground(p) < OFFSHORE {
                    continue;
                }
                assert!(h >= 4.8);
                if x.abs() == 80 || z.abs() == 80 {
                    assert_eq!(h, OFFSHORE);
                }
                // Check neighbouring texels away from the steep beach itself.
                for axis in [Vec2::X, Vec2::Y] {
                    let delta = axis * (WIDTH / 2048.);
                    if -ground(p - delta) < OFFSHORE || -ground(p + delta) < OFFSHORE {
                        continue;
                    }
                    let a = depth(p - delta);
                    let b = depth(p + delta);
                    assert!((a - b).abs() < 0.5, "slope at {p:?}");
                    assert!((a + b - 2. * h).abs() < 0.03, "crease at {p:?}");
                }
            }
        }
    }
}
