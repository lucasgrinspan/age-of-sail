// World space is right-handed, metres, Y up. The sun vector points TOWARD
// the light. Wind/current point in their direction of travel.
const FILM_CENTER=vec3f(.5,.34,.554);
struct Globals {
    vp: mat4x4f,
    inv_vp: mat4x4f,
    light_vp: mat4x4f,
    mirror_vp: mat4x4f,
    eye: vec4f,       // camera xyz, time
    sun: vec4f,       // unit xyz, apparent angular radius
    sunlight: vec4f,  // diffuse radiance, direct specular power
    ambient: vec4f,
    horizon: vec4f,
    zenith: vec4f,
    deep: vec4f,
    crest: vec4f,
    weather: vec4f,   // tide, rain, cloud fraction, storm
    wind: vec4f,      // wind xz, current xz
    air: vec4f,       // exposure, aerial extinction / metre, low sun, shoal factor
    lens: vec4f,      // width, height, projection plane distance in pixels, grid step
    lengths: vec4f,   // FFT periods in metres
    ship: vec4f,      // waterline origin xyz, length
    course: vec4f,    // forward xz, beam, through-water speed
    wake: vec4f,      // atlas centre xz, coverage, step
    drift: vec4f,     // integrated wind, integrated current
    modes: vec4f,     // sky update phase, interval, pixel scale, lightning
    bow: vec4f,       // at rest waterline, slam speed
    far_vp: mat4x4f,
    last_vp: mat4x4f,
    ship_back: mat4x4f,
    last_eye: vec4f,  // previous camera, dt
    temporal: vec4f,  // jitter, history trust, enabled
    celestial: vec4f, // strength of moonlight
    trail: vec4f, // wide foam centre xz, width, buffer selection
    trail_history: vec4f, // UV offset, elapsed, history validity
    chart: vec4f,       // chart origin in local space, last-to-current XZ translation
    // Two periodic noise offsets per vec4, reduced to one cycle on the CPU.
    cloud_phase: vec4f, // density, detail
    cover_phase: vec4f, // coverage, rain impacts
    sky_phase: vec4f,   // cirrus, rain
    wave_phase: vec4f,  // capillary modulation, wake eddies
    wake_phase: vec4f,  // pressure breakup, trails
    froth_phase: vec4f, // foam distortion, bubbles
    foam_phase: vec4f,  // salt, rain curtains
    plankton_phase: vec4f,
    sun_patch: vec4f, // sea-level irradiance map centre, width, texel size
    shelf: vec4f,     // chart centre, inverse width and enable flag
    shore: vec4f,     // propagation chart centre, inverse width, texels per metre
    regional: vec4f,  // offshore set, continuous tide layer, outer join
    bank: vec4f,      // swash centre, inverse width, cells per metre
    breeze: GpuWind,  // advected regional wind and rain, as sampled by ships
    body: mat4x4f,    // world direction to the flagship's local axes
    rail: array<vec4f,17>, // half width, sheer, bulwark, draft or zero
}
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var wrap: sampler;
@group(0) @binding(2) var edge: sampler;
@group(0) @binding(3) var noise_map: texture_2d<f32>;
@group(0) @binding(4) var cloud_map: texture_3d<f32>;
@group(0) @binding(5) var coast_map: texture_2d_array<f32>;

// Match the CPU's smooth join to the four unmodified Fourier bands.
// 0/1 are displacement and breaking, 2/3 are normals and aeration.
fn coastal(p:vec2f,footprint:f32,layer:i32,offshore:vec4f)->vec4f{
    if g.shore.z==0. { return offshore; }
    let q=(p-g.shore.xy)*g.shore.z;
    let boundary=max(abs(q.x),abs(q.y));
    if boundary>=.5 {return offshore;}
    let lod=log2(max(1.,footprint*g.shore.w));
    let local=textureSampleLevel(coast_map,edge,q+.5,layer,lod);
    return mix(local,offshore,smoothstep(.41,.5,boundary));
}

const PI: f32 = 3.14159265359;
const TAU: f32 = 6.28318530718;

fn sqr(x: f32) -> f32 { return x*x; }
fn pow5(x: f32) -> f32 { let x2 = x*x; return x2*x2*x; }
fn luma(rgb: vec3f) -> f32 { return dot(rgb,vec3f(.2126,.7152,.0722)); }
fn field(p: vec2f) -> vec4f { return textureSampleLevel(noise_map,wrap,p,0.); }
fn hash(p: vec2f) -> f32 {
    var v = fract(p.xyx * vec3f(.1031,.103,.0973));
    v += dot(v, v.yzx + 33.33);
    return fract((v.x+v.y)*v.z);
}
fn screen_uv(clip: vec4f) -> vec2f {
    return clip.xy/clip.w*vec2f(.5,-.5) + .5;
}
fn ray_for(uv: vec2f) -> vec3f {
    let dir = g.inv_vp * vec4f((uv-.5)*vec2f(2.,-2.),0.,1.);
    return normalize(dir.xyz);
}
fn horizon_color(dir: vec3f) -> vec3f {
    let cosine = saturate(dot(dir, g.sun.xyz));
    let aureole = pow(cosine,6.0);
    let warm = g.air.z;
    let daylight = g.horizon.rgb * (.57 + .325 * cosine) * (1.-.18*warm);
    var rgb=daylight + g.sunlight.rgb * (.061 + .35*warm) * aureole;
    if g.weather.y>.001 {
        let wind=g.drift.xy*.00017;
        let rain=field(dir.xz*.76-wind);
        let spread=smoothstep(.27,.68,rain.r*.62+rain.g*.38);
        let veil=vec3f(.146,.228,.323)*(1.-.62*spread)+vec3f(.29,.367,.467)*aureole;
        rgb=mix(rgb,veil,g.weather.y*.75);
    }
    return rgb;
}
fn atmosphere(rgb: vec3f, p: vec3f, dist: f32) -> vec3f {
    let dir = (p-g.eye.xyz)/max(dist,.0001);
    let mist = g.air.y * dist * mix(1., .72, smoothstep(1., 95., p.y));
    return mix(rgb,horizon_color(dir),1.-exp(-mist));
}
fn projected_light_uv(p:vec3f) -> vec2f {
    let q = p.xz - g.sun.xz*(p.y/g.sun.y);
    return (q-g.sun_patch.xy)/g.sun_patch.z+.5;
}
fn projected_light_edge(uv:vec2f)->f32 {
    let f=abs(uv-.5);
    return 1.-smoothstep(.396,.493,max(f.x,f.y));
}

struct Full {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}
@vertex fn screen(@builtin(vertex_index) i: u32) -> Full {
    let uv = vec2f(f32((i<<1u)&2u), f32(i&2u));
    return Full(vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.,1.),uv);
}
