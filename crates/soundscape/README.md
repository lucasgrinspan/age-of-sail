# Soundscape

The player ship and local weather drive one stereo mix. All sound comes from filters, damped resonances and short impulses. There are no recordings, loops or asset downloads.

## Playing and recording

`Synth::new(48_000, seed)` needs no audio device. Pass `Scene::from_ship(&ship, camera_right, weather.rain, weather.storm)` to `update` every simulation tick. Set `scene.distance` to the camera distance from midships in metres. Write one tick of stereo at 60 Hz with `render(&mut [0.0; 1_600])`, or pass any even length for variable frame counts. Equal seeds, controls and event times give identical playback within a build.

With the optional `live` feature, `Audio::open()` starts the default output device through CPAL and returns an error if unavailable. Methods `update`, `cue` and `volume` work like those on `Synth`. The callback owns all DSP state. One pending scene, the peak bow entry speed and a bit per order cross the thread boundary. Repeated identical cues within a single callback are coalesced. The renderer uses fixed storage, with 48 slots for overlapping short resonances.

- Bow entry excites a low thud and slower spray. Speed through water, vertical orbital velocity and roll rate shape the wash, bubbling and creaking.
- When a ship carries water on deck, the kinetic energy of the flow drives a panned rush towards the side carrying it. Incoming water excites a broad splash. Water escaping through scuppers and over the rail excites the thinner draining sound.
- In shallow water the host supplies `scene.shore` in distance-weighted kW of water striking the bank and `scene.shore_pan` as its energy-weighted projection onto camera right. These inputs excite a low rush with a slower decay and a brighter hiss at the crest. [The trial host](../../src/bridge.rs) derives both from the same impacts as the airborne spray.
- Apparent wind sets the level and pitch of the rigging. Camera right determines where wind and bow reach the listener. Zoom brings nearby deck sounds forward.
- Luffing and canvas movement generate soft cloth and line noise. Send `Cue::Helm`, `Cue::Canvas` or `Cue::Brace` once when giving an order.
- Local rain drives the diffuse patter and individual drops. Send `Cue::Thunder` at the arrival of thunder from a visible strike. The synth supplies the crack and decaying returns. Their stereo direction is seeded.
- A gain of 1 is nominal. Zero fades to silence. The soft output ceiling leaves at least 6 dB of sample headroom for future sound layers.

The sound design draws on [Zheng and James on bubble oscillators](https://research.cs.cornell.edu/HarmonicFluids/) and [Selfridge et al. on wind-driven tones](https://joshreiss.github.io/documents/2018/19708.pdf). The resonances and weather responses are perceptual approximations tuned for play.

## Offline audition

```sh
cargo test -p soundscape --release
cargo test -p soundscape --release --features live
cargo run -p soundscape --release --example audition -- /tmp/trials.wav
```

The example steers real vessels on the spectral ocean, making sail changes, turning and moving the listener. Its four 12-second passages measured approximately −38, −31, −32 and −26 LUFS in calm, chop, swell and storm. Peak level stayed below −12 dBFS in this run. Listening devices and individual play sessions will vary.
