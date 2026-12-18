// Chart-fixed finite volumes, shared with the hull solver. The values
// contain the coverage of the nearshore solution, premultiplied before
// interpolation. A spectrum continues to supply ripple-scale detail.
@group(0) @binding(6) var<storage,read> fringe:array<vec4u>;

struct Runup {
    // Surface, foam, high-water mark, coverage
    wet:vec4f,
    // Surface gradient and current
    flow:vec4f,
}
fn swash_cell(p:vec2i)->Runup {
    let q=vec2u(p)&vec2u(255u);
    let a=fringe[q.x+256u*q.y];
    return Runup(vec4f(unpack2x16float(a.x),unpack2x16float(a.y)),
                 vec4f(unpack2x16float(a.z),unpack2x16float(a.w)));
}
fn runup(p:vec2f)->Runup {
    if g.bank.z==0. { return Runup(); }
    let q=abs(p-g.bank.xy)*g.bank.z;
    if max(q.x,q.y)>.49 { return Runup(); }
    let xy=(p-g.chart.xy)*g.bank.w-.5;
    let k=vec2i(floor(xy));
    let t=fract(xy);
    let a=swash_cell(k);
    let b=swash_cell(k+vec2i(1,0));
    let c=swash_cell(k+vec2i(0,1));
    let d=swash_cell(k+vec2i(1,1));
    let u=mix(mix(a.wet,b.wet,t.x),mix(c.wet,d.wet,t.x),t.y);
    let v=mix(mix(a.flow,b.flow,t.x),mix(c.flow,d.flow,t.x),t.y);
    return Runup(u,v);
}

// Short waves lose energy in the shallows. Keep their glints along
// the run-up, without driving the crest of the advancing film through
// the bank or uncovering a wet rock with a deep-water ripple.
fn surf_detail(w:Runup)->f32 {
    return 1.-.58*w.wet.w;
}
fn surf_level(level:f32,w:Runup)->f32 {
    return level*(1.-w.wet.w)+w.wet.x;
}
fn surf_slope(slope:vec2f,w:Runup)->vec2f {
    return slope*(1.-w.wet.w)+w.flow.xy;
}
