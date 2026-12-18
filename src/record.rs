//! Offscreen trials use the window controls, clock, camera, shaders and DSP.
//! Movie samples are generated offline so clips never require an audio device.
use super::{Options, bridge::Bridge, hud::Hud};
use age_of_sail::render::{
    Renderer,
    gpu::Gpu,
    readback::{Capture, OUTPUT},
};
use anyhow::{Context, Result, ensure};
use passage::HZ;
use soundscape::Synth;
use std::{
    fs::File,
    io::{BufWriter, Seek, Write},
    path::Path,
    process::{Command, Stdio},
    time::Instant,
};

const SAMPLE_RATE: u32 = 48000;

pub fn start_tick(captain: &Bridge) -> u64 {
    (f64::from(captain.options.time) * HZ as f64).round() as u64
}

pub fn seek(captain: &mut Bridge, gpu: &Gpu, renderer: &mut Renderer) {
    advance_to(captain, gpu, renderer, start_tick(captain));
}

/// Advance by pairs of ticks so the interactive warm-up and a movie
/// export populate the same GPU histories. Only the last pair may be short.
pub fn advance_to(captain: &mut Bridge, gpu: &Gpu, renderer: &mut Renderer, stop: u64) {
    let start = start_tick(captain);
    let end = start.min(stop);
    while captain.sim.tick < end {
        let next = (captain.sim.tick + 2).min(end);
        while captain.sim.tick < next {
            captain.step();
        }
        if start - captain.sim.tick < 10 * HZ {
            renderer.warm_wake(
                gpu,
                &captain.sim,
                captain.camera.view(&captain.sim),
                captain.look,
            );
        }
    }
    if captain.sim.tick == start && captain.options.weather_panel {
        captain.open_weather();
    }
}

pub fn render(opt: Options) -> Result<()> {
    let mut captain = Bridge::new(opt.clone());
    let gpu = Gpu::new(&Gpu::instance(), None)?;
    let mut renderer = Renderer::new(&gpu, opt.size, OUTPUT, &captain.sim);
    let cap = Capture::new(&gpu.device, opt.size);
    let mut hud =
        (opt.hud || opt.chart || opt.guide || opt.rig_list || opt.forces || opt.weather_panel)
            .then(|| Hud::new(&gpu, OUTPUT));
    seek(&mut captain, &gpu, &mut renderer);
    let mut draw = |c: &Bridge, offset: f32| {
        let display = age_of_sail::Frame::new(&c.sim, offset);
        renderer.draw_frame(&gpu, display, c.camera.view_at(display), c.look, &cap.view);
        if let Some(ui) = &mut hud {
            ui.draw(&gpu, c, opt.size, &cap.view);
        }
    };
    if let Some(path) = &opt.capture {
        setup(path)?;
        for _ in 0..if opt.no_temporal { 1 } else { 9 } {
            draw(&captain, 0.);
        }
        cap.save(&gpu, path)?;
        eprintln!("Wrote {}", path.display());
    } else if let Some(path) = &opt.clip {
        setup(path)?;
        let movie = Movie::new(path, &opt)?;
        let frames = (opt.duration * opt.fps as f32).round().max(1.) as u64;
        let start = captain.sim.tick;
        let mut data = Vec::new();
        movie.record(|mut video, mut track| {
            for frame in 0..frames {
                let fps = u64::from(opt.fps);
                let tick = start + (frame * HZ) / fps;
                let subframe = (frame * HZ % fps) as f32 / fps as f32;
                while captain.sim.tick < tick {
                    if let Some(cue) = captain.step()
                        && let Some(s) = &mut track
                    {
                        s.synth.cue(cue);
                    }
                }
                draw(&captain, subframe * passage::STEP);
                cap.rgba(&gpu, &mut data)?;
                video.write_all(&data)?;
                if let Some(s) = &mut track {
                    s.write(&captain, frame + 1, opt.fps)?;
                }
            }
            Ok(())
        })?;
        eprintln!("Wrote {frames} frames to {}", path.display());
    } else if let Some(frames) = opt.benchmark {
        let mut times = Vec::with_capacity(frames as usize);
        for frame in 0..u64::from(frames) + 45 {
            let mark = Instant::now();
            captain.step();
            draw(&captain, 0.);
            gpu.wait()?;
            if frame >= 45 {
                times.push(mark.elapsed().as_secs_f64() * 1000.);
            }
        }
        times.sort_by(f64::total_cmp);
        let p = |n: usize| times[(times.len() - 1) * n / 100];
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        println!(
            "{} | {}x{} | {} ship{} | {frames} serial frames, one 60 Hz tick each, GPU completion, no readback",
            opt.scenario.id(),
            opt.size[0],
            opt.size[1],
            captain.sim.ships().len(),
            if captain.sim.ships().len() == 1 {
                ""
            } else {
                "s"
            }
        );
        println!(
            "mean {mean:.2} ms ({:.1} fps) | p50 {:.2} ms | p95 {:.2} ms | p99 {:.2} ms | worst {:.2} ms",
            1000. / mean,
            p(50),
            p(95),
            p(99),
            p(100)
        );
    }
    Ok(())
}

fn setup(path: &Path) -> Result<()> {
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    Ok(())
}

struct Track {
    synth: Synth,
    data: Vec<f32>,
    samples: u64,
    audio: BufWriter<File>,
}

impl Track {
    fn new(seed: u64) -> Result<Self> {
        Ok(Self {
            synth: Synth::new(SAMPLE_RATE, seed),
            data: Vec::new(),
            samples: 0,
            audio: BufWriter::new(tempfile::tempfile()?),
        })
    }
    fn write(&mut self, c: &Bridge, frame: u64, fps: u32) -> Result<()> {
        let until = frame * u64::from(SAMPLE_RATE) / u64::from(fps);
        self.data.resize((until - self.samples) as usize * 2, 0.);
        self.synth.update(c.sound());
        self.synth.render(&mut self.data);
        self.audio.write_all(bytemuck::cast_slice(&self.data))?;
        self.samples = until;
        Ok(())
    }
}

struct Movie<'a> {
    output: &'a Path,
    child: std::process::Child,
    video: Option<tempfile::NamedTempFile>,
    track: Option<Track>,
}

impl<'a> Movie<'a> {
    fn new(output: &'a Path, opt: &Options) -> Result<Self> {
        let [w, h] = opt.size;
        ensure!(
            w % 2 == 0 && h % 2 == 0,
            "H.264 requires even frame dimensions"
        );
        let (video, track) = if opt.silent {
            (None, None)
        } else {
            (
                Some(tempfile::Builder::new().suffix(".mp4").tempfile()?),
                Some(Track::new(opt.seed)?),
            )
        };
        let child = Command::new("ffmpeg")
            .args([
                "-loglevel",
                "error",
                "-y",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-video_size",
            ])
            .arg(format!("{w}x{h}"))
            .arg("-framerate")
            .arg(opt.fps.to_string())
            .args([
                "-i",
                "pipe:0",
                // Preserve the sRGB framebuffer and make the YUV conversion
                // explicit so HD playback does not guess a colour matrix.
                "-vf",
                concat!(
                    "scale=in_range=pc:out_range=tv:out_color_matrix=bt709:flags=lanczos+accurate_rnd,",
                    "setparams=colorspace=bt709:color_primaries=bt709:color_trc=iec61966-2-1"
                ),
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-preset",
                "fast",
                "-crf",
                "16",
                "-movflags",
                "+faststart",
            ])
            .arg(video.as_ref().map_or(output, |f| f.path()))
            .stdin(Stdio::piped())
            .spawn()
            .context("Starting FFmpeg for --clip")?;
        Ok(Self {
            output,
            child,
            video,
            track,
        })
    }
    fn record(
        mut self,
        render: impl FnOnce(std::process::ChildStdin, Option<&mut Track>) -> Result<()>,
    ) -> Result<()> {
        let stdin = self.child.stdin.take().context("FFmpeg pipe")?;
        let result = render(stdin, self.track.as_mut());
        let status = self.child.wait()?;
        result?;
        ensure!(status.success(), "FFmpeg exited with {status}");
        if let (Some(video), Some(mut track)) = (self.video, self.track) {
            track.audio.rewind()?;
            let pcm = track.audio.into_inner()?;
            let status = Command::new("ffmpeg")
                .args(["-loglevel", "error", "-y", "-i"])
                .arg(video.path())
                .args([
                    "-f",
                    if cfg!(target_endian = "little") {
                        "f32le"
                    } else {
                        "f32be"
                    },
                    "-ar",
                ])
                .arg(SAMPLE_RATE.to_string())
                .args([
                    "-ac",
                    "2",
                    "-i",
                    "pipe:0",
                    "-c:v",
                    "copy",
                    "-c:a",
                    "aac",
                    "-b:a",
                    "224k",
                    "-movflags",
                    "+faststart",
                ])
                .arg(self.output)
                .stdin(Stdio::from(pcm))
                .status()?;
            ensure!(status.success(), "Muxing audio exited with {status}");
        }
        Ok(())
    }
}
