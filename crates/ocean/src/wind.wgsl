struct WindLayer {
    cell: vec2i,
    phase: vec2f,
    seed: u32,
    rate: f32,
    padding: vec2u,
}

struct GpuWind {
    mean: vec4f,
    layers: array<WindLayer,4>,
}

fn wind_noise(layer: WindLayer, at:vec2f) -> f32 {
    let q=layer.phase+at*layer.rate;
    let cell=bitcast<vec2u>(layer.cell+vec2i(floor(q)));
    let col=cell.xxxx+vec4u(0,1,0,1);
    let row=cell.yyyy+vec4u(0,0,1,1);
    var h=(col*0x9e3779b1u)^(row*0x85ebca77u)^vec4u(layer.seed);
    h=(h^(h>>vec4u(16)))*0x7feb352du;
    h=(h^(h>>vec4u(15)))*0x846ca68bu;
    let z=vec4f(bitcast<vec4i>(h^(h>>vec4u(16))))/2147483648.;
    let s=smoothstep(vec2f(0.),vec2f(1.),fract(q));
    return mix(mix(z.x,z.y,s.x),mix(z.z,z.w,s.x),s.y);
}

fn wind_at(w: GpuWind, at:vec2f) -> vec4f {
    let broad=wind_noise(w.layers[0],at);
    let gust=broad*.58+wind_noise(w.layers[1],at)*.32+wind_noise(w.layers[2],at)*.22;
    let veer=wind_noise(w.layers[3],at)*.55+broad*.22;
    let change=gust*w.mean.z;
    let wind=w.mean.xy*(1.+change)+vec2f(-w.mean.y,w.mean.x)*(veer*w.mean.z);
    return vec4f(wind,change,clamp(w.mean.w*(1.+broad*.34),0.,1.));
}
