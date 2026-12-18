# Hosting a sea

The engine splits at a fixed 60 Hz tick. The simulation supplies weather, a moving surface, hull state and rig state. A renderer can consume these at any cadence. The simulation never waits for a texture readback, a camera or a sound device.

| Component | Owns | Depends on |
| --- | --- | --- |
| [ocean](../crates/ocean/README.md) | Regional forcing, spatiotemporal gusts, waves, tide, current, CPU probes and optional GPU fields | glam, RustFFT, optional wgpu |
| [vessel](../crates/vessel/README.md) | Ship specifications, loads, crew, sail aerodynamics, rigid body, immersed hull and rig, rudder, deck water and seabed contact | Math and a supplied water sampler |
| [passage](../crates/passage/src/lib.rs) | Tick order, formations, forecasts, ship interaction, chart origin, pilotage, tides and surf | ocean, vessel and Rayon |
| [shipwright](../crates/shipwright/README.md) | Hull mesh generation, changing sail geometry, fittings, flags, crew and camera mounts | vessel and math |
| [soundscape](../crates/soundscape/README.md) | Procedural stereo audio for wind, rain, orders, surf, rig and hull | vessel, optional CPAL |
| [age-of-sail](../src/lib.rs) | Public camera, presentation frame and renderer | The simulation, mesh generator and wgpu |
| [Executable](../src/main.rs) | winit, keyboard and pointer input, instruments, demo orders, export and benchmarking | The libraries above |

## Headless host

Depend on `crates/passage` and the workspace version of `glam`. The following is also a [compiled doctest](../crates/passage/src/lib.rs). Use `cargo test --release -p passage --doc` to run it.

```rust
use glam::{DVec2, Vec3Swizzles};
use passage::{HZ, Launch, Order, Scenario, Simulation};

let launch = Launch::new(Scenario::Crossing);
let anchor = DVec2::new(19_337_541.125, -17_202_191.75);
let mut sim = Simulation::new_at(launch, anchor);
sim.set_wakes(true);
let issued = sim.issue(0, Order::Course(0.0)).unwrap();
assert_eq!(issued.tick, 0);

for _ in 0..20 * HZ {
    if sim.tick == 16 * HZ {
        sim.issue(0, Order::Canvas(0.6));
        sim.set_weather(Scenario::Chop.water(), 24.);
    }
    sim.step();
}

let fix = sim.absolute_xz(0).unwrap();
let p = sim.player().position.xz();
let water = sim.sample_water(0, p);
assert!(fix.is_finite() && water.velocity.is_finite());
```

Coordinates are metres in a local east, up, south frame. `Vec2` means XZ. Zero heading is north along −Z. Positive bearings are clockwise. Rust orders use radians, zero-based indices and area fractions. The [trial files](../trials/) use compass degrees, one-based sail numbers and percentages. Velocity vectors, including wind and wave travel, point **towards** their destination. The instrument panel converts wind and swell to bearings **from** their source.

### Fitting out a custom squadron

All the trials start with a [LaunchPlan](../crates/passage/src/start.rs). Expand `Launch::new(Scenario::Chop).plan()` for an open-sea launch. Change the anchor, weather, flagship, escorts and initial steering assignments, then call `Simulation::from_plan(plan)`. The flagship is ship 0. Escort IDs follow insertion order. Share an `Arc<ShipSpec>` among ships with the same rig and load to reuse static meshes. The [second doctest](../crates/passage/src/start.rs) adds a loaded cutter with her upper sails removed.

- `VesselStart::underway(spec, position, heading, speed)` assumes full sail and an initial course order. Edit `velocity` in m/s **through the water** and `canvas` as an area fraction. At launch the local current is added once. The initial attitude follows the wave slope.
- `Watch::Helm` starts without a course order. `Watch::Course(bearing)` requests a heading. `Watch::Station` joins the northbound example squadron and uses that ship's launch position as its assigned station.
- The host can enable `set_wind_shadows(true)` and `set_wakes(true)` independently. `set_deck_water(ship_id, true)` adds a deck grid to one vessel. These choices affect the motion. Keep them independent of what each camera can see.
- `plan.squall` enables the timed trial front. Set it to false to supply your own weather schedule. The single-vessel Calm and Race presets include the bay and chart collision. Multiple ships use open water.

### Tick boundary

1. Supply orders before `step()`. An accepted order returns `Issued { tick, ship, order }`. Issue several orders on a tick in the order they should take effect. A direct order to an autonomous vessel releases it from station keeping. The controller can keep ordering a course or set the wheel explicitly.
2. Apply a regional weather event with `set_weather(target, seconds)`. This replaces the trial's own forecast. The front starts from the sea's current state even when it interrupts another transition. `ocean.target()` is the authored destination. `weather()` returns conditions **now** at the flagship.
3. Deposit air disturbances from the preceding sail loads, update the [ship pressure fields](../crates/passage/WAKES.md), advance the ocean once and update lookouts at 10 Hz. In the bay, advance the moving shoreline patch. Every vessel samples a common immutable sea. The crew, hull and motion advance at 60 Hz. With 48 ships or more, the independent hull steps run in parallel.
4. Apply contacts and inspect chart crossings. Rebase at the end of the tick if the flagship has left the inner kilometre. Store persistent horizontal positions as `DVec2`. Convert to local coordinates by subtracting `sim.ocean.origin()` in double precision. For extra local entities add `old_origin - new_origin` to XZ, or use the shift returned by `sim.rebase(new_origin)` when initiating a rebase.
5. Present a [Frame](../src/frame.rs) at the remainder of the display clock. The pose prediction uses current linear and angular velocity for at most one tick. Water, mounted cameras, pressure sources and spray use that same instant. No predicted state feeds back into subsequent ticks.

The application tracks tick debt separately from rendering. It limits catch-up after stalls. For an authoritative host, advance an integer tick counter independently of presentation. A replay needs the launch data, seed, origin, ordered inputs, weather events, solver options and any externally initiated rebases. Tests check repeated runs and worker counts on the same build. No cross-platform bitwise agreement or network rollback is assumed.

### Recording a voyage

The [logbook](../src/logbook.rs) demonstrates this boundary for the ten stock trials. The versioned JSON file contains a `Launch`, start orders, feature switches and tick count. The event lists hold accepted `Issued` values for ship 0 and weather changes with their transition lengths. The fixed origin starts at zero. Automatic rebases and scheduled fronts are reproduced by the simulation. Replaying a launch runs the same code, including all autonomous ships. On a given tick, forecast changes execute in recorded order before the crew orders. Neither changes the previous tick's ship motion. The watch, sails and hull then take a step together.

The [two short starts](../src/drill.rs) use the same boundary. Off the Rocks is a course order in the tidal race. The Knockdown loads [the cutter's voyage](../trials/knockdown.json) with a change of forecast and two orders at ten seconds. The optional `drill` field records which instruments to show and which exercise to retry. It has no effect inside `passage`. The [window](../src/app.rs) advances in batches of up to 48 ticks, accepting resize and cancel events between batches. The [exporter](../src/record.rs) uses the same stepping function, including ten seconds of lead-in for local GPU effects. The measurements on screen include the whole approach. Cancel with Esc or F1 to open the picker at the current tick.

Use `passage` with its optional `serde` feature to serialize the input types in your own host. A custom `LaunchPlan` also needs its blueprints, watches and initial positions. This file format preserves inputs for the current simulator. Trajectories can change as the physics evolves.

### Measuring a run

The [CSV exporter](../src/telemetry.rs) uses the interactive controller with the window, audio and renderer closed. `--telemetry captures/leg.csv --time 10 --duration 2` advances to tick 600, then reports ticks 600 through 719. A row shows the state before applying the orders stamped with its tick. An order at tick 600 can first change motion in row 601. At 60 frames per second a movie with the same start uses those exact ticks.

| Columns | Meaning |
| --- | --- |
| `tick`, `seconds` | Absolute simulation tick and elapsed time from launch |
| `east_m`, `up_m`, `south_m` | Position in metres in the unshifted chart, continuous across rebases |
| `heading_deg`, `roll_deg`, `pitch_deg` | Compass bearing, starboard rail down positive, bow up positive |
| `tilt_deg`, `turn_deg_s` | Mast angle from the vertical and heading rate in degrees per second, positive to starboard |
| `log_m_s`, `sog_m_s` | Signed forward speed through the water and horizontal speed over ground |
| `helm`, `rudder_deg` | Wheel order in −1 to 1 and actual rudder angle |
| `canvas_pct`, `wet_sail_m2` | Set sail area as a percentage of the rig and immersed cloth in square metres |
| `deck_m3` | Water aboard in cubic metres, empty when the deck solver is off |
| `clearance_m`, `grounded` | Chart clearance in metres, empty offshore, and hull or rock contact on the latest step as 0 or 1 |

### Adding a game host

- **Globe.** Project a small chart around the action. Translate its local origin as above. The host owns conversion to latitude and longitude, rotation between distant tangent frames and transfers between regions. The sample chart is [Glasswater Bay](../crates/passage/src/bay.rs). It uses a chart datum, a height field, faceted rocks and a sparse solver around the local waterline. Its islands and pilotage marks are local test scenery.
- **Weather.** A regional provider can send a `SeaState` on entry or forecast change. It carries wind at 10 m, fetch, exposure, rain, cloud, storm intensity, two swell trains, crest and foam controls, current and a harmonic tide. A moving gust field gives different winds to nearby ships. Mean wave spectra cover the patch. Scheduling distinct fronts over a globe belongs to the host.
- **Ships.** Use [ShipSpec](../crates/vessel/src/spec.rs) as the blueprint for hull geometry, mass, load distribution, handling and rig. Fit it before sharing it. [Outfit](../crates/passage/src/scenario.rs) shows how to remove sails and add point loads. Use standalone `Ship::step` with a custom water sampler to run other scenarios. Use `Ship::step_with_wind` to add local wind offsets at each sail. The included `Launch` and renderer use the three supplied ship classes.
- **Fleets.** The [lookouts](../crates/passage/src/fleet.rs) use a sorted cell index, a predicted approach, heading candidates and a passing-side preference. They set canvas and heading through the same actuators as player orders. The final contact solver uses waterline proxies. No hull damage, guns, battle doctrine or strategic path planning is included.
- **Multiplayer.** One simulation can accept orders for multiple ship indices. Validate who owns a ship, log accepted inputs, and replicate authoritative state, weather and tick numbers in the host. The headless dependency graph can be inspected with `cargo tree -p passage -e normal`. Build that package on its own to avoid Cargo unifying the GPU feature with the renderer.

## Why the ship moves

A [RigWind](../crates/passage/src/gust.rs) samples the travelling gust field at the centre of effort of each sail, even on distant ships. The crew and the air loads both use these samples. `sim.rig_wind(id)?.at(sail)` gives the last world XZ wind there in m/s at the reference height of 10 m. It includes any interaction with nearby rigs. Positions are taken before the hull step and before moving the yards. `Ship::apparent_wind` remains the midships reference for navigation.

The [sail solver](../crates/vessel/src/rig.rs) computes the relative flow at each centre of effort, including wind shear, hull translation, rotational velocity and blanketing by other sails on the rig. The crew moves each yard or sheet within its travel. A drawing sail takes time to fill. Changing incidence changes lift, drag and the signed normal force. A backed headsail can push the bow around. Auto trim and course holding request actuator positions. They have no direct control over the ship's trajectory.

The [rig display](../src/hud/rig.rs) shows `SailState::airflow` in the hull's XZ plane. It accounts for the ship's motion, external wind shadows and height. Local blanketing by the ship's own sails reduces dynamic pressure separately. The displayed force components are relative to the keel. The load panel in **F2** resolves its totals in a horizontal frame. Neither includes the acceleration assist in individual sail readings. `Renderer::sail_at(uv)` uses the last frame's inverse view projection, hull transform and two-sided cloth triangles. This also works with furled bundles. It skips standing rigging, hulls, waves and other occluders. Only close meshes keep the index ranges. Picking and dragging use the same commands as the keyboard.

### Wind shadows

Call `sim.set_wind_shadows(true)` for [interacting rigs](../crates/passage/src/air.rs). This is independent of `sim.set_wakes(true)`. Neither mode needs a GPU. The executable enables both. With one vessel, the history buffers stay empty.

Every 0.2 s a ship sheds a parcel of disturbed air. Its impulse comes from the aerodynamic reaction of the loaded sails alone. Their force-weighted locations set its centre and width. Streamwise drag and part of the lateral reaction change both the speed and direction of the air. A normalized three-dimensional kernel spreads with travel. A mirrored copy at the sea surface keeps the distribution above water. Parcels move with integrated regional wind, plus a decaying correction for local gusts and the deflected flow. Tacking or furling leaves a trail that takes time to pass. The maximum history is 18 seconds.

Receivers check nearby cells at 10 Hz in a fixed order, omit their own parcels and sample each sail at its current position. A smooth limit handles several overlapping wakes. The 60 Hz crew, blanketing and rig forces see the resulting flow. `wind_delta(id)` gives the rig average of the other ships' disturbances. `sail_wind_delta(id, sail)` isolates that disturbance at one sail, in XZ m/s before height correction. Use `rig_wind` for the combined wind. Wind disturbances affect ships locally. They leave the regional weather and wave spectrum unchanged.

This approximation resolves finite travel, dispersion and partial coverage. It omits upstream pressure effects, a full vortex sheet and small-scale turbulent fluctuations. The mixing coefficients are tuned for the game. The [two-ship drill](../trials/lee.orders) and [paired tests](../crates/passage/tests/air.rs) exercise the result.

### Hull loads and handling

The [waterplane](../crates/vessel/src/hydro.rs) has seven port/starboard station pairs near the player and three beyond 260 m. Every sample returns the displaced elevation, normal and material velocity. The relative speed of that point on the hull drives crossflow, impact and damping. Buoyancy, slope pressure, keel and rudder loads act at their own lever arms. At high tilt the solver samples immersed mast segments and reduces aerodynamic area below water. The integrator uses a quaternion attitude and the loaded inertia tensor. There is no imposed pitch or roll curve.

The handling intentionally compresses time to get under way. The acceleration setting amplifies surge response. Rudder area and the speed at which wave-making drag rises are tuned for play. The rudder still needs water flow. In **F2**, gold arrows show sail forces, mint the waterplane loads and red the rudder load. Length uses a square-root scale with a different reference for each family. The panel separates the surge assist from aerodynamic drive. Set `handling.acceleration = 1.0` in the blueprint to test without this assist.

![Force and sail instruments](preview/orders.jpg)

### When the rig goes in

Above 52° of tilt the [immersion solver](../crates/vessel/src/immersion.rs) starts testing mast segments and set sails against the moving sea. The solver clips panels against wave samples, subtracts submerged cloth from the aerodynamic load, and applies water pressure and resistance at their own lever arms. A single implicit velocity solve couples all these loads to the six components of rigid motion. A crest can keep pushing the rig down or arrest its fall. Recovery depends on the next waves, the righting moment and how much sail is still out.

The [close mesh](../src/render/wake/cloth.rs) has a finer map of where the cloth touched water. This darkens wet canvas and feeds impact foam into the near wake. It has no effect on the force solve. Use `ship.sail_immersion(i)` for a submerged fraction, `ship.submerged_sail_area()` for square metres and the `canvas_water` and `canvas_water_moment` fields of `ForceTrace` for the water reaction. Per-sail drive readouts still report aerodynamic force.

### Water carried on deck

The [rail boundary](../crates/vessel/src/deck/rail.rs) uses wave elevation and relative entry velocity along each side of the moving ship. At each wet opening, water can enter, reverse or drain. A [finite-volume shallow-water solver](../crates/vessel/src/deck/flow.rs) advances the pool in the accelerating ship frame. The carried water changes the force and moment on the hull. Hydrostatic reconstruction lets a shallow film flow around the capstan and coamings on an inclined deck. A dry deck skips the fluid solve. The [vessel notes](../crates/vessel/README.md#green-water-on-deck) explain mass accounting, pressure, substeps and how to read the grid and rail segments.

The executable enables this on the flagship. **F2** displays volume, flow rates and a plan of the wet cells when there is room. The [renderer](../src/render/boarding.rs) follows the moving layer across the curved planks, advects foam detail with the local flow, and uses the rail flux to emit [sheets and beads](../src/render/boarding/surge.rs). The surrounding sea is clipped inside the bulwarks until an overtopping crest engulfs the rail. Detached spray is visual. There are no below-deck compartments or structural damage.

![A breaking wave at the brig's rail](preview/boarding.jpg)

## Inshore water

Glasswater Bay uses a 1,280 m square patch. [Signed depths](../crates/passage/src/bay/bathymetry.rs) are positive below chart datum. The same function supplies the seabed, propagation chart, current solver, pilot chart and grounding checks. The colored shallows use the loaded draft and changing tide. Chart clearance and instantaneous bottom contact are separate measurements. The [pilot display](../src/hud/pilot.rs) keeps recent ground positions stable across a rebase. A click orders a bearing once. The helmsman holds that heading while wind and tide continue to affect the actual track.

![The Tidal Race with the live chart](preview/chart.jpg)

**Currents.** [CurrentChart](../crates/passage/src/current.rs) bakes five water levels over a 256² grid. The [finite-volume solve](../crates/passage/src/current/solver.rs) balances depth-integrated flow across wet faces and closes dry faces. The potential satisfies ∇·(K∇φ) = 0, with K equal to water depth times a mobility reduced in the last 4 m of water. Incomplete factorization preconditions conjugate gradients. Unit east and south solutions give a local response matrix for any regional set. This is a quasi-static estimate. It omits storage, vorticity transport and a regional tidal phase solve.

`sim.ocean.weather(p).current` supplies the regional vector. `sim.weather_at(p).current` adds the response of the bay and `sim.sample_water(id, p)` also includes orbital motion and other ships' wakes. The hull probes and visible foam feel the shear across the channel. The moving pressure patch follows the flagship's local current. The marks pitch with the sea and leave a disturbance downstream. `CurrentChart::bake` accepts **chart coordinates** in its callback.

**Incoming waves.** The [coastal wave solver](../crates/ocean/README.md#charted-water) follows the wind sea and two swells separately. A forward angular spectrum propagator models diffraction around islands and the phase change over shallow banks. Phase gradients turn the particle orbits. The GPU and CPU use the same tables, blended into the offshore spectrum near the outer edge. The paths use five tidal levels from −2.5 to +2.5 m. Higher and lower tides still change actual depth and wetting. The regional model uses the mean current for propagation and estimates depth-limited breaking. `Coast::new` accepts **offsets from chart centre** in its callback.

### Run-up and backwash

A [moving window](../crates/passage/src/surf.rs) around the ship covers 160 m at 62.5 cm per cell. Cells keep chart coordinates as the window advances. The active strip follows the tide. Along its wet edge, staggered [boundary probes](../crates/passage/src/surf/boundary.rs) supply wave elevation, horizontal flow and rate of rise. A sponge layer between 2.15 and 4.6 m of mean depth blends in the incoming solution and damps outgoing reflections. Within the window a returning bore can meet the next incoming wave. Reflections do not propagate back through the regional spectrum.

The [shallow-water solve](../crates/passage/src/surf/solver.rs) uses HLL face fluxes with hydrostatic reconstruction, a wave-speed limit on each substep and bed friction. It transports entrained air, accounts for moving wet and dry faces and remembers how high the last wave reached. The hull and `sim.sample_water(id, p)` receive the same elevation, surface slope and material velocity. `sim.surf()` exposes the active cells and the incident flux hitting uphill faces. Each impact's kinetic power drives a share of the spray and the stereo surf. The visible drops do not carry mass out of the grid. Smaller ripples continue over the patch with reduced amplitude.

![A close pass off the village](preview/shore.jpg)

### Under the keel

The 1,422 [shore rocks](../crates/passage/src/bay/rocks.rs) use matching cross-sections for rendering, soundings, waves and contact. `sim.under_keel()` uses tide and loaded draft with a conservative plan view of the hull. Five stations check the local chart, and a separating-axis test finds the highest point of rock under the outline. Cliffs and exposed rocks can stop a ship or turn it away with an off-centre impulse.

The [seabed solve](../crates/vessel/src/support.rs) tests the current inclined hull, after the water and rig step. Its 627 contact points come from the same hull sections used to build the ship. Normal reactions can push only. Friction is bounded by the load at each point. A simultaneous estimate on flat patches removes the tendency for a narrow keel to list towards the last contact visited. Position correction is separate from velocity so a hull launched on a bank can settle and refloat. `sim.ground_reaction()` gives this step's bed impulse, angular impulse about the loaded centre, closest pre-solve gap and number of loaded contacts. It excludes the separate horizontal cliff and rock constraints. **F2** shows the vertical load averaged over the tick while the bed carries weight.

## From wind to pixels

### Moving water

[Four spectral bands](../crates/ocean/src/spectrum.rs) span 1,187, 191, 31 and 4.93 m. The wind sea depends on fetch and exposure. Two directional trains can come from independent remote storms. Smooth spectral windows partition the energy. Seeded coefficients evolve with gravity-capillary dispersion. Long periods retain energy through a change of wind. The harmonic tide affects height, vertical velocity and the reversing stream. Current transports waves and wakes.

The [CPU](../crates/ocean/src/physics.rs) resolves the two hull-carrying bands on 128² grids. It interpolates both space and time, then inverts horizontal displacement under the requested point. An extreme combination of swell systems can compress a wave face enough to fold it. A directional strain budget narrows horizontal orbits in these seas while leaving the vertical spectrum intact. Inversion remains approximate near a breaking crest. The [GPU](../crates/ocean/src/gpu.rs) evaluates all four bands on 256² layers. Fine waves supply shading and visible chop below hull probe spacing.

[Eleven nested mesh levels](../src/render/water.rs) follow the viewer. Vertex displacement is filtered at the spacing of the mesh. [Surface lighting](../src/render/shaders/surface.wgsl) filters slope and foam at the projected pixel footprint. Fresnel reflection, depth-dependent transmission, crest scattering and a pair of Beckmann highlights give different responses on rough faces and small ripples. A lower-resolution reflected scene includes silhouettes of nearby ships, the harbor and the sky. The bay projects refracted sunlight onto its procedural seabed using a [flux accumulation pass](../src/render/shaders/caustics.wgsl).

A [512² grid](../src/render/water/horizon.rs) covers the same 320 m square as the pressure wake. [Inverting horizontal displacement](../src/render/shaders/horizon.wgsl) gives height, wave tilt and froth at known positions. One [lighting pass](../src/render/shaders/exposure.wgsl) looks for other waves between this point and the sun, measures immersed path through a shallow layer and samples the visible sky around the point. The ocean shader [traces the reflected cone](../src/render/shaders/bounce.wgsl) against that surface. A nearby wave can return blue-green light or a foamy highlight in a trough that would otherwise reflect open sky. Light through a thin ridge is an absorption estimate. Local occlusion fades into a cheaper offshore approximation.

A compressed patch can break and leave bubbles as it relaxes. The horizontal displacement Jacobian drives breaking. Time-dependent foam fields, spatial breakup at several scales and ballistic spray distinguish a fresh white lip from the water left behind. The [pressure solver](../crates/ocean/src/pressure.wgsl) evolves a 1,024² moving window 320 m across. Each hull injects pressure based on speed, orientation and immersion. The wake remains in the water after a turn. A coarser [trail field](../src/render/wake/trails.rs) retains distant fleet foam. A separate [per-emitter CPU solution](../crates/passage/WAKES.md) feeds the other ships' probes while excluding each receiver's own disturbance.

### Breaking lips

[Gravity crests](../src/render/shaders/breakers.wgsl) are tracked in a 320 m square moving with the water. At each point the change of orbital excursion estimates the direction of travel. The slope in that direction changes sign at a crest. Strain, speed and active breaking gate emission. A surface net joins zero crossings in the two material coordinates and time. The result is a continuous sheet traced by the moving crest, even as different ridges meet or split. Each slab retains up to 8,192 launch points. The renderer keeps around one second of history, updating the leading slab between 30 Hz samples.

Each vertex has its own launch velocity. Near a single harmonic crest the ratio of horizontal orbital speed to horizontal strain gives an estimate of phase speed. This is bounded and game-tuned in a mixed sea. [Gravity pulls the water down](../src/render/shaders/roller.wgsl) while stretch and turbulence tear the surface. A second projection into the wake grid deposits foam as falling water meets the wave. [Separated drops](../src/render/shaders/separate.wgsl) start along the lip or as the jet descends. This is a visual model. It does not change the underlying spectral energy or add a second impact load to the hull.

**Close passes.** At the waterline a 1.25 m section of a breaker can be larger than the entire view. As a crest passes within 6.45 m the [sheet](../src/render/shaders/roller.wgsl) gives way to [mist on the same trajectories](../src/render/shaders/separate.wgsl). Inside 1.65 m the sheet contribution reaches zero. Each parcel's optical weight depends on its swept area and the actual interval between crest observations. The [spray shader](../src/render/shaders/weather.wgsl) integrates a Gaussian density along the forward part of the camera ray. If the centre of a plume passes behind the eye the front can still fill the view. Translucent lips test against scene depth and leave it unchanged for the mist pass.

### Bow wave and spray

[Shipwright's shell](../crates/shipwright/src/hull.rs) interpolates the same triangles as the close hull. The [near-field solution](../src/render/shaders/entry.wgsl) finds the waterline at 128 stations on each side, including the local pressure wave. Incident flow includes translation, rotation, current and wave velocity. The closing speed against the curved side sets a local rise and the initial velocity of a sheet. A sum of short kernels adds the attached rise and its gradient after the pressure step. This leaves the long-range, dispersive solution unchanged.

Separated water travels under gravity and wind. A circular history at 60 Hz preserves its launch point and momentum while the hull moves on. A return to the planks clips it. A return to the sea injects air at impact. The [surface shader](../src/render/shaders/sheet.wgsl) estimates stretching from the ratio of material area to world area. As the surface tears, spindrift and drops separate. This model resolves the flagship's visible bow. The underlying pressure, heel, trim and hull motion are independent of this visual refinement.

### Weather, hulls and light

[Cloud light and transmittance](../src/render/shaders/clouds.wgsl) are integrated into a directional cache. Its first frame is complete. Later frames refresh interleaved texels. The sky, reflected sky and sun shadows share one cloud density field. A [projected light map](../src/render/shaders/sunpatch.wgsl) also drives shafts beneath the deck of cloud. The GPU samples the same moving wind and rain field as the CPU using [split cell indices and fractions](../crates/ocean/src/wind.rs). [Spray and rain](../src/render/weather.rs) use repeatable seed trajectories. Droplets render at full resolution. A reduced-resolution [spindrift pass](../src/render/weather/mist.rs) accumulates soft mist and rejects occluded samples as it upsamples against scene depth. For [light through spray](../src/render/shaders/spray_light.wgsl), each particle deposits its optical cross-section on a 192 × 96 × 128 grid aligned to the sun. A prefix sum along each column measures how much of the incoming light other droplets obscure. The mist pass integrates scattered light and optical depth, using an optical-depth weighted average for the source colour. The agitated wake excites a luminous plankton layer under moonlight.

[Models](../src/render/models.rs) cache fixed meshes by shared blueprint and projected detail. Close, middle, far and horizon representations keep hull silhouettes and carry a per-instance palette. Moving rigs are generated in parallel for groups of 16 or more and packed directly into GPU staging memory. A conservative visibility mask considers the camera, mirror and both sun views independently. Each hull batch shares one instance range with its rig draws. Where available, native multi-draw submits large groups together. The fallback draws each moving rig from the same list. Independent braces, reefing, fill and flags all follow the live ship state. A small [3D wetness history](../src/render/film.rs) in the flagship's local frame tracks water contact on the curved hull and inclined deck. Surface water runs downhill and the remaining film dries more slowly.

[Rendering](../src/render/mod.rs) uses reverse depth, a scene-linear HDR target, 4× multisampling, shadow maps, reflection and opaque refraction passes, then water, spray and postprocessing. The [temporal resolve](../src/render/shaders/temporal.wgsl) reprojects history with camera and flagship transforms and rejects inconsistent color and distance. The [final pass](../src/render/shaders/post.wgsl) adds glare, tone mapping and a selectable coarse dithered pixel filter. The controls remain sharp. The filter is an art option, with the full scene still rendered underneath.

## Reading and design influences

- [Hasselmann et al., JONSWAP](https://airsea.ucsd.edu/wp-content/uploads/sites/10/2019/10/Jonswap-Hasselmann1973.pdf) and [Tessendorf, Simulating Ocean Water](https://jtessen.people.clemson.edu/reports/papers_files/coursenotes2004.pdf) informed the spectral model. [Bruneton, Neyret and Holzschuch](https://anato-data.inrialpes.fr/Publications/2010/BNH10/article.pdf) informed the separation of geometry, normals and unresolved highlights.
- [Dupuy and Bruneton](https://liris.cnrs.fr/Documents/Liris-5812.pdf) and [Ang's SIGGRAPH water talk](https://history.siggraph.org/wp-content/uploads/2022/09/2018-Talks-Ang_The-Technical-Art-of-Sea-of-Thieves.pdf) informed whitecap coverage and transmitted crest light. [Guerrilla's Nubis talk](https://www.guerrilla-games.com/read/nubis-authoring-real-time-volumetric-cloudscapes-with-the-decima-engine) informed the volumetric cloud treatment.
- [Richards et al. on interacting sailing yachts](https://flair.monash.edu/intranet/proceedings/18afmc/Documents/279%20-%20Richards.pdf) and [wind tunnel results on opposite tacks](https://www.sciencedirect.com/science/article/pii/S0029801819304597) informed the choice to model both wind loss and deflection. These racing-yacht studies give qualitative guidance for a square rigger.
- The [bow-wave experiments of Shakeri, Tavakolinejad and Duncan](https://www.cambridge.org/core/journals/journal-of-fluid-mechanics/article/abs/an-experimental-investigation-of-divergent-bow-waves-simulated-by-a-twodimensional-plus-temporal-wave-marker-technique/90887D8A71F5E71ACD26EE2773D5B0D7) motivated treating contact, the departing jet and the impact zone separately.
- [Depth-integrated tidal flow](https://eng.ox.ac.uk/media/8674/draper.pdf#page=56), [variable-coefficient projection](https://basilisk.dalembert.upmc.fr/sandbox/aksangwan/basilisk_guide/15_projection) and the [potential flow about a cylinder](https://web.mit.edu/fluids-modules/www/potential_flows/Lectures/lec10/lecture10.pdf#page=16) informed the current approximation and the analytical test case.
- [Audusse et al. on hydrostatic reconstruction](https://publications.imp.fu-berlin.de/478/1/file_2004_siam.pdf) and [wave absorption in numerical tanks](https://www.mdpi.com/2073-4441/11/5/986) informed the shoreline fluxes and boundary treatment. The moving wet-line test follows [Thacker's exact shallow-water solutions](https://www.cambridge.org/core/journals/journal-of-fluid-mechanics/article/abs/some-exact-solutions-to-the-nonlinear-shallowwater-wave-equations/9CF614BC1B2D1D84BB41BDF3378205B5).
- [Observations of gentle spilling](https://www.cambridge.org/core/journals/journal-of-fluid-mechanics/article/abs/gentle-spilling-breakers-crest-flowfield-evolution/24571BC48D867A2C70049BAC9FC5F9F5) and [Derakhti et al. on breaking onset](https://agupubs.onlinelibrary.wiley.com/doi/full/10.1029/2019JC015886) motivated separating active crest flow from residual foam. The game uses its own compression and flow thresholds.
- [Pressure-source wake patterns](https://elieraphael.github.io/Publications/Kelvin_wake_pattern.pdf) informed the evolution of radiated waves. [The vessel notes](../crates/vessel/README.md) link the sailboat dynamics, roll damping and square-rig references. All dimensions, coefficients, visual treatment and handling here are game choices.
