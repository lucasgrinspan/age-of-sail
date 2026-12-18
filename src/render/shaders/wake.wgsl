// Local harbour-scale wake solver. Draw each pressure footprint once even
// when only a fraction of the ship is in sight. Field follows the current.
struct Stamp {
    @builtin(position) clip: vec4f,
    @location(0) meters: vec2f, // distance aft of cutwater, distance to starboard
    @location(1) hull: vec4f,   // length, beam, surge, impact
    @location(2) p: vec2f,
    @location(3) wet: vec4f,
}

fn place(i:u32,center_dir:vec4f,hull:vec4f,wet:vec4f,frame:vec4f)->Stamp {
    let coords = array<vec2f,6>(
        vec2f(0,0),vec2f(1,0),vec2f(0,1),
        vec2f(0,1),vec2f(1,0),vec2f(1,1));
    let uv = coords[i];
    let q = vec2f(mix(-.32,1.65,uv.y)*hull.x,(uv.x-.5)*3.8*hull.y);
    let forward = center_dir.zw;
    let right = vec2f(-forward.y,forward.x);
    let world = center_dir.xy + forward*(hull.x*.5-q.x) + right*q.y;
    let clip = (world-frame.xy)*vec2f(2.,-2.)/frame.z;
    return Stamp(vec4f(clip,0.,1.),q,hull,world,wet);
}

@vertex fn footprint(@builtin(vertex_index) i:u32,@location(0) d:vec4f,@location(1) h:vec4f,@location(2) wet:vec4f)->Stamp {
    return place(i,d,h,wet,g.wake);
}
@vertex fn distant(@builtin(vertex_index) i:u32,@location(0) d:vec4f,@location(1) h:vec4f,@location(2) wet:vec4f)->Stamp {
    return place(i,d,h,wet,g.trail);
}

fn disturbance(input:Stamp)->vec4f {
    let x = input.meters.x;
    let y = input.meters.y;
    let l = input.hull.x;
    let b = input.hull.y;
    let u = x/l;
    let speed = abs(input.hull.z);
    if input.hull.w < -1.5 {
        // The moving edge of an immersed sail sheds air. No additional
        // hull pressure is injected into the gravity-wave solver.
        let d=vec2f(x/l-.5,y/b);
        let q=field((input.p*.093+g.wake_phase.xy)*3.).rg;
        let r=d+vec2f(.14,0.)+(q-.5)*.42;
        let foam=exp(-1.75*dot(r,r))*input.wet.x*(.38+1.22*q.x);
        return vec4f(0.,0.,foam*.59,foam*.76);
    }
    if input.hull.w<0. {
        let d=vec2f(x-.5*l,y)/b;
        let r=length(d);
        let wet=exp(-sqr(r/.46));
        let head=min(.46,speed*speed/(2.*9.81));
        let thrust=head*exp(-sqr((d.x+.27)*2.5)-sqr(d.y*2.25));
        let speed_mix=smoothstep(.24,2.76,speed);
        let wet_edge=exp(-sqr((r-.51)*6.5));
        let swing=sin(6.28318*(g.eye.w*.261-d.x*.34)+input.p.x-g.chart.x);
        let aft=smoothstep(.0,.65,d.x)*(1.-smoothstep(.67,1.13,d.x));
        let street=exp(-sqr((d.y-swing*.31)*2.9))*aft;
        let boil=(wet_edge*.78+street*.62)*speed_mix;
        return vec4f(thrust,wet,boil,boil*.84);
    }
    let slam = saturate(input.hull.w*.19);
    let activity = smoothstep(.14,3.2,speed) * (.33+.67*smoothstep(.6,9.,speed));
    let wash = saturate(activity+slam*.58);
    let v = abs(y)/b;
    let half_width = .51*pow(max(.0,1.-sqr(2.*u-1.)),.62);
    let side = v-half_width;
    let grain = field(input.p*.093+g.wake_phase.xy).g;
    // A moving depression forces gravity waves. The broad term represents
    // displaced volume, the slimmer terms sharpen the bows and stern.
    let hull = exp(-sqr((u-.47)*2.93)-sqr(v*2.25));
    let entry = exp(-sqr((u-.085)*9.3)-sqr(v*4.3));
    let exit = exp(-sqr((u-.88)*7.3)-sqr(v*2.92));
    let tip = exp(-sqr((x-.021*l)/max(.39,.025*l))-sqr(v*8.));
    let sharp = tip*(.104+.046*slam)*smoothstep(.37,2.3,speed);
    let pressure = b*((hull*.055+entry*(.068+.036*slam)+exit*.034) * min(1.1,activity+.29*slam)+sharp);
    let spray = exp(-sqr((u-.16)*5.35)-sqr((side-.028)*6.65));
    let bow = exp(-sqr((v-.17-1.085*u)*6.2)) * smoothstep(-.02,.13,u)*(1.-smoothstep(.25,1.18,u));
    let along = exp(-sqr((side+.013)*8.)) * smoothstep(.03,.32,u)*(1.-smoothstep(.7,1.,u));
    let stern = exp(-sqr((u-.94)*7.)-sqr((v-.26)*4.94));
    let white = (spray*.96+bow*.81+along*.61+stern*.95)*wash;
    let churn = (exp(-sqr((u-.88)*4.6)-sqr(v*2.)) + along+bow*.65)*wash;
    // A soft moving contact mask also shades the water under the hull.
    let contact = exp(-sqr(max(.0,side)*3.4))*smoothstep(-.09,.1,u)*(1.-smoothstep(.89,1.06,u));
    let immersion=mix(input.wet.z,input.wet.w,smoothstep(-.31,.31,y/b));
    let bow_depth=mix(input.wet.x,immersion,smoothstep(.04,.45,u));
    let wet=mix(bow_depth,input.wet.y,smoothstep(.58,.96,u));
    return vec4f(pressure,contact,white*(.51+1.05*grain),churn*(.57+.71*grain))*wet;
}

@fragment fn disturb(input:Stamp)->@location(0) vec4f {
    return disturbance(input);
}

@fragment fn trail(input:Stamp)->@location(0) vec4f {
    let air=disturbance(input).zw;
    return vec4f(air,0.,1.);
}

@group(1) @binding(0) var old_tracks:texture_2d<f32>;
@fragment fn carry(i:Full)->@location(0) vec4f {
    let q = i.uv + g.trail_history.xy;
    let dt = g.trail_history.z;
    let age = exp(-dt*vec2f(.314,.156));
    // Integer-cell translation prevents resampling diffusion. Half an
    // 8-bit code of loss avoids leaving a permanent quantised tail.
    let a = textureSampleLevel(old_tracks,edge,q,0.).rg * age - .002;
    let w = smoothstep(.0,.03,min(min(q.x,q.y),min(1.-q.x,1.-q.y)));
    return vec4f(a*w,0.,1.);
}
