# Age of Sail

A Rust ocean, rigid-body sailing engine and playable set of sea trials. A cutter, brig and frigate share the same wind and moving water. Take the helm, give a single sail to the crew, change the weather under way, or sail through a fleet of independently steered ships.

![The brig in heavy weather](docs/preview/storm.jpg)

## First run

```sh
cargo run --release -- --demo
```

This starts **The Windward Run**. Watch the brig tack, then turn downwind. Press **Enter** to take over, or steer with **A / D**. Press **0–9** for another trial. **F1** pauses and opens the trial picker. **F7** and **F8** go straight to [two close calls](#two-more-close-calls). Run `cargo run --release -- --guide` to start there. Hover over a name for a sailing tip. Click the name to sail or the triangle beside it to watch the crew. You can also click the shortcuts at the upper right. **F2** shows the loads on the hull and rig. **F3** lets you change the wind, sea and tide. In the bay, **F4** plots depths, courses and currents.

Storms include lightning and thunder. Add `--no-flash` at launch or press **N** before switching to heavy weather to turn both off. **M** mutes sound.

Use a recent Rust toolchain with the 2024 edition and a desktop GPU with compute support. Tested on Linux with Vulkan. On Debian or Ubuntu, live audio uses `pkg-config` and `libasound2-dev`. Build with `cargo run --release --no-default-features` to omit the live audio backend. The sound generator still works for movie export. FFmpeg with libx264 and AAC is only needed for movies. All ship, coast, sky and water visuals are generated in code. Sound is synthesized. The instrument lettering uses local fonts with a bundled font fallback.

## Ten sea trials

| Key | Trial | Try this |
| --- | --- | --- |
| **1** | Glasswater Bay · `calm` | Sail the cutter north between five pairs of marks. Start on 010° and allow for the tide. The lighthouse, depth over the shelf and moving shadows make the ripples easy to see. |
| **2** | The Windward Run · `chop` | Build speed for 14 seconds. Hold **A** through the wind. Repeat with **D** around the stern. Compare the speed loss and the time it takes the sails to fill. |
| **3** | Cape Meridian · `swell` | Take the frigate across the long rollers. Click 075° on the compass or watch the demo. Press **C** once for a low view from the beam. |
| **4** | Drake Passage · `storm` | The brig starts under 36% canvas. Keep steerage through two crossing seas. Leave the helm steady and press **C** three times. Look down over the starboard bow. A wave comes aboard around 30 seconds. |
| **5** | The Black Squall · `squall` | Press **Z** at the start. Wind builds after 16 seconds. Compare two passages, one holding full sail, the other reefing with **R** at 28 seconds. The front starts to clear at 70 seconds. |
| **6** | Ships of the Line · `fleet` | Thread through a formation of 72 ships. Try the survey camera. The helm, rig and water probes still run on the distant ships. |
| **7** | The Night Watch · `night` | Put the helm over at speed. Look back at the disturbed water glowing in the moonlight. |
| **8** | Across the Wake · `crossing` | Hold the starting course. A brig crosses your bow around 13 seconds. Watch the cutter climb her wake and check incident elevation in **F2**. |
| **9** | The Weather Gauge · `lee` | Keep north beside a faster frigate. As she blankets your brig, compare the gold wind arrow with the white mark for clear air. At 13 seconds, steer 336° to cross her stern. |
| **0** | The Tidal Race · `race` | Ride the last of the flood through Glasswater Bay. The stream turns against you at 45 seconds. Click the pilot chart to order a bearing, or press **Enter** to watch the cutter pass all five gates. |

| Glasswater Bay | The Windward Run |
| --- | --- |
| ![Cutter and lighthouse in shallow water](docs/preview/calm.jpg) | ![Brig sailing through chop](docs/preview/chop.jpg) |
| **Cape Meridian** | **The Night Watch** |
| ![Frigate rising over a swell](docs/preview/swell.jpg) | ![Phosphorescent wake](docs/preview/night.jpg) |

**Enter** restarts a trial under demonstration orders. The orders are ordinary helm and rig inputs. While they run, **Enter** or a helm or rig order cancels the remaining calls. Looking around and inspecting a sail leave the demo running. Default demonstrations use seed 42 and the listed hulls. Changing the ship, outfit, weather or seed changes the route.

### On deck and in the channel

| Flow over the bow | Tide at the first marks |
| --- | --- |
| ![A wave overtops the rail of the brig](docs/preview/boarding.jpg) | ![The cutter between marks streaming with the flood](docs/preview/race.jpg) |

```sh
cargo run --release -- -s storm --time 27 --camera bow --orbit -47 --elevation 24 --zoom 1.12 --forces --no-flash
cargo run --release -- -s race --demo --chart
```

In **F2**, the deck plan looks from above with the bow on the left. The brig's first big rush of water comes across the forward rail, runs around the fittings and drains away. For a much heavier boarding sea try the first command with `--ship frigate --seed 7 --time 34.5` in place of `--time 27`. Switch off the deck solver with `--deck-water false` to compare the load on the hull.

In **F4**, north is up. The white triangle points along the keel. The mint line marks an ordered heading. The gold trace is your recent track over the ground. Small arrows show water flow, and orange water is too shallow for your loaded draft. The contour lines follow the tide. A click orders a constant heading towards that point. Allow for the current and give new orders as you go. The marks lean with the stream, leaving foam on the downstream side.

### Two more close calls

| Off the village | A cutter knocked down |
| --- | --- |
| ![The cutter passes the rocks with surf on her port side](docs/preview/shore.jpg) | ![The cutter's mast enters a wave under full sail](docs/preview/knockdown.jpg) |

**F7 · Off the Rocks.** Start 36 seconds into a run towards the village. Hold 334° and listen on the port side as the tide turns. Watch the water drain between the boulders and the next wave break over them. The stock cutter clears the shoal with 82 cm of chart clearance. Press **Enter** to repeat the run at 333°. One degree changes the outcome. **F4** shows the shoal. **F2** shows chart clearance and switches to bed load when the bottom supports the hull.

**F8 · The Knockdown.** Start at 54 seconds with a cutter carrying full sail into a steep sea. Leave the crew alone for 13 seconds. Watch the mast go under and check the wet percentages on the rig list. Press **Backspace** to retry. Give the order to reef with **R** at 58 seconds on the clock, then try again at 60 seconds. The sail takes time to come in. Compare the peak mast tilt displayed under the title. The [measured runs](docs/validation.md#deliberate-overload) include the approach before you took the helm.

```sh
cargo run --release -- --drill shore
cargo run --release -- --drill knockdown --no-flash
```

**Backspace** repeats the selected start, including the chosen bearing in F7. **F5** replays the entire run from zero. **F6** saves your attempt. During preparation, **Esc** returns to the picker. Both drills use the same water, sailing orders and crew as the numbered trials.

## Giving orders

The compass rotates with the ship. Its top is the bow. Gold shows the direction the **apparent** wind comes from. Mint marks the ordered course. The wind readout below speed gives **true** wind in the patch, before ships disturb it. The arrow includes the effect of nearby rigs. In a wind shadow the readout under the trial name compares apparent speed and direction with the same ship motion in clear air. Speed in knots is forward speed through the water. Compare it with speed and direction over ground in **F2** to see current and leeway.

| Input | Order |
| --- | --- |
| **A / D** or **← / →** | Turn to port or starboard. In crew mode, tap for about 5°, or hold and release to steady on the new heading. The cutter's direct helm recentres on release. |
| **Click the compass** · **Space** · **T** | Order a heading, hold the present heading, or switch between crew and direct controls. |
| **W / S** | Make or shorten sail in 10% steps. Hold to repeat. The crew works through tiers of canvas. |
| **Z** · **R** · **X** | Set full sail, reef to 35%, or furl everything. The bars show actual and ordered area. |
| **I** · **[ / ]** | Inspect the rig. Click a sail on the ship, pick its row or cycle with the brackets. Drag **Set** to change its area and **Brace** or **Sheet** to rotate it. |
| **↑ / ↓** · **Q / E** | Change the selected sail's area by 20%, or adjust its sheet or brace. Other sails keep their orders. |
| **V** · **F** · **K** | Return one sail or the whole rig to automatic trim, or square the yards and ease the fore-and-aft sails. |
| **C** · **Home** · **drag** · **wheel** | Cycle chase, beam, deck, bow and survey views. Return to chase, look around, or zoom. |
| **Tab** · **B** · **Backspace** | Relaunch with the next hull, change outfit, or restart the current trial. Number keys restore that trial's default ship and fit. |
| **F5** · **F6** | Replay this run from the start, or save it for later. |
| **F7** · **F8** | Start the rock pass or knockdown drill. |
| **G** · **L** | Change sea state over 24 seconds or cycle the light. Setting weather takes over from any scheduled front. |
| **P** · **H** · **F11** · **Esc** | Toggle the pixel filter, instruments, fullscreen, or pause. Close the window to quit. |

**Work one sail.** Run `cargo run --release -- -s chop --rig-list --orders trials/brace.orders`. The brig holds north while the crew backs the main course, takes most of it in, then braces it around and sets it again. Watch the sign of **Drive** as the yard turns. Positive **Side** pushes to starboard. Click a different sail to compare or drag a bar to take over.

The rig dial looks down the mast with the bow up. Gold shows the air arriving at that sail, including the local gust, heel and rig motion. Ivory is the actual cloth. Mint shows your order. An order can take several seconds to execute. Click **V Auto** to give back that sheet or brace while keeping your area order. When picking sails, rigging and spars let clicks through to the nearest cloth. Use right drag to orbit without selecting anything.

**Lost way head to wind?** The rudder needs flow. When the ship moves astern, the rudder acts in reverse. Let the bow fall off, give the crew the sheets with **F**, and pick an open course. In the default chop, try 315°. With a heavy cargo, allow more room to turn.

**Outfits** change the physical blueprint. Standard carries the full rig. Trader removes the highest tier and adds 25% of the base mass spread through five holds. Ballast puts an extra 12% low in the hull. Storm carries just the working tier and 7% low ballast. Cargo shifts draft, centre of gravity and inertia.

## Make a sea

**F3** freezes the trial and edits the forecast. Drag the sliders, or use **↑ / ↓** to select, **← / →** to adjust and **Tab** to move between columns. **Page Up / Down** move ten steps. **Home / End** select the limits. **1–4** load sea presets while the panel is open. **Enter** applies the change, **Esc** or **F3** discards it. The ship stays where it was. Wind and swell bearings are *from*, current and flood bearings are *towards*.

- **Glass with a breeze.** Turn fetch and both swell heights down to zero. Leave the wind up. The water settles, the ship keeps sailing and its pressure wake stands out.
- **Crossing rollers.** Try 24 kn from 275°, 16% gusts, 75 km fetch and 65% exposure. Set 7 m at 13 s from 245° plus 2.5 m at 9 s from 010°. Turn across the first train and watch the second lift one rail.
- **Reversing stream.** In the bay, set a two-minute tidal cycle, 1 m amplitude and 2 kn flood towards 090°. Start at phase 0°. Compare the ground track with the bow heading through high water and the ebb.

Height and period sliders are linked at the steep end. Two steep wave trains can still knock a ship down. The warning is an advisory. Old swell can take longer to subside than the wind.

## Sail the same weather twice

Hold **A** through a tack. Press **C** for the waterline view and **F5** to replay the maneuver from that angle. Press **Enter** or give a new order to take over before the turn. That starts a new branch with all of the earlier orders up to that point. **F5** during a replay rewinds the same voyage. At the end the simulation continues under the last orders.

**F6** saves the current launch, physics options, elapsed ticks, helm and rig orders and any **G** or **F3** changes so far. Watch for the filename, such as `captures/chop-001.json`. Each press creates a new file. Save before changing trial or restarting. Camera, light and instruments are yours to change on the replay. Use the same build to compare runs.

```sh
cargo run --release -- --replay captures/chop-001.json --camera beam
cargo run --release -- --replay captures/chop-001.json --time 12 --duration 20 --fps 60 --clip captures/my-turn.mp4
```

### Compare the same wave

The [comparison script](scripts/compare.sh) repeats **F8** three times. Two runs add a single 35% canvas order. The third keeps full sail. The film shows the response at the same instant in each run. Watch the delay between the order and the sail reaching its new area.

![One cutter reefed early, one late, and one with the mast below horizontal](docs/preview/reef-comparison.jpg)

```sh
scripts/compare.sh
cargo run --release -- --replay captures/comparison/60.json --time 54 --camera beam --no-flash
```

The script needs Python 3 and FFmpeg with libass. It writes `captures/reef-comparison.mp4` plus the input voyages, individual shots and 100 seconds of measurements per run in `captures/comparison/`. The clock and readings update ten times a second. The peak includes every simulation tick since launch. Audio follows the full-sail run.

Use `--telemetry FILE` with any launch, demo or replay to measure the flagship without a window or GPU. Each row is a 60 Hz tick. Use `--time` and `--duration` to choose a segment. The [column guide](docs/engine.md#measuring-a-run) explains the units.

## Scripted orders, captures and benchmarks

```sh
cargo run --release -- -s calm --demo
cargo run --release -- -s chop --orders trials/irons.orders --rig-list
cargo run --release -- -s storm --ship frigate --outfit ballast --no-flash
cargo run --release -- -s fleet --fleet 512 --camera survey --zoom 2.9
cargo run --release -- -s crossing --wake-physics false
cargo run --release -- -s lee --demo --wind-shadows false
cargo run --release -- -s chop --demo --duration 60 --telemetry captures/tack.csv
cargo run --release -- -s swell --time 12 --size 2560x1440 --capture captures/swell.png
cargo run --release -- -s chop --demo --hud --time 12 --duration 24 --fps 60 --clip captures/tack.mp4
cargo run --release -- -s fleet --fleet 512 --size 1920x1080 --hud --benchmark 600
cargo run --release -- --help
```

In the `.orders` files in [trials/](trials/), each line gives elapsed seconds and an order. Time rounds to the nearest 60 Hz tick. Lines at the same tick execute in file order. Use `course 315`, `helm -1`, `canvas 70`, `sail 2 40`, `trim 2 -12`, `trim 2 auto`, `square`, `auto` or `direct on` / `direct off`. Sail numbers start at one. Angles are degrees, sail areas are percentages and helm ranges from −1 to +1. The separate launch flag `--canvas` takes a **fraction** from 0 to 1. For the brig in chop, compare [wearing](trials/wear.orders), [backing](trials/back.orders), [getting out of irons](trials/irons.orders) and [beating to windward](trials/windward.orders).

The executable enables hull-to-hull wake forces, rig-to-rig wind shadows and the flagship's deck-water solver by default. The library lets the host opt into each separately. Disabling wake forces retains visible wakes. Multi-ship launches use open water, including under the calm preset. The bay chart is a single-ship pilotage exercise.

[scripts/record.sh](scripts/record.sh) exports two versions of a one-minute 1080p60 reel with synthesized stereo sound. `sea-trials-no-flash.mp4` disables lightning and thunder. `sea-trials.mp4` includes both. [scripts/drills.sh](scripts/drills.sh) exports individual exercises without lightning. Pass any of `tack`, `brace`, `aback`, `squall`, `crossing-loads`, `lee`, `race`, `shore`, `boarding`, `frigate` or `knockdown` to record that exercise. Run `scripts/drills.sh cape gale` for two uninterrupted views near the waterline, 22 seconds at Cape Meridian and 30 seconds in Drake Passage. [scripts/stills.sh](scripts/stills.sh) produces the stills. The output directory defaults to `captures/`.

## Inside the engine

- [Architecture, host example and rendering](docs/engine.md)
- [Measured results, test commands and limits](docs/validation.md)
- [Ocean](crates/ocean/README.md) · [Vessel](crates/vessel/README.md) · [Interacting wakes](crates/passage/WAKES.md) · [Shipwright](crates/shipwright/README.md) · [Soundscape](crates/soundscape/README.md)

The playable area is a moving local sea with a double-precision chart origin. Global geography, live weather services, combat and network transport are left to the game host.
