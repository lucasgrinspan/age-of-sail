# Vessel

The headless solver owns a single ship's rigid body, crew actuators and rig. Give every ship in the patch the same time and water sampler. Share blueprints through `Arc<ShipSpec>`. No render, window, audio or network dependency enters a simulation tick.

## Taking the helm

All linear units are metres, kilograms and seconds. Angles are radians. X points east, Y up and Z south. A horizontal `Vec2` contains X and Z. Wind and current point **towards** their destination. A ship at heading zero faces north, down −Z. Positive heading turns starboard, positive roll puts the starboard rail down, and positive pitch lifts the bow.

```rust
use glam::{Vec2, Vec3};
use std::sync::Arc;
use vessel::{HullClass, Ship, ShipSpec, WaterSample};

let brig = ShipSpec::new(HullClass::Brig)
    .with_load(18_000., Vec3::new(0., -2.8, 0.));
let mut ship = Ship::new(Arc::new(brig), Vec3::ZERO, 0.);
let wind = Vec2::new(10., -2.);
ship.set_canvas(0.85);
ship.prepare(wind);

for _ in 0..600 {
    ship.orders.helm = ship.steer_to(0.3);
    ship.step(1. / 60., wind, |_| WaterSample::default());
}
```

- Set up the blueprint before launch. Each point load changes the common centre of gravity, inertia tensor and draft. The shared sail corners drive both the centres of effort and the procedural rig.
- Call `prepare` at spawn to start with sheets hauled and canvas filled. During play, `set_canvas` selects a fraction of total cloth area by tier. The crew slews the wheel and spars and raises or reefs the sails over time.
- Use `set_sail(i, fraction)` and `trim(i, Some(angle))` for independent orders. A positive trim brings a square yard's starboard arm forwards or moves a gaff or jib clew to starboard. `trim(i, None)` gives the crew one sail back. `auto_trim()` gives them the whole rig.
- `orders.helm` spans −1 to +1. `orders.direct` shortens the response time and defaults on for the cutter. `steer_to` suggests a wheel setting each tick. Its authority disappears at rest. Backing a headsail can still move the bow.
- `speed()` measures forward travel over ground. `log_speed()` subtracts local water motion. `sail_status(i)` distinguishes furled, luffing, drawing and aback using the actual sail state.
- Supply a `WaterSample` at each requested world position with elevation, unit upward surface normal and full material velocity, including tide and wave orbits. Advance at a fixed 60 Hz. `step` uses 14 waterplane probes and `step_coarse` uses six. Both integrate all six degrees of freedom and sample the rig separately during a knockdown. The solver reinitializes its pressure history when the waterplane probe count changes.
- `trace_forces(true)` records hull pressures, rudder and the overall force and moment without adding water queries. `trace().unwrap().waterplane()` always contains the hull probes after a step. Wet mast and cloth reactions contribute to `net` and `moment`. The `canvas_water` and `canvas_water_moment` fields isolate the cloth's water force and moment about the loaded centre of gravity, in world coordinates. `sail_load(i)` reports the aerodynamic force on canvas still clear of the water.
- Clone the ship and replay identical ticks for prediction in the same build. Keep the sampled weather, step size and probe schedule identical. Cross-architecture bitwise lockstep has not been established.

## Wind across the rig

For spatial gusts or shelter by another hull, sample the wind at each `ship.sail_center(i)` before the tick. Fill a reusable slice with `offsets[i] = wind_at_sail - wind_at_midships`. Both readings are world XZ velocities in m/s referenced to 10 m. Use `ship.prepare_with_wind(wind_at_midships, &offsets)` at launch. Pass the same form of input to `ship.step_with_wind(dt, wind_at_midships, &offsets, water)` or `step_with_wind_coarse`. The solver applies wind shear and vessel motion once. Each sail's local breeze guides its automatic trim, pressure and upstream blanketing. Hull windage and `apparent_wind` use the midship reading. Missing entries and empty slices give zero disturbance.

## Green water on deck

Call `ship.set_deck_water(true)` on a ship that needs the extra detail. Both hull solvers support it. The grid is allocated once and persists through changes of probe count. Disabling it discards the water and frees the grid. When enabled, every step also samples the rail. A dry deck skips the fluid solve and leaves the body forces unchanged. Keep it off for distant fleet traffic to avoid those extra samples.

The grid from `ship.deck_water()` follows the same sheer, camber, gunport sills, masts and fittings as the ship mesh. For `[nx, nz] = grid.size()`, cell `j * nx + i` is centred at `(i + 0.5 - nx/2, j + 0.5 - nz/2) * grid.cell_size()` in local XZ. Add its depth to `grid.bed(index)` for the local surface height. A missing bed indicates open sea. Dry and exterior cells have zero depth, velocity and foam. The grid spans 14 × 52 cells on a cutter, 28 × 96 on a brig and 40 × 146 on a frigate.

`grid.volume()` reports m³ aboard. The tick averages `inflow()` and `outflow()` are in m³/s. `edges()` reports individual active sections of rail with stable IDs, positions, widths, outward normals and local flow velocities. For a visible sheet spilling back over the rail, use `edge.outflow - edge.scupper`. The remainder drains through low freeing ports. The grid's total outflow also includes detached spray and the last submillimetre film.

The finite-volume solver uses an HLL flux with [hydrostatic reconstruction by Audusse et al.](https://publications.imp.fu-berlin.de/478/1/file_2004_siam.pdf) so a still pool stays level across steps and dry islands. It substeps according to local flow and gravity-wave speeds. Gravity, translational acceleration, angular acceleration, centrifugal and Coriolis terms act in ship coordinates. The carried mass couples implicitly to heave, pitch and roll. Wall and obstacle pressures, landing impulses, plank shear and moving water weight feed back into the ship's force and moment.

When the deck falls away under a crest, apparent weight can vanish while opposing streams still collide. The solver estimates their upward velocity from horizontal convergence. The integral of its square provides a lower bound on the lateral pressure flux in a rising bore. This is a game approximation for the missing vertical motion of a depth-averaged layer. The normal load still falls to zero on loss of contact.

The rail boundary draws on [Belenky et al. on nonlinear roll with water on deck](https://shipstab.org/files/Proceedings/STAB/STAB2003/Papers/Paper%2004.pdf). Wave height and relative entry speed determine whether run-up clears the local sill. Flow can reverse under pressure from the pool inside. Jet contraction, splash separation, aeration, surface roughness and drain area use game coefficients. The grid represents water carried above the planks. It omits below-deck compartments, leakage damage and the trajectories of airborne droplets.

## Response and limits

Each sail sees wind shear, hull translation, rotation at its centre of effort and blanketing by upstream canvas. Incidence determines a continuous blend of attached lift and separated pressure. Cloth takes time to fill after a gybe. The crew adjusts sheets and yards within the rig's limits, including clearance for a gaff below a braced course. A tack can lose way in light air. Easing the wheel or wearing around the stern gives a different path.

The hull integrates buoyancy and local crossflow over paired strips. An estimate of the water's vertical acceleration unloads the hull over steep crests. The forces also include heave damping, slamming, slope pressure, keel lift, stern flow at the rudder, skin friction and a steep wave-making drag curve. A quadratic roll moment dissipates energy as the immersed bilges shed eddies. Its strength falls with the wetted area and reaches zero in free flight. Moments are integrated about the loaded centre of gravity using a quaternion attitude and the full body inertia tensor.

### Knockdown

A mast can meet a crest while the hull is airborne. From 52° through 68° of tilt, water forces on the rig fade in. The [immersion solver](src/immersion.rs) queries four segments on each tapered mast. Submerged spars displace water and experience crossflow drag. Each set sail contributes four corners and a central wave probe. The [cloth solver](src/immersion/cloth.rs) splits the panel into four triangles and clips them against the local surface. Wet area, first moment and relative velocity set the water force and its lever arm. Aerodynamic pressure and blanketing fall with the fraction immersed. The remaining area shifts the centre of wind pressure. `sail_immersion(i)` gives the wet fraction and `submerged_sail_area()` gives the combined wet area in m².

Masts and cloth share a six-dimensional implicit solve. Each patch contributes a positive semidefinite resistance matrix. A double-precision block solve accounts for how turning the hull changes velocity at the top of a long spar. This avoids resolving the same hull inertia separately for every immersed panel. Sail orders remain in place as the rig clears the sea.

Drag normal to the cloth softens with speed to approximate a flexible sheet reconfiguring under pressure. The qualitative motivation comes from [Gosselin et al. on flexible plates](https://yakari.polytechnique.fr/Django-pub/documents/gosselin2010rp-1pp.pdf) and [Luhar and Nepf on flexible blades in waves](https://arxiv.org/abs/1510.01237). The coefficients, transition speeds and partial-immersion thickness are game parameters. The solver does not model tearing, trapped air or water retained inside folds.

### Rigid support on the bottom

Create a `Seabed::new(&ship.spec)` per ship if grounding is needed. Call `bed.resolve(&mut ship, friction, elevation)` after advancing the free hull. The sampler returns bed height in metres above chart datum at a world XZ point. The [support solver](src/support.rs) caches both sides of the moulded hull and resolves compression, friction and angular impulse about the loaded centre. `GroundReaction` gives impulse in N s, moment impulse in N m s, a pre-solve gap in metres and the active contact count. Update this cache after changing the hull geometry. The host supplies lateral constraints for cliff faces and contacts between vessels.

### Handling limits

The presets intentionally exaggerate starting acceleration and rudder area and raise the drag knee. Set `handling.acceleration` to 1 to disable the extra response in surge. This preserves the rest of the tuning. The model is a real-time approximation with a tapered waterplane, fixed cargo and reserve righting moment. It omits below-deck flooding, rig failure and structural damage.

The force decomposition draws on [Dynamic Simulation Model for an Autonomous Sailboat](https://tuprints.ulb.tu-darmstadt.de/8471/7/sailboat_model_irsc.pdf). The roll drag follows the quadratic form in [ITTC’s Estimation of Roll Damping](https://ittc.info/media/11942/75-02-07-045.pdf). The yard travel limit is informed by [Szymański and Specht on trimming square rigs](https://www.cambridge.org/core/journals/journal-of-navigation/article/selected-issues-of-optimising-parameters-on-square-riggers-to-maximise-speed/783FD78DE365F79DC6C5DA209CF6A971). The dimensions and coefficients here are game tuning, with no claim of reproducing any particular historic vessel.

## Reproducible sea trials

```sh
cargo test --release -p vessel
cargo run --release -p vessel --example trials -- 10 1
cargo run --release -p vessel --example trials -- 14 0.65 brig --trace
cargo run --release -p vessel --example passage -- 120 42
cargo run --release -p vessel --example passage -- 180 --stress
cargo run --release -p vessel --example passage -- 180 --stress --coarse
```

`trials` takes true wind speed in m/s and sail fraction. These flat-water results use 10 m/s of true wind at full sail. The first four columns give forward speed in m/s after 60 seconds with a helmsman holding course. The angles measure the bearing **from** which wind arrives relative to the bow. The last two columns time full-wheel turns of 180° between beam reaches, after 30 seconds of acceleration.

| Hull | 45° | 90° | 120° | 180° | Through the wind | Around the stern |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Cutter | 6.1 | 8.1 | 7.3 | 5.1 | 9.00 s | 7.35 s |
| Brig | 3.1 | 8.9 | 8.5 | 5.6 | 14.93 s | 11.28 s |
| Frigate | 3.1 | 10.0 | 9.8 | 6.0 | 20.07 s | 14.65 s |

`passage` takes duration in seconds and an ocean seed. It measures all six axes against the shared spectral sea. `--stress` runs four storm seeds across six headings, two sail plans and all three hulls, for 144 passages. Append `--coarse` to either form to use the six-probe solver. The final columns show peak heel, bow entry speed, absolute height difference at midships, and a rough launch check. The launch check counts clearance only when the centre keel and both ends are clear simultaneously. An overcanvassed cutter can nearly put its mast in the water in this test. Reef early.
