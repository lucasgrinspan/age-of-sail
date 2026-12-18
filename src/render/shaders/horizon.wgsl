// Solve p = a + D(a) once per cell. The sky visible in a wave is
// bounded from below by the *displaced* crests, including the near wake.
@group(1) @binding(0) var sea:texture_2d_array<f32>;
@group(1) @binding(1) var details:texture_2d_array<f32>;
@group(1) @binding(2) var local_swash:texture_2d<f32>;
@group(1) @binding(3) var faces:texture_storage_2d<rgba16float,write>;

fn excursion(p:vec2f,step:f32)->vec3f {
    let a=textureSampleLevel(sea,wrap,p/g.lengths.x,0,0.);
    let b=textureSampleLevel(sea,wrap,p/g.lengths.y,1,0.);
    return coastal(p,step,0,a).xyz+coastal(p,step,1,b).xyz;
}

@compute @workgroup_size(8,8)
fn invert(@builtin(global_invocation_id) id:vec3u) {
    let size=vec2f(textureDimensions(faces));
    let step=g.wake.z/size.x;
    let uv=(vec2f(id.xy)+.5)/size;
    let p=g.wake.xy+(uv-.5)*g.wake.z;
    var a=p;
    for(var j=0;j<4;j++){
        a=p-excursion(a,step).xz;
    }
    let d=excursion(a,step);
    let h=textureSampleLevel(sea,wrap,a/g.lengths.z,2,log2(step*256./g.lengths.z));
    let s=coastal(a,step,2,textureSampleLevel(details,wrap,a/g.lengths.x,0,0.));
    let t=coastal(a,step,3,textureSampleLevel(details,wrap,a/g.lengths.y,1,0.));
    let w=textureSampleLevel(local_swash,edge,uv,0.);
    let bank=runup(p);
    let normal=surf_slope(s.xy+t.xy,bank);
    let white=1.-(1.-s.z)*(1.-t.z)*(1.-w.z)*(1.-bank.wet.y);
    let level=surf_level(g.weather.x+d.y,bank)+h.y*surf_detail(bank)+w.x;
    textureStore(faces,vec2i(id.xy),vec4f(level,normal,saturate(white)));
}
