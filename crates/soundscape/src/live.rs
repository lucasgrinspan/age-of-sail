//! Real-time transport. Only the callback owns the DSP state. A single-slot
//! mailbox carries the latest controls, so slow rendering cannot build up lag.

use super::{Cue, Scene};
#[cfg(feature = "live")]
use {
    super::Synth,
    cpal::{
        FromSample, SampleFormat, SizedSample,
        traits::{DeviceTrait, HostTrait, StreamTrait},
    },
    crossbeam_queue::ArrayQueue,
    std::sync::{
        Arc,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
};

/// Optional output stream. Drop to close the device.
pub struct Audio {
    #[cfg(feature = "live")]
    _stream: cpal::Stream,
    #[cfg(feature = "live")]
    controls: Arc<Mailbox>,
    #[cfg(not(feature = "live"))]
    _disabled: (),
}

#[cfg(not(feature = "live"))]
impl Audio {
    /// Without the `live` feature only the offline [crate::Synth] is available.
    pub fn open() -> Result<Self, String> {
        Err("live sound was disabled at build time".into())
    }
    pub fn update(&self, _scene: Scene) {}
    pub fn cue(&self, _cue: Cue) {}
    pub fn volume(&self, _gain: f32) {}
}

#[cfg(feature = "live")]
struct Mailbox {
    scene: ArrayQueue<Scene>,
    peak: AtomicU32,
    cues: AtomicU32,
    volume: AtomicU32,
}

#[cfg(feature = "live")]
impl Audio {
    /// Use the default output device and its native sample rate.
    pub fn open() -> Result<Self, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no audio output device")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        let format = config.sample_format();
        let config = config.into();
        match format {
            SampleFormat::F32 => Self::stream::<f32>(device, config),
            SampleFormat::I16 => Self::stream::<i16>(device, config),
            SampleFormat::U16 => Self::stream::<u16>(device, config),
            SampleFormat::I24 => Self::stream::<cpal::I24>(device, config),
            SampleFormat::U24 => Self::stream::<cpal::U24>(device, config),
            SampleFormat::I32 => Self::stream::<i32>(device, config),
            SampleFormat::U32 => Self::stream::<u32>(device, config),
            SampleFormat::F64 => Self::stream::<f64>(device, config),
            SampleFormat::I8 => Self::stream::<i8>(device, config),
            SampleFormat::U8 => Self::stream::<u8>(device, config),
            SampleFormat::I64 => Self::stream::<i64>(device, config),
            SampleFormat::U64 => Self::stream::<u64>(device, config),
            _ => Err(format!("unsupported output format {format}")),
        }
    }

    fn stream<T: SizedSample + FromSample<f32>>(
        device: cpal::Device,
        config: cpal::StreamConfig,
    ) -> Result<Self, String> {
        let channels = config.channels as usize;
        if channels == 0 || !(8_000..=384_000).contains(&config.sample_rate) {
            return Err(format!("unsupported output configuration {config:?}"));
        }
        let controls = Arc::new(Mailbox {
            scene: ArrayQueue::new(1),
            peak: AtomicU32::new(0),
            cues: AtomicU32::new(0),
            volume: AtomicU32::new(1_f32.to_bits()),
        });
        let inbox = controls.clone();
        let mut synth = Synth::new(config.sample_rate, 0x7361_696c);
        let callback = move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            if let Some(mut scene) = inbox.scene.pop() {
                scene.impact = scene
                    .impact
                    .max(f32::from_bits(inbox.peak.swap(0, Relaxed)));
                synth.update(scene);
            }
            let cues = inbox.cues.swap(0, Relaxed);
            for cue in [Cue::Helm, Cue::Canvas, Cue::Brace, Cue::Thunder] {
                if cues & (1 << cue as u32) != 0 {
                    synth.cue(cue);
                }
            }
            synth.volume(f32::from_bits(inbox.volume.load(Relaxed)));
            for frame in data.chunks_exact_mut(channels) {
                let [l, r] = synth.frame();
                if channels == 1 {
                    frame[0] = T::from_sample((l + r) * 0.5);
                } else {
                    frame[0] = T::from_sample(l);
                    frame[1] = T::from_sample(r);
                    frame[2..].fill(T::EQUILIBRIUM);
                }
            }
        };
        let stream = device
            .build_output_stream(
                &config,
                callback,
                |err| eprintln!("Audio stream failed ({err})"),
                None,
            )
            .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            _stream: stream,
            controls,
        })
    }

    /// Publish the latest local conditions from the simulation thread.
    pub fn update(&self, scene: Scene) {
        // Unsigned bits sort positive finite floats in numeric order.
        // A quiet tick must not erase a slam before the callback sees it.
        if scene.impact > 0. && scene.impact.is_finite() {
            self.controls
                .peak
                .fetch_max(scene.impact.to_bits(), Relaxed);
        }
        self.controls.scene.force_push(scene);
    }

    /// Repeats of the same order in one device buffer are coalesced.
    pub fn cue(&self, cue: Cue) {
        self.controls.cues.fetch_or(1 << cue as u32, Relaxed);
    }

    /// Set the master gain between 0 and 1.
    pub fn volume(&self, gain: f32) {
        self.controls.volume.store(gain.to_bits(), Relaxed);
    }
}
