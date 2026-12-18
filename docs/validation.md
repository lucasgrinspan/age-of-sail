# Sea trial results

These measurements are for the game presets. They describe a fast-handling sailing game, with intentionally high accelerations and powerful rudders. They do not predict the performance or safety of a real vessel.

## Reproduce the checks

Run from the workspace root. The full release suite includes long simulations, GPU comparisons and tests normally skipped by Cargo. Allow a few minutes. The graphics tests require a compute-capable adapter.

```sh
cargo fmt --all --check
cargo clippy --workspace --release --all-targets --all-features -- -D warnings
cargo check --release --no-default-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps
cargo test --workspace
cargo test --release --workspace --all-features -- --include-ignored --test-threads=1 --nocapture
```

For the measured runs, use an otherwise idle machine. The scripts build release binaries. They do not require a window or an audio device.

```sh
scripts/measure.sh fleet
scripts/measure.sh render
scripts/measure.sh scale
```

## Handling and balance

In **The Windward Run** the stock brig starts north. A short **D** tap asks the helmsman for about 5½°. In the [input test](../src/bridge.rs), holding it for 0.1, 1 or 2 seconds gave turns of roughly 6°, 12° or 33° three seconds after release. Sustained helm uses the rudder's actual angle and flow. Starting a full turn 14 s into the run takes about 17 s through the bow and 11 s through the stern. The loss of way happens without a manoeuvre mode. In [back.orders](../trials/back.orders) the yards are squared at 20 s. The vessel loses almost all forward speed before she starts moving astern.

For reproducible polars, acceleration from rest, turning diameter and minimum headway, run `cargo run -p vessel --release --example trials -- 10 1`. That uses flat water, a 10 m/s breeze and full sail. Compare with the route in the [chop demonstration](../trials/chop.orders) under waves, current, crew slew limits and changing apparent wind.

[One yard](../trials/brace.orders) can be put aback without losing every sail on the rig. The helm holds north in this exercise. Values are for the main course alone. Positive drive acts forward along the inclined keel.

| Elapsed | Order being held | Exposed | Drive |
| ---: | --- | ---: | ---: |
| 8 s | Brace −38° | 100% | +8.12 kN |
| 13 s | Brace +46° | 100% | −4.72 kN |
| 18 s | Brace +46° | 24% | −1.07 kN |
| 22 s | Crew trim | 24% | +2.25 kN |
| 27 s | Crew trim | 100% | +8.01 kN |

The [voyage test](../src/bridge/replay_tests.rs) writes a run with a custom launch, a held brace, two trim calls on one tick and an interrupted forecast. Playback with a different view and instrumentation matched the two ships' poses, velocities, canvas, sail forces and deck volumes at all 1,220 ticks. Taking the helm at tick 245 changed the route. A second replay matched the new endpoint.

In **The Black Squall**, the [paired handling test](../crates/passage/tests/handling.rs) starts with full sail. One ship shortens to 35% at 28 s. From 42 to 70 s, mean absolute heel falls from 33.8° to 15.8° and mean forward speed through the water goes from 12.86 to 11.52 m/s. The test also checks sternway recovery, progress to windward and the effects of rig and cargo changes.

### Local gusts

The [rig balance tests](../crates/passage/tests/gusts.rs) compare the actual sails with a copy of the same ship, starting each step with the same attitude and orders but using a single midships breeze. Each run lasts 90 seconds. The percentage columns give the RMS difference divided by the reference RMS. A small change in total force can still have a large effect on the turning moment when the fore and aft sails pull in different directions.

| Trial | Largest difference from midships wind | Sail force change | Yaw moment change |
| --- | ---: | ---: | ---: |
| Chop | 0.81 m/s | 1.35% | 13.59% |
| Swell | 0.66 m/s | 1.49% | 12.07% |
| Squall | 3.54 m/s | 5.49% | 13.42% |
| Storm | 3.30 m/s | 4.19% | 7.83% |

## Motion and water

The [16,384-point check](../crates/passage/tests/extremes.rs) uses four standard deviations of the **offshore hull-scale** elevation at 21.47 s, seed 42. This is a significant height estimate. The maximum single wave and the excursion at a moving hull are different quantities. The Cape Meridian trial has a heavier swell than the library's general-purpose swell setting. The inshore chart further changes the water in the two pilotage trials.

| Trial water | Significant height | Peak absolute roll in the helm endurance test |
| --- | ---: | --- |
| Glasswater Bay | 0.046 m | — |
| The Windward Run | 1.386 m | — |
| Cape Meridian | 10.579 m | Cutter 34.73°, brig 40.44°, frigate 28.90° |
| Drake Passage | 11.803 m | Cutter 71.33°, brig 59.84°, frigate 51.95° |

The helm endurance test covers 96 five-minute runs across three hulls, four outfits, four seeds and two heavy seas. It varies helm, hoist and trim. It exercises the underlying hull and rig without the optional deck solver. A separate [beam swell test](../crates/vessel/tests/seakeeping.rs) drives all six axes with no wind or orders.

- [CPU and GPU](../crates/ocean/tests/gpu.rs) compare the same two gravity bands at common locations. The GPU's shorter bands, foam, airborne sheets and fine spray add visual detail. At a steep crest the horizontal map can become hard to invert. A [regression](../crates/ocean/src/physics.rs) exercises a 17 m crest where a branch change once caused a jump.
- The [local lighting grid](../src/render/water/horizon/tests.rs) was compared with the hull sampler at 18,395 points across five seas at 16 s, outside the flagship's own pressure footprint. Including fine ripples, RMS height differences ranged from 0.7 mm in calm water to 46.1 mm in the storm. Against a 25 cm step reference over the same grid, mean absolute error in the blocked fraction of sunlight was 0.0043 in swell and 0.0028 in storm.
- The [airborne water test](../src/render/weather/tests.rs) varies presentation from 20 to 120 Hz and checks droplet continuity when light and camera change. Mean integrated optical depth varied by about 2% across the four sampling rates. The brightest and darkest pixels can still move between frames as drops cross the line of sight.
- [Water carried on deck](../crates/passage/tests/boarding.rs) is checked by integrating inflow minus outflow, comparing the result with stored volume and comparing the loaded hull with a separate dry run. The storm brig, seed 42, carries a peak of 4.21 m³ at 29.77 s. The frigate, seed 7, carries 25.10 m³ at 37.12 s. The impulses change the ship's velocity and rotation. Water below the weather deck, structural failure and sinking are outside the model.
- [Across the Wake](../crates/passage/tests/wake_gpu.rs) compares the per-ship wake histories against a high-resolution GPU pressure run. [The wake notes](../crates/passage/WAKES.md) give probe errors, memory scaling and a paired test. In [The Weather Gauge](../crates/passage/tests/air.rs), wind loss and deflection reach the leeward ship with a delay. Running `cargo run -p passage --release --example lee` reports the change at each rig and the effect of different course orders.
- [The chart](../crates/passage/tests/chart.rs), [coastal transformation](../crates/ocean/tests/coast.rs) and [pilotage](../crates/passage/tests/harbor.rs) are tested separately. The automatic runs pass all five pairs of marks. The race changes from flood to ebb 45 s after launch. The course orders are bearings. No constraint keeps the cutter in the channel.

### Surf and grounding

- [Shoreline flux tests](../crates/passage/src/surf/solver.rs) check still water on a slope and a moving wet line in a parabolic basin. Halving the cell size from 1.25 m to 0.625 m to 0.3125 m reduced the maximum centroid error from 1.25 m to 0.60 m to 0.29 m. The amplitude is 9 m. The relative change in water volume stayed below 0.000006.
- In the race, the [GPU waterline test](../src/render/water/horizon/tests.rs) checked 428 points within a metre of the tidal contour near the eastern shore. Run-up changed the predicted surface by 20.4 cm RMS against the spectral field alone. The GPU height including fine ripples differed from the hull sampler by 8.9 mm RMS.
- [Course 334°](../src/render/weather/tests.rs) cleared the rocks with a minimum of 0.82 m of chart clearance. In the [F7 comparison](../src/bridge/drill_tests.rs), changing the initial order by one degree to 333° caused contact at 45.60 s on both attempts. Contact is taken from the hull and shoreline constraints. Chart clearance is an estimate based on draft, tide and the shape of the coast.
- On 334°, at 42.5 s the grid estimated 62 kW of water striking the bank. By 47 s this had fallen to 2.1 kW. The corresponding spray draws sampled 20,440 and 1,343 of 40,960 possible sources. Across the four checks the mean birth positions stayed within 0.4 m of the energy-weighted impact centres, including after a change of chart origin.
- [All 42,660 facets](../crates/passage/src/bay/rocks.rs) were checked at their centroids against the rock geometry used for soundings. The worst vertical difference was 2 mm. Under a level [dry support test](../crates/vessel/src/support.rs), the keel supported the weight of each hull with 18% added cargo without developing a list. On the [sand bank](../crates/passage/tests/harbor.rs), the bottom carried 36.9% of the frigate's weight before the tide lifted her clear. At 330° in the race the cutter touched at 42.27 s, stopped and then worked free, moving 24.5 m from the stranding point by 76 s.

### Deliberate overload

The [weather stress tests](../src/forecast/stress.rs) include short, steep, crossing wave trains. In 4,800 single-front cases, 36 crossed 90° of roll at least once. In 3,456 cases with an interrupted forecast, five did. All finished finite and below 90°. Very steep seas can roll a ship over or send the bow nearly vertical. The model has no damage or persistent flooding and should not be interpreted as a capsize survival model.

The [knockdown replay](../trials/knockdown.json), available with **F8**, supplies ordinary orders and an editable weather change to the cutter. Each comparison lasts 100 s. The tilt is the angle between the mast and world vertical. Maximum tilt, immersed canvas, water force on the cloth and water on deck can occur at different times. The 45.1° maximum with the early reef occurs before the order.

| Order | Maximum tilt | Wet canvas | Water force on cloth | Deck volume |
| --- | ---: | ---: | ---: | ---: |
| Full sail | 97.5° | 162.4 m² | 318.6 kN | 9.03 m³ |
| Reef at 58 s | 45.1° | 0 | 0 | 4.45 m³ |
| Reef at 60 s | 64.0° | 16.8 m² | 177.3 kN | 11.25 m³ |
| Full sail, deck solver off | 111.3° | 133.9 m² | 334.0 kN | 0 |

The [synchronized film](../scripts/compare.sh) and [CSV measurements](engine.md#measuring-a-run) use three runs with the deck solver on. The 58 s intervention first changed the trace at tick 3,481. The 60 s intervention first changed it at tick 3,601. The earlier rows matched the corresponding full-sail run. The crew reached 35% set at ticks 3,560 and 3,680 respectively, 1.33 seconds after either order.

## Fleet and frame budget

The test machine ran Linux on a Ryzen 7 9800X3D with 16 worker threads and an 8 GB NVIDIA GeForce RTX 4060 Ti using Vulkan. The driver reported 620.73.04. Builds used Rust 1.100.1 in release mode. These timings are local measurements. Window presentation, vertical sync and other machines can change the result.

The [simulation log](fleet-trials.txt) reports per-tick wall time and waterline box clearance after contact resolution. Each hull still gets rigid-body integration and sail forces at 60 Hz. The lookouts plan at 10 Hz. Beyond 260 m the waterplane uses six probes instead of fourteen. The [scaling log](scale-trials.txt) includes the larger fleets, using lower-resolution interaction wakes. Close approaches have finite collision proxies. Spar and rope collisions are omitted.

Fourteen runs with 128 to 512 ships covered 71,884,800 individual ship updates. The three larger runs added 43,315,200 updates. Across the combined 115,200,000 updates, no pair of waterline boxes overlapped at the end of a tick after contact resolution. The closest gap was 0.28 m, between ships 245 and 231 at 292.93 s in the five-minute Drake Passage run. With seed 7 in the 512-ship storm, cutter 467 reached 89.5° of roll at 69.88 s. In the ten-minute 512-ship formation run the final median station error was 2.6 m and the 95th percentile was 7.3 m.

| Ships | Trial and seed | Seconds | Mean tick | p99 | Worst | Minimum gap |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 512 | Fleet · 42 | 360 | 1.75 ms | 2.31 ms | 4.43 ms | 9.91 m |
| 128 | Storm · 42 | 180 | 0.71 ms | 0.97 ms | 1.56 ms | 0.43 m |
| 512 | Storm · 42 | 300 | 1.76 ms | 2.35 ms | 4.88 ms | 0.28 m |
| 512 | Fleet · 7 | 600 | 1.79 ms | 2.37 ms | 8.66 ms | 6.92 m |
| 512 | Fleet crossing · 42 | 180 | 1.75 ms | 2.32 ms | 7.35 ms | 0.34 m |
| 1,024 | Fleet · 12 | 75 | 2.63 ms | 3.51 ms | 5.25 ms | 12.55 m |
| 2,048 | Fleet crossing · 42 | 85 | 3.46 ms | 4.50 ms | 6.30 ms | 0.34 m |
| 4,096 | Fleet · 73 | 115 | 5.95 ms | 8.01 ms | 10.15 ms | 15.16 m |

The [frame log](render-trials.txt) measures one 60 Hz tick plus a complete offscreen draw, submission and GPU completion wait. It includes instruments and excludes recording, readback and display presentation. Each entry has 45 warm-up frames and 600 measurements. The frame budget for 60 Hz is 16.67 ms.

| View | Output | Ships | Mean frame | p99 | Worst |
| --- | ---: | ---: | ---: | ---: | ---: |
| Calm | 1920 × 1080 | 1 | 8.55 ms | 9.11 ms | 9.52 ms |
| Chop | 1920 × 1080 | 1 | 5.70 ms | 6.23 ms | 7.07 ms |
| Swell | 1920 × 1080 | 1 | 6.18 ms | 6.64 ms | 7.27 ms |
| Storm | 1920 × 1080 | 1 | 6.40 ms | 7.47 ms | 7.55 ms |
| Night | 1920 × 1080 | 1 | 5.58 ms | 6.08 ms | 6.14 ms |
| Crossing | 1920 × 1080 | 2 | 5.53 ms | 6.10 ms | 6.43 ms |
| Lee | 1920 × 1080 | 2 | 6.37 ms | 6.90 ms | 7.11 ms |
| Race with chart | 1920 × 1080 | 1 | 9.94 ms | 10.41 ms | 10.72 ms |
| Race by the rocks | 1920 × 1080 | 1 | 10.52 ms | 11.10 ms | 11.88 ms |
| Storm from the bow | 1920 × 1080 | 1 | 5.88 ms | 6.60 ms | 7.30 ms |
| Fleet | 1920 × 1080 | 72 | 7.76 ms | 8.32 ms | 9.07 ms |
| Fleet | 1920 × 1080 | 512 | 9.04 ms | 9.60 ms | 10.26 ms |
| Fleet, coupling and deck off | 1920 × 1080 | 512 | 7.69 ms | 8.36 ms | 8.94 ms |
| Fleet, wide survey | 1920 × 1080 | 512 | 8.96 ms | 9.48 ms | 10.31 ms |
| Storm | 1920 × 1080 | 512 | 9.09 ms | 10.31 ms | 11.08 ms |
| Fleet | 1920 × 1080 | 1,024 | 10.07 ms | 10.84 ms | 11.41 ms |
| Fleet | 1920 × 1080 | 2,048 | 11.25 ms | 12.30 ms | 13.29 ms |
| Fleet | 1920 × 1080 | 4,096 | 14.42 ms | 16.48 ms | 18.70 ms |
| Fleet, wide survey | 1920 × 1080 | 4,096 | 14.60 ms | 17.00 ms | 18.75 ms |
| Storm | 2560 × 1440 | 1 | 8.16 ms | 9.30 ms | 10.19 ms |
| Storm | 3840 × 2160 | 1 | 12.99 ms | 15.25 ms | 15.51 ms |
| Storm through spray | 3840 × 2160 | 1 | 10.41 ms | 13.65 ms | 13.86 ms |

At 4,096 ships the 99th percentile in the wide view and the maximum in both views exceed the 60 Hz budget. Ship counts include the entire simulated fleet. The renderer culls off-screen hulls and changes detail with distance. A wide survey still shows only part of a 4,096-ship column. With coupling and deck off, ships retain their own sail forces and response to waves, and the GPU still draws their wakes.

## Looking at the output

```sh
scripts/stills.sh
scripts/record.sh
scripts/drills.sh
scripts/compare.sh
scripts/previews.sh
scripts/motion.py
```

The [stills](../scripts/stills.sh) cover the ten trials, sailing instruments, weather controls, the coarse pixel filter, two boarding seas, the close pass off the village and a knockdown. The [one-minute reel](../scripts/record.sh) has separate versions with and without lightning. The [longer drills](../scripts/drills.sh) all disable flashes. Each uses the same renderer, fixed ticks, ordinary orders and procedural audio as the game window. A seek rebuilds local fluid histories over the preceding ten seconds. Earlier remnants and screen-space temporal history can differ from uninterrupted play.

The [motion check](../scripts/motion.py) decodes the exported clips with FFmpeg. It checks for missed timestamps and identical luma frames, skips the reel's intentional cuts and reports the largest jump relative to a local median. A jump is a prompt to inspect the footage. Lightning also registers.

A frame-by-frame check of the 30-second `gale` recording found a breaking sheet intersecting the waterline camera near 8 s. The largest mean absolute difference in luma between successive frames fell from 33.72 to 8.16 after the [near-camera scattering change](engine.md#breaking-lips), with a median of 2.76. These are 8-bit video levels after area reduction to 320 × 180. The [regression test](../src/render/weather/tests.rs) follows the crossing at 20, 30, 60 and 120 Hz, measures frame changes on the uncompressed image, and checks that the water still passes the lens. At 60 Hz a parcel passed 14 cm away. Integrated optical depth along the central ray varied between 0.0626 and 0.0674 seconds across the four rates.

Visual checks included deck, beam and following cameras at multiple frame rates, turns across both wind directions, storm impacts, underwater colour in the bay, moonlight and fleets. The [GPU regressions](../tests/render.rs) cover all ten trials and five cameras, resizing, changes of light, paused rebase and clearing a wet deck. Other tests follow individual parcels of [bow spray](../src/render/entry/tests.rs), check [breakers](../src/render/breakers/tests.rs) across a chart shift, and compare [batched and individual rig drawing](../src/render/models.rs). The native window was also exercised under Xvfb with keyboard, mouse, resizing, pause, the chart and both adjustment panels.

## What the checks leave open

- Local coordinates translate in a single tangent frame. Global weather evolution, moving between tangent planes and persistence are responsibilities of a future host.
- Wake and wind histories are bounded approximations. The governing equations for the [open sea, near shore, deck and hull](engine.md) have different scales and domains. There is no continuous three-dimensional fluid solve.
- Temporal reconstruction, sampled reflections and transparent spray can soften rapidly moving edges. At very high tilt a deck camera can meet the sea. Sail cuts and the clearances built into the three stock rigs reduce intersections. Arbitrary custom yards and extreme trim combinations can still intersect.
- Playback is checked on the same build. Cross-platform lockstep, authoritative networking, fleet tactics and combat are outside these trials. No frame-time guarantee is implied for a complete game.
