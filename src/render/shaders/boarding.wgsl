struct DeckParameters {
    model:mat4x4f,
    timing:vec4f,
}
@group(2) @binding(0) var<uniform> deck:DeckParameters;
@group(2) @binding(1) var flow:texture_2d<f32>;
@group(2) @binding(2) var opaque_deck:texture_2d<f32>;

@group(2) @binding(3) var labels:texture_2d<f32>;

struct Sheet {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) local:vec3f,
    @location(2) uv:vec2f,
    @location(3) rim:f32,
}

fn waterline(uv:vec2f)->vec4f {
    return textureSampleLevel(flow,edge,uv,0.);
}

@vertex fn surface(@location(0) plank:vec4f)->Sheet {
    let uv=plank.xz/vec2f(g.course.z,g.ship.w)+.5;
    let flow_here=waterline(uv);
    let local=plank.xyz+vec3f(0.,flow_here.x+.009,0.);
    let world=(deck.model*vec4f(local,1.)).xyz;
    return Sheet(g.vp*vec4f(world,1.),world,local,uv,plank.w);
}

fn refl_on_deck(r:vec3f,p:vec3f,range:f32,sky:vec3f)->vec3f {
    let q=p+r*range;
    let clip=g.vp*vec4f(q,1.);
    let uv=screen_uv(clip);
    let match_color=textureSampleLevel(opaque_deck,edge,uv,0.);
    let err=abs(length(g.eye.xyz-q)-abs(match_color.w));
    let in_view=all(uv>vec2f(0.)) && all(uv<vec2f(1.)) && clip.w>.0;
    let shape=1.-smoothstep(.28,.74+range*.27,err);
    return mix(sky,match_color.rgb,select(.0,shape*.75,match_color.w<0. && in_view));
}

// Filter strongly sheared coordinates at the screen footprint so
// separation round a fitting never paints razor-thin frozen streaks.
fn lather(q:vec2f, grit:f32, pixel:f32)->vec4f {
    let lod=max(.0,log2(max(.0001,pixel)*180.));
    let flock=textureSampleLevel(noise_map,wrap,q/6.83,lod);
    let swirl=textureSampleLevel(noise_map,wrap,q/2.63+(flock.gr-.5)*.234,lod+1.15);
    let salt=textureSampleLevel(noise_map,wrap,q/1.38+(grit-.5)*.092+(swirl.gr-.5)*.18,lod+1.73);
    let pin=1.-smoothstep(.012,.22,salt.b);
    let lace=.26*(pin-.31)+.72*(salt.g-.5)+1.31*(swirl.r-.5)+1.51*(flock.g-.5);
    return vec4f(lace,swirl.r,swirl.gr+salt.rg-1.);
}

@fragment fn sheet(w:Sheet)->@location(0) vec4f {
    let data=waterline(w.uv);
    let extent=vec2f(g.course.z,g.ship.w);
    let footprint=max(length(dpdx(w.local.xz)),length(dpdy(w.local.xz)));
    let path_pair=w.local.xzxz-textureSampleLevel(labels,edge,w.uv,0.);
    let ds=abs(dpdx(path_pair))+abs(dpdy(path_pair));
    let phase=sqr(sin(PI*g.eye.w/.73));
    let pattern=mix(lather(path_pair.zw,data.z,max(ds.z,ds.w)),lather(path_pair.xy,data.z,max(ds.x,ds.y)),phase);
    let p=w.p;
    let v=normalize(g.eye.xyz-p);
    let d=distance(g.eye.xyz,p);
    let rain=rain_impact(w.local.xz,vec2f(.14,.86),footprint,g.weather.y);
    if data.x<.0018 { discard; }
    let step=clamp(footprint,.026,.15);
    let dx=vec2f(step/extent.x,0.);
    let dz=vec2f(0.,step/extent.y);
    let l=waterline(w.uv-dx);
    let r=waterline(w.uv+dx);
    let a=waterline(w.uv-dz);
    let b=waterline(w.uv+dz);
    let grad=vec2f(r.x-l.x,b.x-a.x)/(.0001+2.*step);
    let breakup=vec2f(r.z-l.z,b.z-a.z)*(.12+.72*data.y);
    let perturb=grad+breakup-rain.xy+pattern.zw*(.155+.4*data.y);
    let n=normalize((deck.model*vec4f(-perturb.x,1.,-perturb.y,0.)).xyz);
    let ndv=saturate(abs(dot(n,v)));
    let uv=w.clip.xy/g.lens.xy;
    let clear=textureSampleLevel(opaque_deck,edge,uv,0.);
    let on_planks=clear.a<0. && abs(clear.a)>d-.025;
    if !on_planks && data.x<.012 {discard;}
    let path=min(data.x/max(.13,ndv),2.);
    let warp=(g.vp*vec4f(n,0.)).xy;
    let bend=uv+vec2f(.5,-.5)*warp*min(.29,path)*.24/max(1.,d);
    let under=textureSampleLevel(opaque_deck,edge,bend,0.);
    let sample_ok=under.a<0. && abs(under.a)>d-.01 && abs(under.a)<d+1.6;
    let wood=select(clear.rgb,under.rgb,sample_ok);
    let density=vec3f(2.88,1.58,1.31)*(.82+data.y*.65);
    let through=exp(-density*path);
    let cloud=cloud_shadow(p);
    let shade=occlusion(p)*cloud;
    let half_dir=normalize(v+g.sun.xyz);
    let spec=pow(saturate(dot(n,half_dir)),148.);
    let reflectance=.024+.79*pow5(1.-ndv);
    let bounce=reflect(-v,n);
    let sky=skylight(normalize(vec3f(bounce.x,max(.01,bounce.y),bounce.z)),false);
    var reflection=refl_on_deck(bounce,p,5.6,sky);
    reflection=refl_on_deck(bounce,p,1.84,reflection);
    let light=g.ambient.rgb+g.sunlight.rgb*shade*(.32+.68*saturate(dot(n,g.sun.xyz)));
    let body=light*vec3f(.025,.19,.21)*(.61+data.y);
    let water=mix(body,wood,through);
    let glitter=g.sunlight.rgb*g.sunlight.w*spec*shade*.36;
    let coat=mix(water,reflection,reflectance)+glitter;

    // A lacy white lip follows the advected foam field. Suppress discrete
    // bubbles when the camera cannot resolve them or the sheet is thinning.
    let lace=mix(1.69*(data.z-.5)+pattern.x,0.,smoothstep(.056,.48,footprint));
    let foam=data.y*.65+min(.235,length(grad)*.55);
    let foam_mask=smoothstep(.22,.96,foam+lace)*smoothstep(.002,.049,data.x)*smoothstep(.04,.29,foam);
    let white=light*vec3f(.62,.74,.81)*(.48+.65*data.z+.21*pattern.y);
    var result=mix(coat,white,foam_mask)+light*rain.z*.36;
    result=mix(clear.rgb,result,smoothstep(.0018,.014,data.x));
    return vec4f(atmosphere(result,p,d),-d);
}
