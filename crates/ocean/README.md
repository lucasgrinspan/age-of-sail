# Ocean

A single `Ocean` supplies wind, tide and moving water to every vessel in a local sea area. Advance once per simulation tick and share `&Ocean` across ships. Disable default features for a headless host to omit WGPU and the two short-wave spectra.

```rust
use glam::Vec2;
use ocean::{Ocean, SeaState, Swell};

let mut ocean = Ocean::new(SeaState::chop(), 42);
let mut front = SeaState::storm();
front.swell[1] = Swell::new(3.0, 8.5, 40_f32.to_radians());
ocean.transition(front, 30.0);

ocean.advance(1.0 / 60.0);
let bow = Vec2::new(17.0, -12.0);
let air = ocean.weather(bow);
let water = ocean.sample(bow);
```

Positions use east X, up Y and south Z in metres. A `Vec2` carries X and Z. Velocities point **towards** the destination in m/s. Bearings turn clockwise from north in radians. Subtract the ship's velocity from `air.wind` to get apparent wind. `water.height` already includes the tide. `water.velocity` includes orbital motion, current, flood or ebb, and tidal rise or fall. Use the velocity of the hull **at the probe** when computing relative water velocity.

## Moving the local origin

`Ocean::origin()` gives the absolute east and south coordinates of local zero in double-precision metres. It starts at `DVec2::ZERO`. Keep chart positions in double precision and subtract the current origin before converting to `Vec2`. Both `sample` and `weather` use local coordinates.

```rust
use glam::DVec2;

let ship = DVec2::new(19_337_541.125, -17_202_191.75);
ocean.set_origin(DVec2::new(19_337_512.875, -17_202_163.375));
let local = (ship - ocean.origin()).as_vec2();
let water = ocean.sample(local);
let air = ocean.weather(local);
```

Set the new **absolute** origin between ticks and translate any stored local positions by `old_origin - new_origin`. Keep velocities and orientations unchanged. The CPU caches the two wrapped offsets without rebuilding the Fourier grids or interpolation frames. Gusts and rain use the absolute position. A rebase preserves transition state, residual swell and the physical displacements returned by `drift()` and `wind_drift()`.

Call `GpuOcean::update` after a rebase even when paused. The shader includes the new origin in each band and reprojects foam from the preceding time step. Fractional texel shifts use cubic interpolation for the foam history. Small differences from resampling are expected. Repeated paused redraws never accumulate that filtering. For a separate moving wake grid, pass `GpuPressure::update` the change in `(origin + local_center) - drift` computed in double precision. A coordinate change alone gives zero movement.

The host chooses when to move the frame. Keeping ships within a few kilometres of local zero retains sub-millimetre coordinate precision. This translation assumes the same axes and local tangent plane. The host supplies chart projections, tangent-plane rotations and regional weather changes.

## Authoring a sea

| Preset | Mean wind | Sampled significant height | Character |
| --- | ---: | ---: | --- |
| `calm()` | 3.7 m/s | 0.045 m | Sheltered, with a 420-second demonstration tide |
| `chop()` | 11.5 m/s | 1.38 m | Young wind sea and two short crossing swells |
| `swell()` | 11.0 m/s | 6.10 m | Dominant 9.1-second train arriving from astern on the quarter |
| `storm()` | 23.4 m/s | 11.54 m | Gale, old cross-sea, fast set and persistent breakers |

Heights above are four times the RMS hull-scale elevation relative to tide, measured over 4,096 points at 21.47 seconds with seed 42. Realizations vary with time, sample area and seed.

- `wind` at 10 m and upwind `fetch` in metres generate local waves. `exposure` scales their amplitude. To make a mirror-flat sailing trial, keep the wind, set fetch to zero and both swell slots to `Swell::NONE`.
- Each `Swell` carries its own significant height, peak period, travel direction, angular spread and spectral bandwidth. Distant swell persists in a local calm. `sharpness` controls the horizontal orbit and crest shape. `whitecaps` sets the sensitivity of breaking.
- `gustiness` drives spatially coherent gusts and veer. Mean wind advects these fields, with rain following the broad structures. The whole patch shares its mean wave spectrum. Call `transition` when the regional weather changes.
- `current` carries the whole wave field. `Tide` adds a sinusoidal height and a current strongest at mid-tide. Phase zero starts on the flood at chart datum. `drift()` and `wind_drift()` integrate the water and air displacements in double precision.

Use `Ocean::target()` to inspect the destination of a transition, including the independent swell trains and tide. `Ocean::weather(xz)` supplies instantaneous conditions for one location. To edit a forecast while a previous front is still arriving, copy the target and send the new value in one `transition` call.

A transition is an event. Wind, rain, current and tidal forcing arrive over the requested duration. The spectral amplitudes blend in fixed wavevector bins over 1.75, 1.18, 1.03 and 1.00 times that duration, longest waves first. This lets the old sea run beneath the new wind. Interruptions start from the current amplitudes, directions and tidal constituents, retaining phase. The envelope rate can change at interruption. Allow several seconds for large changes to avoid unrealistic vertical velocities. Zero seconds cuts directly to the new state.

## How the fields agree

[The spectrum](src/spectrum.rs) uses a fetch-limited [JONSWAP](https://airsea.ucsd.edu/wp-content/uploads/sites/10/2019/10/Jonswap-Hasselmann1973.pdf) wind sea with bounded gain and maturity, [Donelan directional spreading](https://repositum.tuwien.at/bitstream/20.500.12708/7037/2/Gamper%20Thomas%20-%202018%20-%20Ocean%20surface%20generation%20and%20rendering.pdf#page=58) and two lognormal swell packets. The dispersion relation is `ω² = 9.81 k + 0.000073 k³`. Each wavevector gets a seeded complex Gaussian amplitude. Smooth overlapping power windows divide the energy between four grids at wavelengths of 24–38 m, 4–6.5 m and 0.65–1.06 m. The ripple tail fades out at 4.5 cm. Each grid repeats at its own length, from 1,187 m down to 4.93 m.

[Hull probes](src/physics.rs) and the GPU evaluate the same travelling modes and [horizontal choppy displacement](https://jtessen.people.clemson.edu/reports/papers_files/coursenotes2004.pdf). The two longer bands carry the hull. Shorter ripples supply detail to the renderer and would alias at typical probe spacing. Two 128² CPU inverse FFTs pack displacement and its analytical time derivative. Staggered keyframes up to 0.2 s apart support cubic Hermite evaluation each tick. A bicubic stencil supplies continuous slopes.

Two steep swells arriving together can compress the surface so much that a crest folds over itself. At each weather change the spectrum estimates the strongest direction of horizontal compression from the seeded wave energies. Above RMS strain of 0.190 and 0.125 in the two hull bands, horizontal orbits narrow smoothly. Both CPU and GPU retain the vertical spectrum, phase and propagation speed. Excess compression still produces whitecaps. The limiter is statistical, so isolated folds remain possible.

Damped Newton iteration finds the material point under a requested world position. If the horizontal residual exceeds 1 mm after ten iterations, a second pass can cross a folded lip to reach the underlying face. An actual overhang can have multiple answers. The solver keeps the best residual it finds and bounds the normal upwards.

## Charted water

Attach a square bathymetry chart to let islands intercept waves, turn crests over banks and limit breaking waves in the shallows. The depth function receives an **offset from the chart centre** in east and south metres. Positive depth is water below chart datum. Return negative depth on land. Tide is applied separately.

```rust
use glam::{DVec2, Vec2};
use ocean::{Coast, Ocean, SeaState};

let chart = Coast::new(DVec2::ZERO, 1280., |p| {
    // One island with a sloping beach and a 22 m shelf.
    ((p.distance(Vec2::new(-130., 0.)) - 112.) * 0.45).min(22.)
});
let centre = DVec2::new(19_337_541.125, -17_202_191.75);
let mut ocean = Ocean::new(SeaState::swell(), 42);
ocean.set_origin(centre);
ocean.set_coast(Some(chart.at(centre)));
ocean.advance(1. / 60.);
let lee = ocean.sample(Vec2::new(95., 0.));
```

`Coast::new` bakes the chart once. Clones and `at` share its 61 MiB of bathymetry and propagation tables. Each attached ocean maintains its own wave phases, weather, tides and roughly 43 MiB of local fields. Use `set_origin` for coordinate changes. It keeps the chart at the same absolute location. Attach the chart while approaching from offshore and before starting a weather transition so the model can track each incoming train from the beginning. Use `set_coast(None)` once offshore to release the simulation fields.

The [chart solver](src/coast/chart.rs) marches complex envelopes over the seabed for 24 headings, four representative deep-water wavelengths (16, 38, 82 and 152 m) and five tide levels. Each step combines a local phase correction with transverse Fourier propagation. The forward approximation allows diffraction around islands and omits reflected trains. See the [review of nearshore wave equations](https://pmc.ncbi.nlm.nih.gov/articles/PMC3611954/) for background. The solver uses [finite-depth dispersion and group velocity](https://swanmodel.sourceforge.io/online_doc/swantech/node12.html) to compute phase and shoaling relative to the deepest contour, capped at 64 m. A uniformly deep chart retains the incident spectrum.

In each hull band, [the local transform](src/coast/mod.rs) splits the incident field into two swell families and the wind sea. Their seeded complex amplitudes sum to the original offshore wave. Each family uses its energy-weighted wavenumber and directional spread to select a propagation map. The phase gradient turns horizontal particle motion with the crest. Cubic interpolation changes the paths from low to high water, clamping smoothly beyond ±2.5 m. Local depth, wetting and drying continue to use the actual tide. The model estimates lost wave energy from a Rayleigh distribution of individual heights capped at [0.73 times water depth](https://swanmodel.sourceforge.io/online_doc/swantech/node16.html). A second soft limit bounds exceptional crests and orbital excursions. These are local breaking estimates. The spectral solver omits downstream propagation of breaking losses. The game host adds [run-up and backwash](../../docs/engine.md#run-up-and-backwash) in a finite-volume window at the shoreline.

Chart resolution is fixed. A 1,280 m patch gives 2.5 m soundings and 5 m spacing for the slowly varying envelopes. Keep navigation channels several cells wide. Design an offshore apron along each edge, leaving the central 82% of each axis for the detailed shoreline. The outer 9% on each side blends back to the original sea. The solver uses the regional current for wave advection. Fine-scale current steering around obstacles and keel grounding belong to the host.

## Renderer contract

For frame interpolation, `GpuOcean::present(&queue, &mut encoder, &ocean, seconds)` evaluates the sea at a nonnegative offset from the latest fixed tick. Use the same offset for the hull and `Ocean::drifts_after(seconds)`. Keep presentation times monotonic to preserve the foam history. `update` is shorthand for a zero offset.

For visible gusts and rain, include `WIND_WGSL` and upload `GpuWind::new(&ocean, seconds)` at a 16-byte aligned uniform offset. `wind_at(uniform_data, local_xz)` returns the instantaneous wind vector in xy, signed fractional gust strength in z and rain in w. The uniform stores the absolute noise cell separately from its fractional displacement. This matches `Ocean::weather` after moving the chart origin. The [GPU comparison](tests/wind.rs) exercises both regional transitions and rebasing.

Create `GpuOcean::new(&device, &ocean)` once. Call `update(&queue, &mut encoder, &ocean)` once per submission before drawing, including after a scenario change. Both views are stable four-layer 256² RGBA16Float arrays with nine mip levels. Use a repeating trilinear sampler at **undeformed local** XZ divided by `LENGTHS[layer]`. Origin, current and texel centering are already included. Add tide once to the summed elevation.

| View | Components | Meaning |
| --- | --- | --- |
| `displacement()` | xyz | Displacement in metres |
| | w | Active breaking, 0–1, useful for spray |
| `surface()` | xy | Height slopes in X and Z, corrected per band for horizontal deformation |
| | z | Persistent whitecap coverage, 0–1 |
| | w | Compression, one minus the horizontal Jacobian determinant |

[Compute shaders](src/fft.wgsl) pack eight real fields into four complex channels. The [Jacobian approach to whitecaps](https://liris.cnrs.fr/Documents/Liris-5812.pdf) is extended with principal stretch, compression rate and wind-facing slope. Semi-Lagrangian transport carries foam along the current, wind and local shear. Expansion dilutes it as it decays. Mips average coverage after breaking has been evaluated.

When a chart is active, create `GpuCoast::new(&device, &waves)` and call `present(&queue, &mut encoder, &ocean, seconds)` after `waves.present` with the same offset. The [coastal pass](src/coast/coast.wgsl) uses one additional sampled 1024² RGBA16Float array with 11 mips. Layers 0–1 replace the two long-wave displacements. Layers 2–3 replace the corresponding slopes and foam. Keep the two optical bands unchanged. For each replacement, use the undeformed local position and a clamped trilinear sampler.

```wgsl
let q = (rest_xz - chart_centre_local) / chart_width;
let lod = log2(max(1., footprint_metres * 1024. / chart_width));
let local = textureSampleLevel(coast, edge, q + .5, layer, lod);
let offshore_weight = smoothstep(.41, .50, max(abs(q.x), abs(q.y)));
let value = mix(local, offshore, offshore_weight);
```

For slopes, add the derivative of the blend weight multiplied by the offshore minus local elevation. The local transform already includes compressed orbits, active breakers and persistent foam. Add the tide once. The pass allocates roughly 81 MiB on the GPU, including scratch textures. Skip it offshore and bind the tiny `GpuCoast::placeholder(&device)` if the shared render layout requires a view.

Simulation time advances independently of drawing. The GPU rebases its phases every 512 seconds to retain precision. First draws and skips over 0.45 seconds reconstruct approximate foam history with up to 19 samples over 7.6 seconds. The CPU has no dependency on that history or on GPU readback.

The incident ocean assumes deep water on a local tangent plane. Global coordinate transforms, regional weather routing and wake pressure footprints belong to the host. For replay, use the same build, seed, fixed ticks, timed forcing events, chart attachments and origin changes. Floating-point FFTs do not promise bitwise agreement across architectures.

## Verification

```sh
cargo test --release -p ocean --no-default-features
cargo test --release -p ocean -- --include-ignored --nocapture --test-threads=1
```

The second command includes GPU readback comparisons, cadence tests and performance measurements. It needs a compute-capable adapter. Timing queries run where supported.

On a Ryzen 7 9800X3D, 360 storm ticks averaged 0.073 ms per CPU field update plus 1.01 ms for 4,096 serial probes. On an RTX 4060 Ti, wave compute and mip reduction averaged 0.139 ms over 359 steady frames. The first history reconstruction took 2.39 ms. These are isolated release measurements excluding vessel integration and scene drawing.

At 7.36 seconds, seed 42, RMS height differences between the CPU and sampled GPU hull bands were 0.6 mm in calm water, 10 mm in chop, 10.5 mm in swell and 26 mm in the storm. The test includes mid-transition and 24-hour time jumps. It compares the same two bands at displaced coordinates.

A severe case combines aligned 11 m and 6 m swell packets, a 54 knot crosswind and sharpness 1.7. At 61.92 s the two hull bands agreed within 30 mm RMS over 4,096 samples. The regression follows two tracks through that crest at 60 Hz and subdivides the crest tip to check continuity. Their peak elevations reached 17.0 m and 16.7 m. The largest elevation changes over a single tick were 0.30 m and 0.24 m.

A separate rebase test moves the origin during interrupted fronts at chart coordinates tens of millions of metres from zero. Across 18,336 probes with local positions within 2 km the largest height difference from a fixed frame was 0.16 mm. GPU tests translate each of the four layers by an exact number of texels in turn, exercise fractional shifts on the others and verify that a paused round trip leaves displacement and foam unchanged.

The [coastal tests](tests/coast.rs) compare 3,969 displaced positions per frame across a tide, weather transition, rebase and presentation offset. CPU and GPU elevations agreed to 5.8 mm RMS for a single train and 22 mm in storm conditions. A synthetic headland reduced significant wave height from 4.00 m on the exposed side to 0.53 m in the lee. Reversing the train swapped the sheltered side. A planar bank test checks the phase gradient against conservation of the alongshore wavenumber, with measured crest and orbit angles within 0.5° of the predicted angles at three sea levels.

On the same hardware a simple island chart baked in 0.11 s. Attaching it cost 14 ms and retargeting the weather cost 12–18 ms per event. The charted CPU field averaged 0.43 ms per tick plus 0.21–0.28 ms for 26 serial hull probes. The coastal GPU pass added 0.55 ms median and 0.57 ms at the 99th percentile. Encoding and staging the local fields took 0.33 ms median on the CPU.
