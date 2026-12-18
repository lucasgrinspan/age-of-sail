@group(1) @binding(0) var sky_tex: texture_2d<f32>;
@group(1) @binding(1) var sphere: sampler;
@group(1) @binding(2) var shadow_tex: texture_depth_2d;
@group(1) @binding(3) var shadow_filter: sampler_comparison;
@group(1) @binding(4) var shadow_far: texture_depth_2d;
@group(1) @binding(5) var beam_tex: texture_2d<f32>;

fn cloud_shadow(p: vec3f) -> f32 {
    let uv=projected_light_uv(p);
    let sun=textureSampleLevel(beam_tex,edge,uv,0.).rg;
    let blurred=dot(sun,vec2f(.46,.54));
    // Light bounced out of the cloud banks fills even deep shadows.
    let visibility=mix(1.-g.weather.z*.76,blurred,projected_light_edge(uv));
    let direct=.34+.23*g.air.z+.26*g.weather.w+.17*g.celestial.x;
    return mix(direct,1.067,visibility);
}

fn cloud_sample(d: vec3f) -> vec4f {
    let elevation = asin(saturate(d.y));
    let u = atan2(d.x, -d.z)/TAU;
    let v = sqrt(elevation*(2./PI));
    return textureSampleLevel(sky_tex,sphere,vec2f(u,v),0.);
}

fn sky_clear(d: vec3f) -> vec3f {
    let elevation = max(0., d.y);
    let cosine = clamp(dot(d,g.sun.xyz),-1.,1.);
    let to_sun = saturate(cosine);
    let sunset = g.air.z;
    let t = exp(-elevation*(7.2-.8*to_sun));
    var sky = mix(g.zenith.rgb*(.86+.23*cosine*cosine),horizon_color(d),t);
    sky += g.sunlight.rgb * (.007 * to_sun/(1.042-to_sun) + .022 * pow(to_sun,16.));
    sky += sunset * vec3f(.15,.016,.018) * exp(-5.*abs(elevation-.21));
    return sky;
}

fn fork(y: f32, tag: f32, scale: f32) -> f32 {
    let n = scale*y;
    return mix(hash(vec2f(floor(n),tag)),hash(vec2f(floor(n)+1.,tag)),fract(n))-.5;
}
fn channel(y: f32, tag: f32) -> f32 {
    return .21*y + .064*fork(y,tag,9.)+.026*fork(y,tag+1.,37.)+.014*fork(y,tag+5.,106.)
         + .008*fork(y,tag+8.,252.) + .003*fork(y,tag+9.,590.);
}

fn bolt(d:vec3f) -> vec3f {
    let az = g.ambient.w;
    let origin = vec2f(sin(az),-cos(az));
    let x = dot(d.xz, vec2f(-origin.y,origin.x));
    let y = d.y;
    let near = dot(d.xz,origin);
    var cloud_light = .62*pow(saturate(near+.029),46.);
    var core = 0.;
    if near>.79 && y>0. && y<.48 {
        let delta = abs(x-channel(y,az));
        let fade = smoothstep(-.05,.16,y)*(1.-smoothstep(.265,.46,y));
        core = (7.*exp(-delta*682.) + .93*exp(-delta*74.))*fade;
        for (var j=0; j<4; j++) {
            let n=f32(j);
            let h=.164+.059*n;
            let split=(h-y);
            let dx=channel(h,az)+(channel(y,n+5.)-channel(h,n+5.))*.58+split*select(-.42,.58,j%2==0);
            let forked=abs(x-dx);
            let thin = smoothstep(0.,.027,split)*(1.-smoothstep(.06,.152,split));
            core += (1.8*exp(-forked*1070.)+.17*exp(-forked*162.))*thin;
        }
        cloud_light+=.72*exp(-abs(x)*9.-abs(.245-y)*5.);
    }
    return vec3f(.55,.74,1.)*g.modes.w*(.09 + cloud_light + core);
}

// Stratified in solid-angle rings. The number of cells around each ring
// shrinks towards the pole, keeping the apparent spacing uniform.
fn stars(d:vec3f) -> vec3f {
    let elev = asin(saturate(d.y));
    let step = 1./68.;
    let row = floor(elev/step);
    let columns = max(1.,round(cos((row+.5)*step)*TAU/step));
    let pos = vec2f(fract(atan2(d.x,-d.z)/TAU)*columns,elev/step);
    let cell = floor(pos);
    let shift = vec2f(hash(cell),hash(cell+275.))*.7 + .15;
    let f = (fract(pos) - shift) * (step * g.lens.z);
    let flux = hash(cell+107.);
    let band = dot(d, normalize(vec3f(.46,.528,.71)));
    let warp = field(d.xy*.265+d.zy*vec2f(.33,-.092));
    let lane = exp(-27.*sqr(band+.16*(warp.r-.5)));
    let dust = lane*smoothstep(.26,.84,warp.g*.66+warp.r*.34);
    let cloud = dust * vec3f(.019,.018,.032);
    let size = .44+.33*flux*flux;
    let q = dot(f,f)/(size*size);
    let magnitude = pow(flux,5.)*smoothstep(.46-.17*lane,.96,flux);
    let point = exp(-q)*1.28+.058*exp(-q*.127);
    let tint = mix(vec3f(.55,.74,1.),vec3f(1.,.78,.59),smoothstep(.37,.92,shift.y));
    return (cloud + tint*point*magnitude)*smoothstep(.057,.276,d.y);
}

// The mare and highlands are procedural, fixed to the light's tangent
// frame. A soft terminator keeps the face visible in the HDR composite.
fn lunar_disk(d: vec3f, angle:f32) -> vec3f {
    let r = g.sun.w;
    let axis = normalize(cross(g.sun.xyz, vec3f(0.,1.,0.)));
    let pos = vec2f(dot(axis,d),dot(cross(axis,g.sun.xyz),d))/r;
    let w = .73/g.lens.z;
    let cover = 1.-smoothstep(r-w,r+w,angle);
    let rim = sqrt(saturate(1.-dot(pos,pos)));
    let light = smoothstep(-.05,.42,rim+.34*pos.x);
    let crag = field(pos*.162+vec2f(.48,.81));
    let maria = smoothstep(.37,.68,crag.r*.58+crag.g*.42);
    let regolith = mix(.46,1.66,maria)*(.65+crag.b*.45+crag.g*.55);
    return mix(vec3f(.036,.061,.129),vec3f(1.05,1.36,1.49)*regolith,light)*cover;
}

fn skylight(d: vec3f, disk: bool) -> vec3f {
    let sun = g.sun.xyz;
    let cos_angle = clamp(dot(d,sun),-1.,1.);
    let angle = sqrt(max(0.,2.-2.*cos_angle));
    let storm = g.weather.w;
    let high = sky_clear(d);
    var sky = high;
    // Wind-sheared wisps of cirrus above the main cumulus layer.
    let cirrus_p = (d.xz/max(.039,d.y)+g.eye.xz/5800.) * vec2f(.035,.18)+g.sky_phase.xy;
    let cirrus = field(cirrus_p);
    let veil = smoothstep(.59,.96,cirrus.r*.7+cirrus.g*.3) * .38 * (1.-storm)*smoothstep(.058,.26,d.y);
    sky += veil * g.sunlight.rgb;
    let radius = g.sun.w;
    let aureole = .0011/(.00012+sqr(angle)) + .103*exp(-angle*6.);
    let disk_glow = (1.-smoothstep(radius*.91,radius*1.12,angle))*66.;
    let moon = g.celestial.x;
    sky += g.sunlight.rgb*(select(.36,1.,disk)*aureole + select(0.,disk_glow,disk)) * g.sunlight.a * (1.-moon);
    if moon>.01 {
        sky += vec3f(.127,.25,.44)*(.00048/(.00081+sqr(angle)) + .147*exp(-angle*8.))*moon;
        if disk {
            sky += stars(d)*moon*(1.-veil*1.59)*smoothstep(radius,radius*3.5,angle);
            if angle<radius*1.45 {
                let face=lunar_disk(d,angle);
                let body=1.-smoothstep(radius-.75/g.lens.z,radius+.75/g.lens.z,angle);
                sky=sky*(1.-body*.95*moon)+face*moon;
            }
        }
    }
    let c = cloud_sample(d);
    var flash=vec3f(0.);
    if g.modes.w>.001 { flash = bolt(d); }
    sky = c.rgb + (c.a*sky) + flash * (.90-.29*c.a) + storm*vec3f(.46,.56,.64) * pow(saturate(cos_angle),31.) * exp(-6.*d.y);
    // Rain curtains thicken the atmosphere under a squall.
    let rain = pow(1.-saturate(d.y),5.) * g.weather.y;
    let curtain = field(vec2f(atan2(d.x,-d.z)*.63 + d.y*.21 + g.eye.w*.0007,d.y*.24));
    let haze = smoothstep(.35,.72,curtain.r*.67+curtain.g*.33)*rain;
    sky = mix(sky,g.horizon.rgb*.33,haze*.64);
    let sheets=field(d.xz*vec2f(1.67,.88)+d.y*vec2f(-.34,.16)+g.foam_phase.zw);
    let streaks=smoothstep(.31,.75,sheets.g*.41+sheets.r*.59);
    sky+=rain*streaks*vec3f(.028,.044,.061);
    return mix(horizon_color(d)+.66*flash,sky,smoothstep(-.001,.076,d.y));
}

// Short-lived capillary rings, each in the frame of the surface it lands
// on. Four adjacent cells let a ripple cross a cell boundary continuously.
fn rain_impact(pos:vec2f, phase:vec2f, pixel:f32, rain:f32)->vec3f {
    let visibility=rain*(1.-smoothstep(.015,.055,pixel));
    if visibility<.01 {return vec3f(0.);}
    let q=pos*3.25 + phase*256.;
    let base=floor(q-.5);
    var effect=vec3f(0.);
    for (var i=0;i<4;i++) {
        let at=base+vec2f(f32(i&1),f32(i>>1u));
        let seed=at-256.*floor(at/256.);
        let t=g.eye.w*1.57+hash(seed);
        let event=seed+floor(t)*vec2f(.526,.637);
        let offset=vec2f(hash(event+7.),hash(event+17.))*.85+.075;
        let delta=(q-at-offset)/3.25;
        let r=length(delta);
        let age=fract(t);
        let radial=r-.126*age;
        let envelope=exp(-2100.*sqr(radial))*(1.-smoothstep(.26,.96,age));
        let ring=sin(141.*radial)*envelope;
        let splash=exp(-4500.*r*r-19.*age);
        effect+=vec3f(.131*ring*delta/max(.001,r),splash);
    }
    return effect*visibility;
}

fn occlusion(p: vec3f) -> f32 {
    let q = g.light_vp * vec4f(p,1.);
    let uv = screen_uv(q);
    let z = q.z+.00027;
    let texel = 1. / vec2f(textureDimensions(shadow_tex));
    let s = textureSampleCompareLevel(shadow_tex,shadow_filter,uv+texel*vec2f(-.74,-.43),z)
          + textureSampleCompareLevel(shadow_tex,shadow_filter,uv+texel*vec2f(.43,-.74),z)
          + textureSampleCompareLevel(shadow_tex,shadow_filter,uv+texel*vec2f(.74,.43),z)
          + textureSampleCompareLevel(shadow_tex,shadow_filter,uv+texel*vec2f(-.43,.74),z);
    let fade=smoothstep(.80,.99,max(abs(q.x),abs(q.y)));
    var other=1.;
    if g.far_vp[3].w>.5 && fade>.001 {
        let outside = g.far_vp*vec4f(p,1.);
        let st=screen_uv(outside);
        let f=1./vec2f(textureDimensions(shadow_far));
        let depth=outside.z+.000218;
        let shadow=textureSampleCompareLevel(shadow_far,shadow_filter,st+f*vec2f(-.74,-.43),depth)
                 + textureSampleCompareLevel(shadow_far,shadow_filter,st+f*vec2f(.43,-.74),depth)
                 + textureSampleCompareLevel(shadow_far,shadow_filter,st+f*vec2f(.74,.43),depth)
                 + textureSampleCompareLevel(shadow_far,shadow_filter,st+f*vec2f(-.43,.74),depth);
        other=mix(.25*shadow,1.,smoothstep(.88,.995,max(abs(outside.x),abs(outside.y))));
    }
    return mix(s*.25,other,fade);
}

@fragment fn mirror_sky(in:Full) -> @location(0) vec4f {
    let d=ray_for(in.uv);
    return vec4f(skylight(vec3f(d.x,max(.001,-d.y),d.z),false),0.);
}
@fragment fn background(in: Full) -> @location(0) vec4f {
    let dir = ray_for(in.uv);
    return vec4f(skylight(dir,true),0.);
}
