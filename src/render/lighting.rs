//! Art-directed, scene-linear illumination shared by sky, water, and ships.
use bytemuck::{Pod, Zeroable};
use glam::{DVec2, Mat4, Vec2, Vec3, Vec4, vec3, vec4};

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Sun {
    Morning,
    Day,
    Dusk,
    Gale,
    Moon,
}

#[derive(Clone, Copy, Debug)]
pub struct View {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_y: f32,
}

impl View {
    pub fn vp(&self, aspect: f32) -> Mat4 {
        glam::camera::rh::proj::directx::perspective_infinite_reverse(self.fov_y, aspect, 0.12)
            * glam::camera::rh::view::look_at_mat4(self.eye, self.target, self.up)
    }
}

// All members occupy whole vec4 slots. Matches shaders/common.wgsl.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct Globals {
    pub vp: Mat4,
    pub inv_vp: Mat4,
    pub light_vp: Mat4,
    pub mirror_vp: Mat4,
    pub eye: Vec4,
    pub sun: Vec4,
    pub sunlight: Vec4,
    pub ambient: Vec4,
    pub horizon: Vec4,
    pub zenith: Vec4,
    pub deep: Vec4,
    pub crest: Vec4,
    pub weather: Vec4,
    pub wind: Vec4,
    pub air: Vec4,
    pub lens: Vec4,
    pub lengths: Vec4,
    pub ship: Vec4,
    pub course: Vec4,
    pub wake: Vec4,
    pub drift: Vec4,
    pub modes: Vec4,
    pub bow: Vec4,
    pub far_vp: Mat4,
    pub last_vp: Mat4,
    pub ship_back: Mat4,
    pub last_eye: Vec4,
    pub temporal: Vec4,
    pub celestial: Vec4,
    pub trail: Vec4,
    pub trail_history: Vec4,
    pub chart: Vec4,
    pub cloud_phase: Vec4,
    pub cover_phase: Vec4,
    pub sky_phase: Vec4,
    pub wave_phase: Vec4,
    pub wake_phase: Vec4,
    pub froth_phase: Vec4,
    pub foam_phase: Vec4,
    pub plankton_phase: Vec4,
    pub sun_patch: Vec4,
    pub shelf: Vec4,
    pub shore: Vec4,
    pub regional: Vec4,
    pub bank: Vec4,
    pub breeze: ocean::GpuWind,
    pub body: Mat4,
    pub rail: [Vec4; 17],
}

fn to_light(azimuth: f32, elevation: f32) -> Vec3 {
    let (x, z) = azimuth.to_radians().sin_cos();
    let (h, r) = elevation.to_radians().sin_cos();
    vec3(x * r, h, -z * r)
}

impl Globals {
    /// Reduce each periodic field separately in double precision. Sending
    /// Earth-scale metre coordinates to the fragment shader loses the
    /// centimetres that distinguish one bubble or wavelet from the next.
    pub fn coordinates(&mut self, frame: crate::Frame, previous: Option<DVec2>) {
        let sim = frame.sim;
        self.breeze = ocean::GpuWind::new(&sim.ocean, frame.offset);
        let origin = sim.ocean.origin();
        if let Some(shore) = sim.ocean.coast() {
            let center = (shore.center() - origin).as_vec2();
            self.shore = vec4(
                center.x,
                center.y,
                1. / shore.width(),
                ocean::GpuCoast::SIZE as f32 / shore.width(),
            );
        }
        let chart = sim.chart_offset();
        let delta = (previous.unwrap_or(origin) - origin).as_vec2();
        self.chart = vec4(chart.x, chart.y, delta.x, delta.y);
        let wind = frame.air;
        let wet = origin - frame.water - sim.wake_drift_offset(frame.offset);
        let clouds = origin - wind * 0.73;
        // Solar projection travels with the cloud field in integer texels.
        let p = frame.pose(sim.player()).position;
        let cell = 32.;
        let center = (((clouds + DVec2::new(p.x as f64, p.z as f64)) / cell).round() * cell
            - clouds)
            .as_vec2();
        self.sun_patch = vec4(
            center.x,
            center.y,
            cell as f32 * super::sky::PROJECTION as f32,
            cell as f32,
        );
        let wrap = |a: DVec2, b: DVec2| {
            let a = (a - a.floor()).as_vec2();
            let b = (b - b.floor()).as_vec2();
            vec4(a.x, a.y, b.x, b.y)
        };
        self.cloud_phase = wrap(clouds * 0.000126, clouds / 1480.);
        self.cover_phase = wrap(clouds * 0.0000503, wet * (3.25 / 256.));
        self.sky_phase = wrap(
            (origin / 5800. - wind / 3900.) * DVec2::new(0.035, 0.18),
            origin / 68.,
        );
        self.wave_phase = wrap((origin - wind * 0.53) / 270., wet * 0.057);
        self.wake_phase = wrap(wet * 0.093, wet * 0.053);
        let foam = wet - wind * 0.021;
        let local = DVec2::new(0.98 * foam.x + 0.2 * foam.y, -0.2 * foam.x + 0.98 * foam.y);
        self.froth_phase = wrap(local / DVec2::new(83., 54.), local / DVec2::new(17., 9.));
        self.foam_phase = wrap(DVec2::new(local.y / 4.9, local.x / 5.7), -wind * 0.00026);
        let plankton = wet - wind * 0.02;
        self.plankton_phase = wrap(plankton / 27., plankton / 4.1);
    }

    pub fn light(&mut self, sky: Sun, azimuth_offset: f32, storm: f32) {
        let (az, el, strength, horizon, zenith, ambient, deep, crest, haze) = match sky {
            Sun::Morning => (
                35.,
                33.,
                vec3(1.62, 1.34, 1.05),
                vec3(1.16, 1.08, 0.91),
                vec3(0.028, 0.205, 0.56),
                vec3(0.38, 0.50, 0.61),
                vec3(0.002, 0.099, 0.145),
                vec3(0.015, 0.72, 0.59),
                0.00046,
            ),
            Sun::Day => (
                18.,
                22.,
                vec3(1.605, 1.42, 1.19),
                vec3(0.61, 0.91, 1.18),
                vec3(0.020, 0.122, 0.375),
                vec3(0.29, 0.42, 0.59),
                vec3(0.001, 0.036, 0.091),
                vec3(0.009, 0.48, 0.54),
                0.000305,
            ),
            Sun::Dusk => (
                78.,
                6.7,
                vec3(1.95, 0.78, 0.24),
                vec3(0.77, 0.352, 0.248),
                vec3(0.033, 0.06, 0.16),
                vec3(0.246, 0.246, 0.38),
                vec3(0.009, 0.036, 0.069),
                vec3(0.041, 0.40, 0.39),
                0.00041,
            ),
            Sun::Moon => (
                65.,
                11.6,
                vec3(0.12, 0.217, 0.38),
                vec3(0.064, 0.134, 0.242),
                vec3(0.002, 0.008, 0.032),
                vec3(0.031, 0.053, 0.11),
                vec3(0.00036, 0.0047, 0.013),
                vec3(0.002, 0.058, 0.105),
                0.00037,
            ),
            Sun::Gale => (
                15.,
                10.,
                vec3(1.30, 1.38, 1.5),
                vec3(0.69, 0.88, 1.01),
                vec3(0.079, 0.149, 0.23),
                vec3(0.35, 0.42, 0.51),
                vec3(0.002, 0.041, 0.075),
                vec3(0.023, 0.34, 0.32),
                0.00065,
            ),
        };
        let squall = storm.powf(1.4);
        let moon = sky == Sun::Moon;
        self.celestial = vec4(if moon { 1. - squall } else { 0. }, 0., 0., 0.);
        let fade = |v: Vec3, dark: Vec3| v.lerp(dark, squall).extend(0.);
        self.sun = to_light(az + azimuth_offset, el).extend(if moon {
            0.021
        } else if sky == Sun::Dusk {
            0.014
        } else {
            0.007
        });
        self.sunlight = fade(strength, vec3(0.34, 0.415, 0.461)).with_w(1. - 0.91 * squall);
        self.ambient = fade(ambient, vec3(0.144, 0.221, 0.305));
        self.horizon = fade(horizon, vec3(0.118, 0.188, 0.249));
        self.zenith = fade(zenith, vec3(0.022, 0.044, 0.078));
        self.deep = fade(deep, vec3(0.0018, 0.0162, 0.023));
        self.crest = fade(crest, vec3(0.005, 0.269, 0.244));
        self.air = vec4(
            1.,
            haze + 0.00210 * squall,
            if sky == Sun::Dusk { 1. - squall } else { 0. },
            if sky == Sun::Morning { 1. } else { 0. },
        );
    }

    pub fn camera(&mut self, view: View, size: [u32; 2], time: f32) {
        let [w, h] = size.map(|v| v as f32);
        self.vp = view.vp(w / h);
        self.inv_vp = self.vp.inverse();
        self.eye = view.eye.extend(time);
        self.lens = vec4(w, h, h / (2. * (view.fov_y * 0.5).tan()), 0.125);
        self.mirror_vp = self.vp
            * Mat4::from_translation(Vec3::Y * (self.weather.x * 2.))
            * Mat4::from_scale(vec3(1., -1., 1.));
        let focus = self.ship.truncate() + Vec3::Y * (self.ship.w * 0.36);
        let sun = self.sun.truncate();
        let width = (self.ship.w * 2.1).clamp(48., 128.);
        let light = glam::camera::rh::view::look_to_mat4(Vec3::ZERO, -sun, Vec3::Y);
        let p = light.transform_point3(focus);
        let texels = 2048. / (2. * width);
        let c = (Vec2::new(p.x, p.y) * texels).round() / texels;
        let proj = glam::camera::rh::proj::directx::orthographic(
            c.x - width,
            c.x + width,
            c.y - width,
            c.y + width,
            240. - p.z,
            -240. - p.z,
        );
        self.light_vp = proj * light;
        // A wider, lower density cascade catches hills and neighbouring
        // ships. Snap the centre to the depth grid to stop shadow crawl.
        let aim = (view.target - view.eye)
            .with_y(0.)
            .normalize_or(Vec3::NEG_Z);
        let far = light.transform_point3(focus + aim * 178.);
        let far_width = 463.;
        let texels = 3072. / (2. * far_width);
        let c = (Vec2::new(far.x, far.y) * texels).round() / texels;
        self.far_vp = glam::camera::rh::proj::directx::orthographic(
            c.x - far_width,
            c.x + far_width,
            c.y - far_width,
            c.y + far_width,
            968. - far.z,
            -968. - far.z,
        ) * light;
    }
}
