use glam::{Quat, Vec2, Vec3};
use shipwright::{FleetPaint, Lod, Mesh, Vertex, forecastle, hull, quarterdeck, rig};
use std::mem::{offset_of, size_of};
use vessel::{HullClass, SailKind, Ship, ShipSpec};

const LEVELS: [Lod; 4] = [Lod::Close, Lod::Mid, Lod::Far, Lod::Horizon];

#[test]
fn vertex_layout_matches_the_gpu_stream() {
    assert_eq!(size_of::<Vertex>(), 48);
    assert_eq!(offset_of!(Vertex, position), 0);
    assert_eq!(offset_of!(Vertex, normal), 12);
    assert_eq!(offset_of!(Vertex, color), 24);
    assert_eq!(offset_of!(Vertex, material), 36);
    assert_eq!(offset_of!(Vertex, uv), 40);
    assert_eq!(size_of::<FleetPaint>(), 16);
}

#[test]
fn the_flagship_keeps_its_paint_and_consorts_keep_theirs_when_reordered() {
    let palette = |id| bytemuck::cast::<_, [u8; 16]>(FleetPaint::for_ship(id));
    assert_eq!(palette(0), [0; 16]);
    let fleet: Vec<_> = (1..512).map(palette).collect();
    let mut schemes = std::collections::HashSet::new();
    let mut linen = std::collections::HashSet::new();
    for id in (1..512).rev() {
        let p = palette(id);
        assert_eq!(p, fleet[id - 1]);
        assert_eq!(p[15], 255);
        schemes.insert([p[0], p[1], p[2]]);
        linen.insert([p[3], p[7], p[11]]);
    }
    assert_eq!(schemes.len(), 8);
    assert_eq!(linen.len(), 4);
}

fn triangles(mesh: &Mesh) -> impl Iterator<Item = [Vec3; 3]> + '_ {
    let (faces, _) = mesh.indices.as_chunks::<3>();
    faces
        .iter()
        .map(|face| face.map(|i| Vec3::from_array(mesh.vertices[i as usize].position)))
}

fn validate(mesh: &Mesh) {
    assert_eq!(mesh.indices.len() % 3, 0);
    for v in &mesh.vertices {
        assert!(Vec3::from_array(v.position).is_finite());
        assert!(Vec3::from_array(v.normal).is_normalized());
        assert!(v.color.iter().all(|x| x.is_finite() && *x >= 0.));
        assert!((0.0..=14.0).contains(&v.material) && v.material != 8. && v.material.fract() == 0.);
        assert!(v.uv.iter().all(|x| x.is_finite()));
        if v.material == 1. {
            assert!(v.uv.iter().all(|x| (0.0..=1.0).contains(x)));
        }
    }
    for [a, b, c] in triangles(mesh) {
        assert!(
            (b - a).cross(c - a).length_squared() > 1e-20,
            "Degenerate triangle at {a}, {b}, {c}"
        );
    }
}

#[test]
fn every_lod_is_well_formed_and_stays_within_its_triangle_budget() {
    let mut moving = Mesh::default();
    for class in HullClass::ALL {
        let mut ship = Ship::new(ShipSpec::new(class).into(), Vec3::ZERO, 0.);
        let mut previous = usize::MAX;
        for (lod, ceiling) in LEVELS.into_iter().zip([45_000, 6_500, 850, 160]) {
            let still = hull(&ship.spec, lod);
            assert!(!still.indices.is_empty());
            validate(&still);
            assert!(still.vertices.iter().any(|v| v.material == 9.));
            assert!(still.vertices.iter().any(|v| v.material == 10.));
            if lod <= Lod::Mid {
                assert!(still.vertices.iter().any(|v| v.material == 11.));
            }
            let mut largest = 0;
            for (fraction, wind) in [
                (0., Vec2::ZERO),
                (0.004, Vec2::X),
                (0.86, Vec2::new(13., 9.)),
                (1., Vec2::new(-9., -2.)),
            ] {
                ship.prepare(wind);
                for s in &mut ship.sails {
                    s.set = fraction;
                }
                ship.orientation = Quat::from_rotation_z(0.46);
                ship.rudder = ship.spec.handling.helm_limit;
                rig(&mut moving, &ship, lod, 1.0e8);
                validate(&moving);
                let has = |tag| moving.vertices.iter().any(|v| v.material == tag);
                assert_eq!(has(1.), fraction > 0.);
                assert_eq!(has(12.), lod != Lod::Horizon);
                assert_eq!(has(13.), lod != Lod::Horizon && fraction < 1.);
                assert_eq!(has(14.), lod != Lod::Horizon);
                let count = (still.indices.len() + moving.indices.len()) / 3;
                assert!(count <= ceiling, "{class:?} {lod:?} {count}");
                largest = largest.max(count);
            }
            assert!(largest < previous);
            previous = largest;
        }
    }
}

#[test]
fn refits_and_individual_orders_change_the_silhouette() {
    let mut mesh = Mesh::default();
    for class in HullClass::ALL {
        for max_tier in [0, 1, 2] {
            let mut spec = ShipSpec::new(class);
            spec.sails.retain(|s| s.tier <= max_tier);
            let mut ship = Ship::new(spec.into(), Vec3::ZERO, 0.);
            ship.prepare(Vec2::new(10., -5.));
            validate(&hull(&ship.spec, Lod::Close));
            rig(&mut mesh, &ship, Lod::Close, 0.);
            validate(&mesh);
            for i in 0..ship.sails.len() {
                for (j, s) in ship.sails.iter_mut().enumerate() {
                    s.set = if i == j { 0.6 } else { 0. };
                }
                rig(&mut mesh, &ship, Lod::Horizon, 0.);
                let panel = &ship.spec.sails[i];
                let n = if panel.kind == SailKind::Jib { 1 } else { 2 };
                assert_eq!(mesh.indices.len(), 3 * n);
                let corners = panel.posed_corners(ship.sails[i].angle, 0.6);
                for p in corners {
                    assert!(
                        mesh.vertices
                            .iter()
                            .any(|v| p.abs_diff_eq(v.position.into(), 1e-5))
                    );
                }
            }
        }
    }
}

#[test]
fn reposing_is_repeatable_and_reuses_storage() {
    let mut ship = Ship::new(ShipSpec::new(HullClass::Brig).into(), Vec3::ZERO, 0.);
    ship.prepare(Vec2::new(8., 4.));
    let mut mesh = Mesh::default();
    rig(&mut mesh, &ship, Lod::Close, 1.);
    let reference = mesh.clone();
    let storage = (mesh.indices.as_ptr(), mesh.vertices.as_ptr());
    rig(&mut mesh, &ship, Lod::Far, 5.);
    rig(&mut mesh, &ship, Lod::Close, 1.);
    assert_eq!(storage, (mesh.indices.as_ptr(), mesh.vertices.as_ptr()));
    assert_eq!(mesh.indices, reference.indices);
    let matches = |m: &Mesh| {
        bytemuck::cast_slice::<_, u8>(&m.vertices)
            == bytemuck::cast_slice::<_, u8>(&reference.vertices)
    };
    assert!(matches(&mesh));
    rig(&mut mesh, &ship, Lod::Close, 1.25);
    assert!(!matches(&mesh));
}

// Check the whole triangle, not just its vertices. A single sheet can span
// the deck and pass through the eye while its ends are several metres away.
fn clear(mesh: &Mesh, eye: Vec3) {
    let radius = 0.20;
    for [a, b, c] in triangles(mesh) {
        if a.min(b).min(c).cmpgt(eye + Vec3::splat(radius)).any()
            || a.max(b).max(c).cmplt(eye - Vec3::splat(radius)).any()
        {
            continue;
        }
        let edges = [(a, b), (b, c), (c, a)];
        let normal = (b - a).cross(c - a).normalize();
        let inside = edges
            .iter()
            .all(|&(p, q)| normal.dot((q - p).cross(eye - p)) >= 0.);
        let distance = if inside {
            normal.dot(eye - a).abs()
        } else {
            edges
                .into_iter()
                .map(|(p, q)| {
                    let t = (eye - p).dot(q - p) / (q - p).length_squared();
                    eye.distance(p.lerp(q, t.clamp(0., 1.)))
                })
                .fold(f32::MAX, f32::min)
        };
        assert!(
            distance >= radius,
            "Camera at {eye} intersects {a}, {b}, {c}"
        );
    }
}

#[test]
fn deck_cameras_clear_the_sweep_of_the_boom_and_sheets() {
    let mut moving = Mesh::default();
    for class in HullClass::ALL {
        let mut ship = Ship::new(ShipSpec::new(class).into(), Vec3::ZERO, 0.);
        let still = hull(&ship.spec, Lod::Close);
        let eyes = [quarterdeck(&ship.spec), forecastle(&ship.spec)];
        for eye in eyes {
            clear(&still, eye);
        }
        for bearing in (-180..180).step_by(12) {
            let (x, z) = (bearing as f32).to_radians().sin_cos();
            ship.prepare(Vec2::new(x, z) * 12.);
            for set in [0., 0.5, 1.] {
                for state in &mut ship.sails {
                    state.set = set;
                }
                rig(&mut moving, &ship, Lod::Close, 0.75);
                for eye in eyes {
                    clear(&moving, eye);
                }
            }
        }
    }
}

#[test]
fn deck_edges_and_port_sills_match_the_water_grid() {
    for class in HullClass::ALL {
        let spec = ShipSpec::new(class);
        let ports = spec.gunports();
        for lod in [Lod::Close, Lod::Mid] {
            let mesh = hull(&spec, lod);
            let has_vertex = |p: Vec3| {
                mesh.vertices
                    .iter()
                    .any(|v| p.abs_diff_eq(v.position.into(), 5e-6))
            };
            for center in ports.centers() {
                let sill = Vec3::Y * spec.bulwark_height(center);
                for s in [center - ports.half_width, center + ports.half_width] {
                    let w = spec.deck_half_width(s);
                    assert!(has_vertex(spec.deck_point(s, 0.)));
                    for x in [-w, w] {
                        let edge = spec.deck_point(s, x);
                        assert!(has_vertex(edge));
                        assert!(has_vertex(edge + sill));
                    }
                }
            }
        }
    }
}

#[test]
fn water_contacts_land_on_the_lofted_skin() {
    for class in HullClass::ALL {
        let spec = ShipSpec::new(class);
        let mesh = hull(&spec, Lod::Close);
        let shell = shipwright::Shell::new(&spec);
        let faces: Vec<_> = triangles(&mesh)
            .filter(|face| face.iter().all(|v| v.x > 0. && v.y < 0.2))
            .collect();
        for i in 0..=49 {
            for h in [-0.98, -0.71, -0.52, -0.19, -0.2 / 3., 0.] {
                let station = i as f32 / 49.;
                let p = shell.starboard(station, h);
                let hit = faces.iter().any(|&[a, b, c]| {
                    let n = (b - a).cross(c - a);
                    if n.dot(p - a).abs() > 1e-4 * n.length() {
                        return false;
                    }
                    [(a, b), (b, c), (c, a)]
                        .iter()
                        .all(|&(a, b)| (b - a).cross(p - a).dot(n) >= -1e-4 * n.length_squared())
                });
                assert!(hit, "{class:?} at {station:.4}, {h:.4}: {p:?}");
            }
        }
    }
}

#[test]
fn cloth_grids_remain_aligned_when_the_first_sail_is_furled() {
    let mut mesh = Mesh::default();
    for class in HullClass::ALL {
        let mut ship = Ship::new(ShipSpec::new(class).into(), Vec3::ZERO, 0.);
        ship.set_canvas(1.);
        ship.set_sail(0, 0.);
        ship.prepare(Vec2::new(4., -9.));
        for lod in [Lod::Close, Lod::Far, Lod::Mid, Lod::Horizon, Lod::Close] {
            rig(&mut mesh, &ship, lod, 2.25);
            assert!(mesh.canvas_mut(0).is_none());
            assert!(mesh.canvas_mut(ship.sails.len()).is_none());
            for i in 1..ship.sails.len() {
                if lod != Lod::Close {
                    assert!(mesh.canvas_mut(i).is_none());
                    continue;
                }
                let (grid, [width, height]) = mesh.canvas_mut(i).unwrap();
                assert!(width >= 9 && height >= 7);
                assert_eq!(grid.len(), width * height);
                let spec = &ship.spec.sails[i];
                let corners = spec.posed_corners(ship.sails[i].angle, ship.sails[i].set);
                for (index, corner) in [0, width - 1, grid.len() - 1, grid.len() - width]
                    .into_iter()
                    .zip(corners)
                {
                    assert!(Vec3::from(grid[index].position).distance(corner) < 0.001);
                }
                for (k, v) in grid.iter().enumerate() {
                    let u = (k % width) as f32 / (width - 1) as f32;
                    let w = (k / width) as f32 / (height - 1) as f32;
                    assert_eq!(v.uv, [u, w]);
                    assert_eq!(v.material, 1.);
                }
            }
        }
    }
}
