# Interacting ship waves

The brig leaves a wave train that a cutter can cross in `Scenario::Crossing`. Run the same manoeuvre with the coupling switched off to isolate the effect. Both ships keep their original helm and sail orders.

```rust
use glam::Vec3Swizzles;
use passage::{HZ, Launch, Scenario, Simulation};

let mut sim = Simulation::new(Launch::new(Scenario::Crossing));
sim.set_wakes(true);
for _ in 0..16 * HZ {
    sim.step();
}
let p = sim.player().position.xz();
let incident = sim.wake_sample(0, p);
let total = sim.sample_water(0, p);
```

A new `Simulation` starts with coupling disabled. Call `set_wakes(true)` at launch to build each history from the first passage of its source. Repeating that call preserves the histories. Disabling releases them. A solo hull never allocates interaction grids.

- `wake_sample(target, local_xz)` sums waves from all ships except the target. Passing `usize::MAX` includes every emitter. A calm result has zero height and velocity and an upward normal.
- `sample_water(target, local_xz)` adds those waves to the ambient ocean with the tide and current counted once. The public methods accept arbitrary points, so they scan all sources. The actual force loop uses a spatial index for the hull probes.
- `sim.ocean.sample(local_xz)` continues to return the ambient sea. The separate high-resolution rendering solver receives the same waterline stamps. Adding the CPU waves a second time to its rendered displacement would double the effect.

## Model and cost

[The pressure footprint](src/wakes/footprint.rs) follows the hull pose and through-water speed. Four ambient immersion probes and the last bow impact modulate the broad hull, entry, exit and narrow stem pressures. Each stamp is projected conservatively onto a grid using a cubic B-spline. The spectral response compensates for the deposition filter in the resolved band.

[The CPU solver](src/wakes/solver.rs) evolves one current-relative Fourier patch per emitter. Each mode follows the same linear deep-water equation as [the visible field](../ocean/src/pressure.wgsl), with pressure head positive down and elevation positive up.

```text
h'' + 2γ h' + g |k| (h + p) = 0
γ = 0.024 + 0.008 |k| + 0.006 |k|²
```

The response integrates linearly changing pressure between observations. The upward velocity gives the surface potential through `φ = h' / |k|`. Its gradient supplies horizontal orbital flow. The [receiving hull](../vessel/src/hydro.rs) samples the sum of elevations, velocities and slopes at each station. Buoyancy, radiation damping, slamming, keel and rudder forces then depend on that water. Each ship excludes its own field because its drag model already includes wave-making resistance.

The patch spans 224 m, centred 38 m astern. Its lattice follows integrated current in absolute double-precision coordinates. Recentring translates stored waves by whole cells, so a change of chart origin preserves them. A sponge damps outgoing waves over the outer 14% of each side. A smooth window follows the continuous hull pose through that fringe. Old waves eventually leave the patch during a long run or a turn.

At 60 Hz the ships report pressure every eight ticks on staggered schedules. Probes still run every tick. Between observations the solver predicts elevation through cubic order and velocity through quadratic order from the latest state, using the local free-wave equations. It shares the FFT plans, frequency tables and hull templates between emitters. Nearby contributions are accumulated in ship index order across worker counts.

| Ships at launch | Grid per emitter | Cell width | Persistent grid storage at top of range |
| --- | --- | --- | --- |
| 2–512 | 112² | 2.00 m | 122.5 MiB |
| 513–1,024 | 96² | 2.33 m | 180 MiB |
| 1,025–2,048 | 72² | 3.11 m | 202.5 MiB |
| 2,049–4,096 | 56² | 4.00 m | 245 MiB |

The table covers five f32 values per cell. Shared plans, scratch space, profiles and neighbour lists are additional. Resolution depends only on fleet size. For replay, use the same fleet, tick rate, seed, coupling changes, initial conditions and input sequence.

### Limits

These are hull-scale waves in deep water. The 2 m lattice smoothly filters wavelengths approaching 4.4 m, including the 2.6 m transverse train from a cutter moving at 2 m/s. Larger fleets filter more short waves. The pressure-source model omits viscous wash, reflections, breaking-wave impact between hulls and a fully coupled pressure boundary solve. The shorter moving domain and lower cadence also produce differences from the visible field. No camera, renderer, graphics driver or texture readback is needed for simulation.

## Verification

```sh
cargo test --release -p passage --lib wakes
cargo test --release -p passage --test wakes
cargo run --release -p passage --example wakes
cargo run --release -p passage --example wakes -- 512 120 fleet 42
cargo test --release -p passage --features wake-reference --test wake_gpu -- --ignored --nocapture
```

The example compares two complete fixed-tick simulations. It includes stamp generation, gravity waves, pilot decisions, all hull probes and body integration. It times setup separately. The optional GPU test samples the continuous pressure footprint on a 1024² grid for the brig alone and uses the same GPU solver as the renderer. It follows the active cutter and brig through a chart-origin change, independent of the camera.

A 20-second crossing with seed 42 produced peak changes of 0.149 m in heave, 1.10° in roll and 1.25° in pitch compared with the ambient-only control. Repeating the crossing with three seeds and moving the chart origin during the manoeuvre kept the ship within 0.2 mm of its position in a fixed frame.

| Comparison against GPU | Samples | Elevation RMS error | Vertical velocity RMS error | Height correlation |
| --- | ---: | ---: | ---: | ---: |
| 1.5–4.5 m outside the brig's beam | 24,600 | 3.77 cm | 0.131 m/s | 0.982 |
| 25–105 m astern | 102,500 | 2.51 cm | 0.095 m/s | 0.972 |
| Along the cutter's track | 60 | 2.58 cm | 0.106 m/s | 0.980 |

The independent constant-speed trial measured a transverse wavelength of 32.9 m behind a 7 m/s brig. Linear theory predicts 31.4 m. The finite-width source shifts the near-field crossings. A separate 10 m/s trial follows a fixed parcel through the absorbing fringe at all four resolutions and checks that leaving waves do not reappear at the opposite edge.
