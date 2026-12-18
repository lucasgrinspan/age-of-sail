//! The native and capture paths share all render passes. Gameplay never
//! depends on render resolution, visibility, readback, or the graphics clock.
mod boarding;
mod breakers;
mod coast;
mod entry;
mod film;
pub mod gpu;
mod lighting;
mod models;
mod noise;
mod post;
pub mod readback;
mod sky;
mod wake;
mod water;
mod weather;
use weather::WeatherFx;
pub use weather::lightning;

use crate::Frame;
use bytemuck::Zeroable;
use glam::{DVec2, Vec2, Vec3Swizzles, Vec4, vec4};
use gpu::*;
use lighting::Globals;
pub use lighting::{Sun, View};
use models::{Models, Phase};
use passage::{Scenario, Simulation};
use post::Post;
use sky::{Sky, World};
use wake::Wake;
use water::Water;
use wgpu::*;

#[derive(Clone, Copy, Default)]
pub struct Look {
    pub pixel: bool,
    pub sun: Option<Sun>,
    pub azimuth: f32,
    pub no_flash: bool,
    pub no_temporal: bool,
}

struct Targets {
    color: TextureView,
    depth: TextureView,
    mirror: TextureView,
    reflection_depth: TextureView,
    opaque: TextureView,
    resolved: TextureView,
}

impl Targets {
    fn new(device: &Device, size: [u32; 2]) -> Self {
        let smaller = size.map(|s| (s * 2 / 3).max(1));
        Self {
            color: target(device, "Linear scene", size, HDR, SAMPLES),
            depth: target(device, "Depth", size, DEPTH, SAMPLES),
            mirror: target(device, "Reflections", smaller, HDR, 1),
            reflection_depth: target(device, "Reflected depth", smaller, DEPTH, 1),
            opaque: target(device, "Refraction", size, HDR, 1),
            resolved: target(device, "Radiance", size, HDR, 1),
        }
    }
}

pub struct Renderer {
    size: [u32; 2],
    world: World,
    sky: Sky,
    models: Models,
    boarding: boarding::Boarding,
    water: Water,
    coastal: Option<ocean::GpuCoast>,
    post: Post,
    targets: Targets,
    wake: Wake,
    sheets: entry::Sheets,
    breakers: breakers::Breakers,
    effects: WeatherFx,
    frame: u64,
    previous_sun: Option<Vec4>,
    previous_origin: Option<DVec2>,
}

impl Renderer {
    pub fn new(gpu: &Gpu, size: [u32; 2], output: TextureFormat, sim: &Simulation) -> Self {
        let device = &gpu.device;
        let world = World::new(gpu);
        let sky = Sky::new(device, &world);
        let targets = Targets::new(device, size);
        let wake = Wake::new(device, &world);
        let water = Water::new(
            gpu,
            &world,
            &sky,
            &sim.ocean,
            &targets.mirror,
            &targets.opaque,
            &wake,
        );
        let sheets = entry::Sheets::new(device, &world, &sky, &water.waves, &wake.pressure);
        let breakers = breakers::Breakers::new(device, &world, &sky, &water.waves);
        let effects = WeatherFx::new(
            device,
            &world,
            &water.waves,
            &targets.depth,
            &sheets.points,
            &breakers,
        );
        let boarding = boarding::Boarding::new(device, &world, &sky, &targets.opaque);
        let models = Models::new(device, &world, &sky, &water.waves, &wake, &boarding.fields);
        let post = Post::new(device, &world, &targets.resolved, size, output);
        Self {
            size,
            world,
            sky,
            models,
            boarding,
            water,
            coastal: None,
            post,
            targets,
            wake,
            sheets,
            breakers,
            effects,
            frame: 0,
            previous_sun: None,
            previous_origin: None,
        }
    }

    pub fn resize(&mut self, device: &Device, size: [u32; 2]) {
        if size == self.size || size.contains(&0) {
            return;
        }
        self.size = size;
        let t = Targets::new(device, size);
        self.water.resize(device, &t.mirror, &t.opaque, &self.wake);
        self.boarding.resize(device, &t.opaque);
        self.effects.resize(device, &t.depth);
        self.post.resize(device, &t.resolved, size);
        self.targets = t;
    }

    /// Select the closest canvas on the flagship in the last drawn frame.
    /// UV runs from (0,0) at top left to (1,1) at bottom right. This queries
    /// the posed triangles on the CPU, without a depth or colour readback.
    pub fn sail_at(&self, uv: glam::Vec2) -> Option<usize> {
        self.models.sail_at(uv)
    }

    pub fn reset(&mut self) {
        self.frame = 0;
        self.previous_origin = None;
        self.models.reset();
        self.boarding.reset();
        self.wake.reset();
        self.sheets.reset();
        self.breakers.reset();
        self.post.reset();
    }

    fn globals(&self, frame: Frame, view: View, look: Look) -> Globals {
        let sim = frame.sim;
        let mut g = Globals::zeroed();
        g.coordinates(frame, self.previous_origin);
        let weather = sim.weather();
        let ship = sim.player();
        let pose = frame.pose(ship);
        let dir = pose.forward().xz().normalize_or(Vec2::NEG_Y);
        g.ship = pose.position.extend(ship.spec.length);
        g.body = glam::Mat4::from_quat(pose.orientation.conjugate());
        if ship.deck_water().is_some() {
            let s = &ship.spec;
            g.rail = std::array::from_fn(|i| {
                let station = i as f32 / 16.;
                vec4(
                    s.deck_half_width(station),
                    s.deck_sheer(station),
                    s.rail_height(),
                    s.draft,
                )
            });
        }
        g.bow = (pose.position + pose.forward() * ship.spec.length * 0.44).extend(ship.bow_impact);
        g.course = vec4(dir.x, dir.y, ship.spec.beam, ship.log_speed());
        g.weather = vec4(weather.tide, weather.rain, weather.cloud, weather.storm);
        g.wind = vec4(
            weather.wind.x,
            weather.wind.y,
            weather.current.x,
            weather.current.y,
        );
        let w = frame.air.as_vec2();
        let c = frame.water.as_vec2();
        g.drift = vec4(w.x, w.y, c.x, c.y);
        g.lengths = Vec4::from_array(ocean::LENGTHS);

        let sky = look.sun.unwrap_or(match sim.launch.scenario {
            Scenario::Calm => Sun::Morning,
            Scenario::Race
            | Scenario::Chop
            | Scenario::Fleet
            | Scenario::Squall
            | Scenario::Crossing
            | Scenario::Lee => Sun::Day,
            Scenario::Swell => Sun::Dusk,
            Scenario::Storm => Sun::Gale,
            Scenario::Night => Sun::Moon,
        });
        g.light(sky, look.azimuth, weather.storm);
        g.air.w = if sim.launch.in_bay() {
            g.shelf = coast::Shelf::coordinates(sim);
            if let Some(bank) = sim.surf()
                && bank.cells().len() > 0
            {
                let c = bank.center() + sim.chart_offset();
                g.bank = vec4(
                    c.x,
                    c.y,
                    passage::surf::WIDTH.recip(),
                    passage::surf::STEP_M.recip(),
                );
            }
            let set = sim.ocean.weather(ship.position.xz()).current;
            g.regional = vec4(
                set.x,
                set.y,
                passage::bay::CURRENTS.tide_layer(weather.tide),
                0.5 - 0.501 / passage::bay::CURRENT_GRID as f32,
            );
            // Suspended sediment hides the sand as the bay grows rough.
            let weather_mix = (1. - weather.storm * 2.7).clamp(0., 1.);
            let from_bay = (ship.position.xz() - sim.chart_offset()).length();
            let deepening = ((1320. - from_bay) / 510.).clamp(0., 1.);
            weather_mix * ((10.8 - weather.wind.length()) / 5.4).clamp(0., 1.) * deepening
        } else {
            0.
        };
        g.camera(view, self.size, frame.time as f32);
        if sim.ships().len() == 1 && !sim.launch.in_bay() {
            g.far_vp = glam::Mat4::ZERO;
        }
        let stride = if self.frame == 0 || self.previous_sun != Some(g.sun) {
            1
        } else {
            16
        };
        let (power, angle) = if look.no_flash {
            (0., 0.)
        } else {
            lightning(frame.time, weather.storm)
        };
        g.ambient.w = angle;
        g.modes = vec4(
            (self.frame % stride) as f32,
            stride as f32,
            if look.pixel {
                (self.size[1] as f32 / 296.).round().max(2.)
            } else {
                1.
            },
            power,
        );
        g
    }

    fn waves(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, frame: Frame) {
        let ocean = &frame.sim.ocean;
        self.water
            .waves
            .present(&gpu.queue, encoder, ocean, frame.offset);
        if let Some(bank) = frame.sim.surf() {
            self.world.upload_surf(&gpu.queue, bank, frame.offset);
        }
        if ocean.coast().is_some() {
            let coast = self.coastal.get_or_insert_with(|| {
                let field = ocean::GpuCoast::new(&gpu.device, &self.water.waves);
                self.world.set_coast(&gpu.device, field.view());
                field
            });
            coast.present(&gpu.queue, encoder, ocean, frame.offset);
        }
    }

    fn update_wake(
        &mut self,
        gpu: &Gpu,
        encoder: &mut CommandEncoder,
        frame: Frame,
        g: &mut Globals,
    ) {
        let world = &self.world;
        self.breakers.advance(gpu, encoder, world, frame);
        self.wake
            .advance(gpu, encoder, world, frame, g, |encoder, contact| {
                self.sheets.advance(gpu, encoder, world, frame, contact);
                self.breakers.entrain(encoder, world, &self.sky, contact);
            });
    }

    /// Reconstruct local fluid history when seeking an offscreen recording.
    /// No colour passes or readback. Only pose the rig if it is wet.
    pub fn warm_wake(&mut self, gpu: &Gpu, sim: &Simulation, view: View, look: Look) {
        let frame = Frame::new(sim, 0.);
        let mut g = self.globals(frame, view, look);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        self.waves(gpu, &mut encoder, frame);
        self.wake.warm_cloth(frame);
        self.update_wake(gpu, &mut encoder, frame, &mut g);
        self.boarding.advance(gpu, &self.world, &mut encoder, frame);
        self.models
            .film
            .advance(gpu, &self.world, &mut encoder, frame, self.boarding.field());
        gpu.queue
            .write_buffer(&self.world.globals, 0, bytemuck::bytes_of(&g));
        gpu.queue.submit([encoder.finish()]);
    }

    pub fn draw(&mut self, gpu: &Gpu, sim: &Simulation, view: View, look: Look, out: &TextureView) {
        self.draw_frame(gpu, Frame::new(sim, 0.), view, look, out);
    }

    pub fn draw_frame(
        &mut self,
        gpu: &Gpu,
        frame: Frame,
        view: View,
        look: Look,
        out: &TextureView,
    ) {
        let sim = frame.sim;
        let mut g = self.globals(frame, view, look);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        self.waves(gpu, &mut encoder, frame);
        if self.previous_sun != Some(g.sun) {
            self.post.reset();
            self.previous_sun = Some(g.sun);
        }
        self.models.prepare(gpu, frame, &g, &mut self.wake.cloth);
        self.update_wake(gpu, &mut encoder, frame, &mut g);
        let world = &self.world;
        let sky = &self.sky;
        let t = &self.targets;
        let ship = sim.player();
        self.post
            .prepare(&mut g, frame.pose(ship).matrix(), !look.no_temporal);
        gpu.queue
            .write_buffer(&world.globals, 0, bytemuck::bytes_of(&g));
        sky.update(&mut encoder, world, g.modes.y as u32);
        self.boarding.advance(gpu, world, &mut encoder, frame);
        self.models
            .film
            .advance(gpu, world, &mut encoder, frame, self.boarding.field());
        self.effects
            .update(gpu, &mut encoder, world, self.frame == 0);
        self.water.prepare(gpu, &mut encoder, world, &self.wake, &g);
        {
            let mut p = pass(&mut encoder, "Shadows", None, None, Some(&sky.shadow), true);
            self.models.draw(&mut p, world, sky, Phase::Shadow);
        }
        if g.far_vp.w_axis.w > 0.5 {
            let mut p = pass(
                &mut encoder,
                "Wide shadows",
                None,
                None,
                Some(&sky.far),
                true,
            );
            self.models.draw(&mut p, world, sky, Phase::Wide);
        }
        if g.air.w > 0.01 {
            self.water.focus(&mut encoder, world, sky, &self.wake);
        }
        {
            let mut p = pass(
                &mut encoder,
                "Reflection",
                Some(&t.mirror),
                None,
                Some(&t.reflection_depth),
                true,
            );
            p.set_pipeline(&sky.mirror);
            p.set_bind_group(0, &world.bind, &[]);
            p.set_bind_group(1, &sky.bind, &[]);
            p.draw(0..3, 0..1);
            self.models.draw(&mut p, world, sky, Phase::Reflection);
        }
        {
            let mut p = pass(
                &mut encoder,
                "Opaque",
                Some(&t.color),
                Some(&t.opaque),
                Some(&t.depth),
                true,
            );
            sky.draw(&mut p, world);
            self.models.draw(&mut p, world, sky, Phase::Color);
        }
        {
            let mut p = pass(
                &mut encoder,
                "Sea",
                Some(&t.color),
                Some(&t.resolved),
                Some(&t.depth),
                false,
            );
            self.water.draw(&mut p, world, sky, &self.wake);
            self.breakers.draw(&mut p, world, sky);
            self.sheets.draw(&mut p, world, sky);
            self.boarding.draw(&mut p, world, sky);
            self.effects.draw(&mut p, world, g.weather.y);
        }
        self.effects.scatter(&mut encoder, world, &t.resolved);
        self.post.draw(&mut encoder, world, out);
        gpu.queue.submit([encoder.finish()]);
        self.frame += 1;
        self.previous_origin = Some(sim.ocean.origin());
    }
}
