struct Streak {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
    @location(2) seed: f32,
}

fn quad(i: u32) -> vec2f {
    return array<vec2f,6>(vec2f(-1,-1),vec2f(1,-1),vec2f(-1,1),
                         vec2f(-1,1),vec2f(1,-1),vec2f(1,1))[i];
}
@group(1) @binding(0) var<storage,read> optical_depth:array<u32>;

fn penetration(pos:vec3f) -> f32 {
    let p=cells(pos);
    if !interior(p) {return 1.;}
    let u=fract(p);
    var tau=.0;
    for(var i=0u;i<8u;i++){
        let corner=vec3u(i&1u,(i>>1u)&1u,i>>2u);
        let w=mix(vec3f(1.)-u,u,vec3f(corner));
        tau+=f32(optical_depth[bin(vec3u(p)+corner)])*w.x*w.y*w.z;
    }
    let strength=exp(-tau*(1.37/FIXED));
    let q=abs((p+.5)/vec3f(VOLUME)-.5);
    return mix(strength,1.,smoothstep(.38,.499,max(q.x,max(q.y,q.z))));
}

fn spray_color(pos:vec3f, phase:f32) -> vec3f {
    let light=penetration(pos);
    let ray=normalize(pos-g.eye.xyz);
    let alignment=saturate(dot(ray,g.sun.xyz));
    let scatter=.55+.45*pow5(alignment);
    let sun=(.16+.84*light)*g.sunlight.rgb*scatter;
    let sky=g.ambient.rgb*(.88+.49*sqrt(light));
    let flash=g.modes.w*vec3f(.38,.63,.95);
    return (sun+sky+flash)*(.89+.22*phase);
}

fn hidden() -> Streak {
    return Streak(vec4f(0.,0.,-1.,1.),vec2f(0.),vec4f(0.),0.);
}

// The camera can pass through the plume. Project a conservative bound
// for a sphere of three standard deviations, even when it intersects
// the near plane. The actual integration uses the viewing ray below.
fn near_plume(vertex:u32,centre:vec4f,tau:f32)->Streak {
    let a=g.vp*vec4f(centre.xyz,1.);
    let r=centre.w*3.;
    if a.w <= -r {return hidden();}
    let side=quad(vertex);
    let extent=r*2.*g.lens.z/g.lens.xy;
    let xy=a.xy+side*extent;
    let z=mix(vec2f(a.w+r),vec2f(max(.001,a.w-r)),step(vec2f(0.),xy*side));
    let ndc=clamp(xy/z,vec2f(-1.),vec2f(1.));
    let depth=min(1.,a.z/max(.01,a.w-centre.w));
    let offset=(centre.xyz-g.eye.xyz)/centre.w;
    return Streak(vec4f(ndc,depth,1.),ndc*vec2f(.5,-.5)+.5,vec4f(offset,tau),-1.);
}

fn moving_drop(vertex: u32, origin: vec4f, initial: vec4f, life: vec4f, mist: bool) -> Streak {
    let age = life.y;
    if origin.w<=0. || age>life.z { return hidden(); }
    let progress = age/life.z;
    if (life.w>.706)!=mist { return hidden(); }
    if life.x<0. {return near_plume(vertex,origin,initial.w);}
    let wind = vec3f(g.wind.x,0.,g.wind.y);
    let accel = select(-9.81,-3.12,mist);
    let pos=drop_position(origin.xyz,initial.xyz,age,mist);
    let clip = g.vp*vec4f(pos,1.);
    let r = drop_radius(origin.w,progress,mist);
    if clip.w < 1. || any(abs(clip.xy)>clip.ww+r*3.) { return hidden(); }
    let velocity = initial.xyz + vec3f(0.,accel*age,0.) + wind*(.04+progress*.13);
    let projected = g.vp*vec4f(velocity,0.);
    let axis = normalize((projected.xy-clip.xy*(projected.w/clip.w))*g.lens.xy+vec2f(.01,.01));
    let side = vec2f(-axis.y,axis.x);
    let uv = quad(vertex);
    let size = max(.68,r*g.lens.z/clip.w);
    let pixels = (uv.x*axis*select(1.72,2.37,mist)+uv.y*side)*size;
    let phase = phase_weight(progress);
    let near = smoothstep(1.67,select(7.2,19.,mist),clip.w);
    let opacity = clamp(g.lens.y*select(.014,.019,mist)/size,select(.13,.27,mist),1.);
    let fade = near*opacity*(1.-smoothstep(105.,321.,clip.w));
    let weight = initial.w*phase*fade;
    if weight<.0001 {return hidden();}
    let color = vec4f(spray_color(pos,life.w),weight);
    return Streak(clip+vec4f(pixels*2.*clip.w/g.lens.xy,0.,0.),uv,color,life.w);
}

@vertex fn spray(@builtin(vertex_index) vertex: u32,
                 @location(0) origin: vec4f, @location(1) initial: vec4f, @location(2) life: vec4f) -> Streak {
    return moving_drop(vertex,origin,initial,life,false);
}
@vertex fn haze(@builtin(vertex_index) vertex: u32,
                @location(0) origin: vec4f, @location(1) initial: vec4f, @location(2) life: vec4f) -> Streak {
    return moving_drop(vertex,origin,initial,life,true);
}

@fragment fn spume(i: Streak) -> @location(0) vec4f {
    let p = i.uv*vec2f(.12,.25)+vec2f(i.seed*17.,i.seed);
    let dx=dpdx(p);
    let dy=dpdy(p);
    if i.seed<0. {
        // Integral of the isotropic Gaussian along the forward half ray.
        // A smooth approximation of the normal CDF avoids a billboard
        // abruptly vanishing as its centre passes behind the eye.
        let ray=ray_for(i.uv);
        let x=i.color.xyz;
        let z=dot(ray,x);
        let radius2=max(0.,dot(x,x)-z*z);
        let weight=exp(-.5*radius2)*smoothstep(-1.94,1.94,z);
        let tau=i.color.w*weight;
        let source=g.ambient.rgb*1.24+g.sunlight.rgb*.54+g.modes.w*vec3f(.38,.63,.95);
        return vec4f(source,1.)*tau;
    }
    let grain = textureSampleGrad(noise_map,wrap,p,dx,dy).rg;
    let stretch=vec2f(1.3,3.4);
    let wisps = textureSampleGrad(noise_map,wrap,p*stretch,dx*stretch,dy*stretch).rg;
    let q = i.uv + vec2f(.43,.68)*(grain-.5);
    let envelope = saturate(1.-dot(q,q))*saturate(1.2-dot(i.uv,i.uv));
    let breakup = dot(vec4f(grain,wisps)-.5,vec4f(2.44,2.7,1.39,2.3));
    let mist = i.seed>.706;
    let density = select(envelope,saturate(envelope*(.75+breakup)),mist);
    let tau=i.color.a*density;
    return vec4f(i.color.rgb*select(1.,tau,mist), tau);
}

@vertex fn rain(@builtin(vertex_index) i: u32,@builtin(instance_index) idx: u32) -> Streak {
    // 3D drops, periodically wrapped around the camera. Camera travel,
    // wind and depth all affect their screen direction and length.
    let id = f32(idx);
    let seed = vec2f(id,id*.75488);
    let a = vec3f(hash(seed),hash(seed+19.),hash(seed+211.));
    let b = hash(seed+39.);
    let box = vec3f(68.,44.,68.);
    let wind = g.drift.xy*(.564+b*.17);
    let fall = -g.eye.w*(10.+8.*b);
    let drift = vec3f(wind.x,fall,wind.y);
    let delta = (fract((drift-g.eye.xyz)/box+a-vec3f(g.sky_phase.z,0.,g.sky_phase.w))-.5)*box;
    let p = delta + g.eye.xyz;
    let distance = length(delta);
    let vis = smoothstep(1.,4.6,distance)*(1.-smoothstep(15.,32.,distance));
    let origin = g.vp*vec4f(p,1.);
    if vis<.01 || origin.w<.25 || any(abs(origin.xy)>origin.ww+1.) { return hidden(); }
    let direction = vec3f(g.wind.x*.66,-10.-8.*b,g.wind.y*.66);
    let projected = g.vp*vec4f(direction,0.);
    let vector = (projected.xy-origin.xy*(projected.w/origin.w))*g.lens.xy*.5;
    let axis = normalize(vector+.001);
    let side = vec2f(-axis.y,axis.x);
    let uv = quad(i);
    let len = clamp(length(vector)*.0097/origin.w,1.7,34.);
    let width = (.46+.38*b)*clamp(g.lens.y/1000.,.83,2.);
    let offset = uv.x*axis*len+uv.y*side*width;
    let alpha = (.102+.164*b)*vis*g.weather.y;
    let color = g.ambient.rgb*1.55 + g.sunlight.rgb*.33 + g.modes.w*vec3f(.5,.64,.94);
    return Streak(origin+vec4f(offset*2.*origin.w/g.lens.xy,0.,0.),uv,vec4f(color,alpha),b);
}

@fragment fn droplet(i: Streak) -> @location(0) vec4f {
    let mask = saturate(1.-dot(i.uv,i.uv));
    return vec4f(i.color.rgb, i.color.a*mask);
}

// Soft spindrift uses a lower sample rate. Seed the reverse-Z buffer
// before drawing particles to preserve occlusion by the sea and the ship.
@group(1) @binding(0) var full_z: texture_depth_multisampled_2d;
@group(1) @binding(1) var haze_z: texture_depth_2d;
@group(1) @binding(2) var haze_map: texture_2d<f32>;

struct HazeDepth {
    @builtin(frag_depth) depth: f32,
    @location(0) clear: vec4f,
}

@fragment fn reduce_depth(input: Full) -> HazeDepth {
    let p=vec2i(input.uv*g.lens.xy);
    return HazeDepth(textureLoad(full_z,p,0),vec4f(0.));
}

@fragment fn scatter(input: Full) -> @location(0) vec4f {
    let extent=vec2i(textureDimensions(haze_map));
    let p=input.uv*vec2f(extent)-.5;
    let corner=vec2i(floor(p));
    let s=fract(p);
    let z=textureLoad(full_z,vec2i(input.position.xy),0);
    var num=vec4f(0.);
    var den=0.;
    // Joint bilateral upsampling rejects samples behind a mast, sail or
    // breaking face. The weight floor preserves distant haze on thin gaps.
    for (var i=0; i<4; i++) {
        let step=vec2i(i%2,i/2);
        let t=clamp(corner+step,vec2i(0),extent-1);
        let neighbor=textureLoad(haze_z,t,0);
        let delta=abs(neighbor-z)/max(.00022,max(neighbor,z));
        let b=mix(vec2f(1.)-s,s,vec2f(step));
        let w=b.x*b.y/(1.+110.*delta*delta);
        num+=textureLoad(haze_map,t,0)*w;
        den+=w;
    }
    // Renormalize even where a subpixel rope has no matching sample.
    // Both foreground and background can be behind a very close plume.
    let tau=num.a/max(.005,den);
    let source=num.rgb/max(.00001,num.a);
    return vec4f(source,1.-exp(-tau));
}
