// A light-space integral of droplet cross-section. Z starts on the
// sunward face. Each column is accumulated in 1/65536 optical depths.
const METRES=vec3f(1.25,1.25,1.875);
const FIXED=65536.;
const LAYER=VOLUME.x*VOLUME.y;

fn cells(pos:vec3f)->vec3f {
    let light=g.sun.xyz;
    let side=normalize(cross(vec3f(0.,1.,0.),light));
    let v=cross(light,side);
    let p=pos-vec3f(g.wake.x,g.weather.x+2.5,g.wake.y);
    return vec3f(dot(p,side),dot(p,v),-dot(p,light))/METRES+.5*(vec3f(VOLUME)-1.);
}
fn interior(p:vec3f)->bool {
    return all(p>=vec3f(.0)) && all(p<vec3f(VOLUME)-vec3f(1.));
}
fn bin(k:vec3u)->u32 {return k.x+VOLUME.x*k.y+LAYER*k.z;}

fn drop_position(origin:vec3f, initial:vec3f, t:f32, mist:bool)->vec3f{
    let wind=vec3f(g.wind.x,0.,g.wind.y);
    let accel=select(-9.81,-3.12,mist);
    let drift=wind*select(.048,.154,mist)*t*t;
    return origin+initial*t+drift+vec3f(0.,.5*accel*t*t,0.);
}
fn drop_radius(r:f32, progress:f32, mist:bool)->f32{
    return r*select(1.,.68+progress*1.42,mist);
}
fn phase_weight(progress:f32)->f32{
    return smoothstep(0.,.125,progress)*(1.-smoothstep(.36,1.,progress));
}
