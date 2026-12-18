//! Native host. This is the only place that consults wall time for gameplay.
use super::{Options, bridge::Bridge, hud::Hud};
use age_of_sail::render::{Renderer, gpu::Gpu};
use anyhow::{Context, Result};
use glam::Vec2;
use passage::HZ;
use soundscape::Audio;
use std::{sync::Arc, time::Instant};
use wgpu::{CurrentSurfaceTexture, PresentMode, Surface, SurfaceConfiguration};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorIcon, Fullscreen, Window, WindowId},
};

pub fn run(options: Options) -> Result<()> {
    let event_loop = EventLoop::new()?;
    let mut app = App {
        options,
        game: None,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    if let Some(err) = app.error {
        return Err(err);
    }
    Ok(())
}

struct App {
    options: Options,
    game: Option<Game>,
    error: Option<anyhow::Error>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.game.is_none() {
            match Game::new(self.options.clone(), el) {
                Ok(game) => self.game = Some(game),
                Err(e) => {
                    self.error = Some(e);
                    el.exit();
                }
            }
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let Some(game) = self.game.as_mut()
            && let Err(e) = game.event(el, event)
        {
            self.error = Some(e);
            el.exit();
        }
    }
}

#[derive(Clone, Copy)]
enum Drag {
    Camera(MouseButton),
    Sail(super::hud::SailDrag),
}

struct Game {
    window: Arc<Window>,
    gpu: Gpu,
    surface: Surface<'static>,
    config: SurfaceConfiguration,
    renderer: Renderer,
    hud: Hud,
    captain: Bridge,
    audio: Option<Audio>,
    drag: Option<Drag>,
    cursor: Option<Vec2>,
    clock: Instant,
    debt: f64,
    frames: u64,
    settling: u8,
    hidden: bool,
    focused: bool,
}

fn open_audio() -> Option<Audio> {
    Audio::open()
        .map_err(|e| eprintln!("Continuing without sound · {e}"))
        .ok()
}

impl Game {
    fn new(options: Options, el: &ActiveEventLoop) -> Result<Self> {
        let [w, h] = options.size;
        let window = Arc::new(
            el.create_window(
                Window::default_attributes()
                    .with_inner_size(PhysicalSize::new(w, h))
                    .with_min_inner_size(LogicalSize::new(640., 360.))
                    .with_title("Age of Sail   ·   Sea trials"),
            )?,
        );
        let instance = Gpu::instance();
        let surface = instance.create_surface(window.clone())?;
        let gpu = Gpu::new(&instance, Some(&surface))?;
        let size = window.inner_size();
        let (w, h) = (size.width.max(1), size.height.max(1));
        let mut config = surface
            .get_default_config(&gpu.adapter, w, h)
            .context("Incompatible display")?;
        config.format = surface
            .get_capabilities(&gpu.adapter)
            .formats
            .into_iter()
            .find(|format| format.is_srgb())
            .context("This display needs an sRGB surface")?;
        config.present_mode = PresentMode::AutoVsync;
        surface.configure(&gpu.device, &config);
        let mut captain = Bridge::new(options);
        let mut renderer = Renderer::new(&gpu, [w, h], config.format, &captain.sim);
        if captain.options.drill.is_none()
            || captain.help
            || super::record::start_tick(&captain) == 0
        {
            super::record::seek(&mut captain, &gpu, &mut renderer);
        }
        let hud = Hud::new(&gpu, config.format);
        let audio = if captain.muted { None } else { open_audio() };
        if let Some(a) = &audio {
            if captain.sim.tick < super::record::start_tick(&captain) {
                a.volume(0.);
            }
            a.update(captain.sound());
        }
        window.request_redraw();
        Ok(Self {
            window,
            gpu,
            surface,
            config,
            renderer,
            hud,
            captain,
            audio,
            drag: None,
            cursor: None,
            clock: Instant::now(),
            debt: 0.,
            frames: 0,
            settling: 16,
            hidden: false,
            focused: true,
        })
    }
    fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 {
            return;
        }
        self.drag = None;
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.gpu.device, &self.config);
        self.renderer
            .resize(&self.gpu.device, [size.width, size.height]);
        self.clock = Instant::now();
        self.window.request_redraw();
    }
    fn preparing(&self) -> bool {
        self.captain.options.drill.is_some()
            && self.captain.sim.tick < super::record::start_tick(&self.captain)
    }
    fn sync_volume(&self) {
        if let Some(a) = &self.audio {
            a.volume(
                if self.captain.muted || !self.focused || self.hidden || self.preparing() {
                    0.
                } else if self.captain.stopped() {
                    0.13
                } else {
                    1.
                },
            );
        }
    }
    fn respond(&mut self, effect: super::bridge::Outcome) {
        if effect.restart {
            self.drag = None;
            self.renderer.reset();
            self.clock = Instant::now();
            self.debt = 0.;
        }
        if effect.mute && !self.captain.muted && self.audio.is_none() {
            self.audio = open_audio();
            if self.audio.is_none() {
                self.captain.muted = true;
                self.captain.announce("Audio unavailable");
            }
        }
        if let (Some(a), Some(cue)) = (&self.audio, effect.cue) {
            a.cue(cue);
        }
        self.sync_volume();
    }
    fn event(&mut self, el: &ActiveEventLoop, event: WindowEvent) -> Result<()> {
        let was_stopped = self.captain.stopped();
        if self.preparing() {
            match &event {
                WindowEvent::KeyboardInput { event, .. }
                    if event.state == ElementState::Pressed
                        && matches!(
                            event.physical_key,
                            PhysicalKey::Code(KeyCode::Escape | KeyCode::F1)
                        ) =>
                {
                    // Return to the picker at the tick we reached.
                    self.captain.options.time = 0.;
                    self.captain.clear_keys();
                    self.captain.help = true;
                    self.sync_volume();
                    self.settling = 16;
                    self.window.request_redraw();
                    return Ok(());
                }
                WindowEvent::KeyboardInput { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. } => return Ok(()),
                _ => {}
            }
        }
        // Once a paused frame has converged, wake the renderer on actual
        // interaction. Plain cursor motion does not affect the scene.
        let changed = match &event {
            WindowEvent::KeyboardInput { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::Resized(_)
            | WindowEvent::Occluded(false) => true,
            WindowEvent::CursorMoved { .. } => {
                self.drag.is_some() || self.captain.weather.as_ref().is_some_and(|w| w.dragging)
            }
            _ => false,
        };
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => el.exit(),
            WindowEvent::Resized(size) => self.resize(size),
            WindowEvent::Occluded(hidden) => {
                self.hidden = hidden;
                self.sync_volume();
                self.clock = Instant::now();
                if !hidden {
                    self.window.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                if !focused {
                    if let Some(weather) = &mut self.captain.weather {
                        weather.dragging = false;
                    }
                    self.captain.clear_keys();
                    self.drag = None;
                    self.cursor = None;
                }
                self.sync_volume();
                self.clock = Instant::now();
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if !event.repeat
                || (self.captain.weather.is_some()
                    && matches!(
                        event.physical_key,
                        PhysicalKey::Code(
                            KeyCode::ArrowLeft
                                | KeyCode::ArrowRight
                                | KeyCode::ArrowUp
                                | KeyCode::ArrowDown
                                | KeyCode::PageUp
                                | KeyCode::PageDown
                        )
                    )) =>
            {
                if let PhysicalKey::Code(code) = event.physical_key {
                    let down = event.state == ElementState::Pressed;
                    // Retire any sail grab before relaunch, selection change,
                    // or opening another panel over the rig.
                    if down && matches!(self.drag, Some(Drag::Sail(_))) {
                        self.drag = None;
                    }
                    if down && code == KeyCode::F11 {
                        let next = self
                            .window
                            .fullscreen()
                            .is_none()
                            .then_some(Fullscreen::Borderless(None));
                        self.window.set_fullscreen(next);
                    } else {
                        let effect = self.captain.key(code, down);
                        self.respond(effect);
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = Vec2::new(position.x as f32, position.y as f32);
                let last = self.cursor.replace(p);
                if self.captain.weather.is_some() {
                    self.hud.drag_weather(&mut self.captain, p);
                } else if !self.captain.help {
                    match self.drag {
                        Some(Drag::Sail(grab)) => grab.update(&mut self.captain, p.x),
                        Some(Drag::Camera(_)) if let Some(last) = last => {
                            self.captain
                                .camera
                                .rotate((p - last) / self.window.scale_factor() as f32);
                            if self.captain.stopped() {
                                self.captain.camera.snap(&self.captain.sim);
                            }
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => self.cursor = None,
            WindowEvent::MouseInput {
                state,
                button: button @ (MouseButton::Left | MouseButton::Right),
                ..
            } => {
                if state == ElementState::Released {
                    if let Some(drag) = self.drag {
                        let owner = match drag {
                            Drag::Sail(_) => MouseButton::Left,
                            Drag::Camera(owner) => owner,
                        };
                        if button == owner {
                            self.drag = None;
                        }
                    }
                    if button == MouseButton::Left
                        && let Some(weather) = &mut self.captain.weather
                    {
                        weather.dragging = false;
                    }
                } else if self.captain.weather.is_some() {
                    self.drag = None;
                    if button == MouseButton::Left
                        && let Some(p) = self.cursor
                    {
                        self.hud.click_weather(&mut self.captain, p);
                        self.sync_volume();
                    }
                } else if button == MouseButton::Left
                    && let Some(p) = self.cursor
                    && let Some(effect) = self.hud.select(&mut self.captain, p)
                {
                    self.drag = None;
                    self.respond(effect);
                } else if button == MouseButton::Left
                    && let Some(p) = self.cursor
                    && let Some((cue, grab)) = self.hud.click(&mut self.captain, p, &self.renderer)
                {
                    self.drag = grab.map(Drag::Sail);
                    if let Some(a) = &self.audio {
                        a.cue(cue);
                    }
                } else if !self.captain.help {
                    self.drag = Some(Drag::Camera(button));
                }
            }
            WindowEvent::MouseWheel { delta, .. }
                if !self.captain.help && self.captain.weather.is_none() =>
            {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 53.,
                };
                self.captain.camera.zoom(dy);
                if self.captain.stopped() {
                    self.captain.camera.snap(&self.captain.sim);
                }
            }
            WindowEvent::RedrawRequested if !self.hidden => {
                self.draw()?;
                if self
                    .captain
                    .options
                    .window_frames
                    .is_some_and(|n| self.frames >= u64::from(n))
                {
                    self.gpu.wait()?;
                    el.exit();
                } else if !self.captain.stopped() || self.captain.options.window_frames.is_some() {
                    self.window.request_redraw();
                } else if self.settling > 0 {
                    // Cover a complete interleaved cloud update and two
                    // temporal jitter cycles before idling.
                    self.settling -= 1;
                    self.window.request_redraw();
                }
            }
            _ => {}
        }
        let cursor = self.cursor.filter(|_| self.drag.is_none());
        if let Some(hot) = self.hud.hover(&self.captain, cursor) {
            self.window.set_cursor(if hot {
                CursorIcon::Pointer
            } else {
                CursorIcon::Default
            });
            // The sea is paused and may have finished its temporal resolve.
            // A new highlight needs just a single frame.
            if self.captain.stopped() && !self.hidden {
                self.window.request_redraw();
            }
        }
        if was_stopped && !self.captain.stopped() {
            // Paused wall time must never become simulation catch-up.
            self.clock = Instant::now();
        }
        if changed && (was_stopped || self.captain.stopped()) && !self.hidden {
            self.settling = 16;
            self.window.request_redraw();
        }
        Ok(())
    }
    fn draw(&mut self) -> Result<()> {
        let frame = match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(f) | CurrentSurfaceTexture::Suboptimal(f) => f,
            CurrentSurfaceTexture::Occluded | CurrentSurfaceTexture::Timeout => return Ok(()),
            CurrentSurfaceTexture::Outdated | CurrentSurfaceTexture::Lost => {
                self.resize(self.window.inner_size());
                return Ok(());
            }
            CurrentSurfaceTexture::Validation => anyhow::bail!("Display surface validation failed"),
        };
        if self.preparing() {
            let start = super::record::start_tick(&self.captain);
            let stop = self.captain.sim.tick + 48;
            super::record::advance_to(&mut self.captain, &self.gpu, &mut self.renderer, stop);
            if self.preparing() {
                let out = frame.texture.create_view(&Default::default());
                self.hud.preparing(
                    &self.gpu,
                    [self.config.width, self.config.height],
                    &out,
                    self.captain.options.drill.unwrap(),
                    self.captain.sim.tick as f32 / start as f32,
                );
                self.window.pre_present_notify();
                self.gpu.queue.present(frame);
                return Ok(());
            }
            self.debt = 0.;
            self.clock = Instant::now();
            self.sync_volume();
        }
        let now = Instant::now();
        let elapsed = now.duration_since(self.clock).as_secs_f64();
        self.clock = now;
        let captain = &mut self.captain;
        if !captain.stopped() && self.frames > 0 {
            // Limit catch-up after a stall. The solver never takes a long dt.
            self.debt += elapsed.min(0.2) * HZ as f64;
            while self.debt >= 1. {
                if let Some(cue) = captain.step()
                    && let Some(a) = &self.audio
                {
                    a.cue(cue);
                }
                self.debt -= 1.;
            }
        }
        let display = age_of_sail::Frame::new(&captain.sim, self.debt as f32 * passage::STEP);
        let view = captain.camera.view_at(display);
        if let Some(a) = &self.audio {
            a.update(captain.sound());
        }
        let out = frame.texture.create_view(&Default::default());
        self.renderer
            .draw_frame(&self.gpu, display, view, captain.look, &out);
        self.hud.draw(
            &self.gpu,
            captain,
            [self.config.width, self.config.height],
            &out,
        );
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
        self.frames += 1;
        Ok(())
    }
}
