//! Resolve the moving waterline across the posed cloth. A fan about the
//! middle detects a crest passing through a sail even with dry corners.
use super::*;

/// Half-width of the contact layer, smoothing folds and parallel entry.
const SKIN: f32 = 0.095;

#[derive(Clone, Copy, Default)]
struct Point {
    position: Vec3,
    relative: Vec3,
    depth: f32,
}

impl Point {
    fn at_depth(self, to: Self, depth: f32) -> Self {
        let t = (depth - self.depth) / (to.depth - self.depth);
        Self {
            position: self.position.lerp(to.position, t),
            relative: self.relative.lerp(to.relative, t),
            depth,
        }
    }
}

fn clip(input: &[Point], result: &mut [Point], level: f32, below: bool) -> usize {
    let Some(&last) = input.last() else {
        return 0;
    };
    let mut start = last;
    let mut count = 0;
    for &end in input {
        let inside = (end.depth >= level) == below;
        if inside != ((start.depth >= level) == below) {
            result[count] = start.at_depth(end, level);
            count += 1;
        }
        if inside {
            result[count] = end;
            count += 1;
        }
        start = end;
    }
    count
}

/// Exact first moments of covered area and linearly interpolated relative
/// velocity under the contact ramp. At full immersion the centroid is the
/// mean of the three vertices. The moments also give the dry centre.
#[derive(Default)]
struct Integral {
    area: f32,
    first: Vec3,
    speed: Vec3,
}

fn area(a: Point, b: Point, c: Point) -> f32 {
    0.5 * (b.position - a.position)
        .cross(c.position - a.position)
        .length()
}

impl Integral {
    fn polygon(&mut self, points: &[Point], ramp: bool) {
        for i in 2..points.len() {
            let (a, b, c) = (points[0], points[i - 1], points[i]);
            let w = if ramp {
                (Vec3::new(a.depth, b.depth, c.depth) * (0.5 / SKIN) + Vec3::splat(0.5))
                    .clamp(Vec3::ZERO, Vec3::ONE)
            } else {
                Vec3::ONE
            };
            let sum = w.element_sum();
            let part = area(a, b, c) / 12.;
            // Integral of two barycentric coordinates is area/6 on the
            // diagonal and area/12 for distinct coordinates.
            let moment = (w + Vec3::splat(sum)) * part;
            self.area += part * (4. * sum);
            self.first += a.position * moment.x + b.position * moment.y + c.position * moment.z;
            self.speed += a.relative * moment.x + b.relative * moment.y + c.relative * moment.z;
        }
    }
}

fn immersed(face: [Point; 3]) -> Integral {
    let mut wet = Integral::default();
    if face.iter().all(|p| p.depth <= -SKIN) {
        return wet;
    }
    if face.iter().all(|p| p.depth >= SKIN) {
        wet.polygon(&face, false);
        return wet;
    }
    // A triangle cut by two parallel boundaries gains at most two points.
    let mut first = [Point::default(); 4];
    let mut second = [Point::default(); 5];
    let n = clip(&face, &mut first, SKIN, true);
    wet.polygon(&first[..n], false);
    let n = clip(&face, &mut first, SKIN, false);
    let n = clip(&first[..n], &mut second, -SKIN, true);
    wet.polygon(&second[..n], true);
    wet
}

fn resistance(normal: Vec3, relative: Vec3, area: f32) -> Mat3 {
    let face = dyad(normal);
    let vn = normal.dot(relative);
    let tangential = relative - normal * vn;
    // Flexible cloth streams with the flow as the pressure rises. This
    // reduces projected area, leaving a weaker shear drag in the plane.
    let exposed = (1. + (vn / 1.45).powi(2)).cbrt().recip();
    let broadside = 1.05 * exposed * vn.abs();
    let skin = 0.007 * tangential.length();
    (face * broadside + (Mat3::IDENTITY - face) * skin) * (0.5 * SEA_DENSITY * area)
}

impl Ship {
    pub(super) fn wet_canvas(
        &mut self,
        weight: f32,
        water: &mut dyn FnMut(Vec2) -> WaterSample,
    ) -> Drag {
        let mut drag = Drag::ZERO;
        let inv = self.orientation.conjugate();
        for ((panel, state), spec) in self.rig.iter_mut().zip(&self.sails).zip(&self.spec.sails) {
            if state.set < 0.001 {
                continue;
            }
            let mut sample = |position: Vec3| {
                let arm = self.orientation * position;
                let p = self.position + arm;
                let wave = water(p.xz());
                Point {
                    position,
                    relative: inv
                        * (self.velocity + self.angular_velocity.cross(arm) - wave.velocity),
                    depth: (wave.height - p.y) * wave.normal.y,
                }
            };
            let corners = spec.posed_corners(state.angle, state.set);
            let mid = sample(corners.iter().sum::<Vec3>() * 0.25);
            let corners = corners.map(sample);
            let mut total = 0.;
            let mut first = Vec3::ZERO;
            let mut wet = 0.;
            let mut wetted = Vec3::ZERO;
            for i in 0..4 {
                let (a, b) = (corners[i], corners[(i + 1) % 4]);
                let full = area(a, b, mid);
                if full < 1e-6 {
                    continue;
                }
                total += full;
                first += (a.position + b.position + mid.position) * (full / 3.);
                let part = immersed([a, b, mid]);
                if part.area < 1e-6 {
                    continue;
                }
                wet += part.area;
                wetted += part.first;
                let center = part.first / part.area;
                let relative = part.speed / part.area;
                let normal =
                    (b.position - a.position).cross(mid.position - a.position) / (2. * full);
                let r = resistance(normal, relative, part.area * weight);
                drag.add(center - self.inertia.center, relative, r);
            }
            if wet > 0. && total > 1e-6 {
                panel.exposure = (1. - weight * wet / total).clamp(0., 1.);
                // Move air pressure toward the part still above the sea.
                // Fade out the correction on the last sliver of air.
                panel.center += (first * (wet / total) - wetted)
                    * (weight / (total * panel.exposure.max(0.04)));
            }
        }
        drag
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plane_and_its_complement_recover_area_and_motion() {
        let vertices = [
            Vec3::new(1., -1., 0.3),
            Vec3::new(-0.5, 2., 1.),
            Vec3::new(1., -2., 4.),
        ];
        let velocity = |p: Vec3| Vec3::new(2., 3., -1.) + Vec3::new(0.12, 1., -0.53).cross(p);
        let total = 0.5
            * (vertices[1] - vertices[0])
                .cross(vertices[2] - vertices[0])
                .length();
        let center = vertices.into_iter().sum::<Vec3>() / 3.;
        for z in [-2., -SKIN, 0., SKIN, 1.] {
            for x in -80..=80 {
                let depth = [z, x as f32 * 0.02, -z];
                let wet = |sign: f32| {
                    immersed(std::array::from_fn(|i| Point {
                        position: vertices[i],
                        relative: velocity(vertices[i]),
                        depth: depth[i] * sign,
                    }))
                };
                let (a, b) = (wet(1.), wet(-1.));
                assert!(((a.area + b.area) / total - 1.).abs() < 1e-5);
                assert!(((a.first + b.first) / total).distance(center) < 1e-5);
                assert!(((a.speed + b.speed) / total).distance(velocity(center)) < 1e-5);
                if z == 0. && x == 0 {
                    assert!((a.area / total - 0.5).abs() < 1e-6);
                }
            }
        }
    }
}
