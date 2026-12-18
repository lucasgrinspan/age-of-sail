// Four independent spectral cascades. Geometry samples them at the local
// vertex footprint. Slope, foam and unresolved glitter follow the *pixel*
// footprint, so ripples do not vanish when a mesh ring gets coarser.
@group(2) @binding(0) var ocean_d: texture_2d_array<f32>;
@group(2) @binding(1) var ocean_s: texture_2d_array<f32>;
@group(2) @binding(2) var reflected_scene: texture_2d<f32>;
@group(2) @binding(3) var opaque_scene: texture_2d<f32>;
@group(2) @binding(4) var ship_sea: texture_2d<f32>;
@group(2) @binding(5) var wave_faces: texture_2d_array<f32>;
@group(2) @binding(6) var sand_light: texture_2d<f32>;
@group(2) @binding(7) var wake_field: texture_2d<f32>;
@group(2) @binding(8) var trails: texture_2d<f32>;
@group(2) @binding(9) var soundings: texture_2d<f32>;
const LIGHT_AREA:f32=104.;
fn light_origin()->vec2f{
    let step=LIGHT_AREA/576.;
    return floor(mix(g.ship.xz,g.eye.xz,.19)/step)*step;
}
// Positive downward from chart datum. Intersect the same coastal
// contours the keel sees. The tide moves the water, not the chart.
fn chart_depth(p:vec2f)->f32{
    let q=(p-g.shelf.xy)*g.shelf.z;
    let fade=smoothstep(.46,.5,max(abs(q.x),abs(q.y)));
    return mix(textureSampleLevel(soundings,edge,q+.5,0.).r*25.5-3.5,22.,fade);
}

struct Water {
    @builtin(position) clip: vec4f,
    @location(0) rest: vec2f,
    @location(1) p: vec3f,
    @location(2) signal: vec4f,
    @location(3) breeze: vec4f,
}

fn wake_pos(p: vec2f) -> vec2f { return (p-g.wake.xy)/g.wake.z+.5; }
fn wakes(p: vec2f) -> vec4f {
    let uv = wake_pos(p);
    let fade = 1.-smoothstep(.45,.499,max(abs(uv.x-.5),abs(uv.y-.5)));
    return textureSampleLevel(ship_sea,edge,uv,0.)*fade;
}

fn displacement(p: vec2f, footprint: f32, band: i32) -> vec4f {
    let period = g.lengths[band];
    let lod = max(0.,log2(footprint*256./period));
    let offshore=textureSampleLevel(ocean_d,wrap,p/period,band,lod);
    if band<2 {return coastal(p,footprint,band,offshore);}
    return offshore;
}

// Differentiating the smooth join adds (offshore-local) times the
// gradient of the offshore weight. Only the joining ring needs the
// four extra samples, and open-sea voyages skip this branch entirely.
fn join_gradient(p:vec2f,footprint:f32)->vec2f {
    if g.shore.z==0. { return vec2f(0.); }
    let q=(p-g.shore.xy)*g.shore.z;
    let radius=max(abs(q.x),abs(q.y));
    if radius<=.41 || radius>=.5 {return vec2f(0.);}
    let t=(radius-.41)/.09;
    let axis=select(vec2f(sign(q.x),0.),vec2f(0.,sign(q.y)),abs(q.x)<abs(q.y));
    let lod=log2(max(1.,footprint*g.shore.w));
    var difference=0.;
    for (var i=0;i<2;i++) {
        let period=g.lengths[i];
        let level=log2(max(1.,footprint*256./period));
        difference+=textureSampleLevel(ocean_d,wrap,p/period,i,level).y-
                    textureSampleLevel(coast_map,edge,q+.5,i,lod).y;
    }
    return axis*(6.*t*(1.-t)*g.shore.z/.09)*difference;
}

@vertex fn wave(@location(0) tile: vec4f, @builtin(vertex_index) id: u32) -> Water {
    let size = u32(tile.w);
    let vertex = vec2u(id%(size+1u),id/(size+1u));
    var grid = tile.xy + vec2f(vertex);
    // Collapse every odd edge vertex to match the coarser ring.
    if abs(grid.x)==2.*tile.w { grid.y -= f32(vertex.y%2u); }
    if abs(grid.y)==2.*tile.w { grid.x -= f32(vertex.x%2u); }
    let delta = grid*tile.z;
    let p = g.eye.xz + delta;
    let dist = length(delta);
    let footprint = max(g.lens.w*.64,dist/134.);
    let d0 = displacement(p,footprint,0);
    let d1 = displacement(p,footprint,1);
    let d2 = displacement(p,footprint,2);
    let d3 = displacement(p,footprint,3);
    let d = d0+d1+d2+d3;
    let wake = wakes(p+d.xz);
    let drop = dot(delta,delta) * (1./12742000.);
    let bank=runup(p+d.xz);
    let level=surf_level(g.weather.x+d0.y+d1.y,bank);
    let q = vec3f(p.x+d.x,level+(d2.y+d3.y)*surf_detail(bank)+wake.x-drop,p.y+d.z);
    let freshness = min(1.,d0.w + d1.w + d2.w*.75 + d3.w*.41);
    // Sample gusts once per geometric vertex. Beyond the resolvable
    // patch the lobe converges to the regional wind.
    var air=vec4f(g.breeze.mean.xy,0.,g.breeze.mean.w);
    if dist<1600. {
        air=mix(wind_at(g.breeze,q.xz),air,smoothstep(680.,1600.,dist));
    }
    return Water(g.vp*vec4f(q,1.),p,q,vec4f(level-g.weather.x-d1.y,d1.y,freshness,wake.x),air);
}

fn near_reflection(p: vec3f, r: vec3f, sky: vec3f, rough: f32) -> vec3f {
    // Project a point *on the reflected ray* into the mirrored scene. A
    // second estimate uses the distance stored by the first hit.
    let flat = vec3f(p.x,g.weather.x,p.z);
    let image_eye = vec3f(g.eye.x,2.*g.weather.x-g.eye.y,g.eye.z);
    let d0 = length(flat-image_eye);
    let range = clamp(length(p.xz-g.ship.xz)*.66,1.2,22.);
    let base = mix(flat,p,.46);
    let uv = screen_uv(g.mirror_vp*vec4f(base+r*range,1.));
    let a = textureSampleLevel(reflected_scene,edge,uv,0.);
    let offset = clamp(a.a-d0,0.,range*1.65);
    let uv2 = screen_uv(g.mirror_vp*vec4f(base+r*offset,1.));
    let b = textureSampleLevel(reflected_scene,edge,uv2,0.);
    var hit = select(a,b,b.a>d0-.17 && a.a>0.);
    if g.air.w>.5 && (a.a==0. || a.a>d0+31.) {
        // In the bay the horizon itself can be closer than a kilometre.
        // Use the direction at infinity for a first estimate, then correct
        // for the measured parallax of the far bank.
        let distant = screen_uv(g.mirror_vp*vec4f(base+r*340.,1.));
        let shore = textureSampleLevel(reflected_scene,edge,distant,0.);
        let q = screen_uv(g.mirror_vp*vec4f(base+r*max(24.,shore.a-d0),1.));
        let bank = textureSampleLevel(reflected_scene,edge,q,0.);
        hit=select(shore,bank,shore.a>d0+24.&&bank.a>d0);
    }
    let bounds = min(uv,1.-uv);
    let visible = smoothstep(.0,.014,min(bounds.x,bounds.y))*smoothstep(-.1,0.,hit.a-d0);
    return mix(sky,hit.rgb,visible * (1.-.36*rough));
}

fn shallows(p: vec3f, transmitted: vec3f, shade: f32, scattering: vec3f) -> vec3f {
    // The bay has a clear, sunlit floor. Oblique view rays refract towards
    // the bottom and attenuate through a longer column of water.
    let path=transmitted.xz/max(.36,-transmitted.y);
    let first=min(7.,max(0.,chart_depth(p.xz)+p.y));
    let depth=max(.14,chart_depth(p.xz + path*first)+p.y);
    let distance = depth/max(.36,-transmitted.y);
    let s = p.xz + transmitted.xz*distance;
    let tilees = field((s-g.chart.xy)/93.).rg;
    let bottom = field((s-g.chart.xy)/31.);
    let q=(s-light_origin())/LIGHT_AREA;
    let edge_fade=smoothstep(.29,.43,max(abs(q.x),abs(q.y)));
    let uv=q+.5;
    let dx=vec2f(.57/1024.,.24/1024.);
    let dy=vec2f(-dx.y,dx.x);
    let focus=(textureSampleLevel(sand_light,edge,uv+dx,0.).x+textureSampleLevel(sand_light,edge,uv-dx,0.).x
             +textureSampleLevel(sand_light,edge,uv+dy,0.).x+textureSampleLevel(sand_light,edge,uv-dy,0.).x)*.25;
    let caustic=mix(min(focus,3.8),shade,edge_fade);
    let grass = smoothstep(.59,.78,tilees.r+.4*(bottom.g-.5));
    let sand = mix(vec3f(.77,.67,.44),vec3f(.044,.11,.06),grass);
    let bed = sand * ((.096+bottom.g*.24) + caustic*vec3f(.72,.46,.31)*g.sunlight.w);
    let sun=shade*.35+min(1.,caustic)*.65;
    let trans = exp(-vec3f(.37,.161,.133)*distance);
    let lagoon = mix(scattering,vec3f(.005,.133,.161),.68);
    return mix(lagoon*(.71+.29*sun),bed,trans)*mix(vec3f(1.),vec3f(.044,.112,.207),g.celestial.x);
}

fn under_surface(uv: vec2f, p: vec3f, n: vec3f, d: f32, fog: vec3f) -> vec3f {
    let warp = (g.vp * vec4f(n-vec3f(0.,1.,0.),0.)).xy*vec2f(.5,-.5);
    let q = clamp(uv + warp*.27/max(1.,d*.16),vec2f(0.),vec2f(1.));
    let solid = textureSampleLevel(opaque_scene,edge,q,0.);
    let depth = abs(solid.a)-d;
    let path = max(0.,depth);
    let trans = exp(-vec3f(.53,.30,.24)*path);
    let submerged = select(vec3f(0.),trans,depth>0. && g.eye.y+abs(solid.a)*ray_for(q).y<p.y+.25);
    return mix(fog,solid.rgb,submerged);
}

// Beckmann slope distribution. Pixel footprint scales the unresolved slope
// variance. The narrow component glitters, the wider lobe survives distance.
fn sunlight(n: vec3f, v: vec3f, ndv: f32, variance: f32) -> vec3f {
    let l = g.sun.xyz;
    let h = normalize(v+l);
    let c = saturate(dot(h,n));
    let nl = saturate(dot(n,l));
    let vh = saturate(dot(v,h));
    let fresnel = .0204 + .9796*pow5(1.-vh);
    let z = max(.01,c*c);
    let tangent2 = (1.-z)/z;
    let d = (exp(-tangent2/variance) + .044*exp(-tangent2/(variance*8.)))/(PI*variance*z*z);
    let shadow = min(1., 2.*c*min(nl,ndv)/max(.002,vh));
    let spec = fresnel*d*shadow/(5.*max(.031,ndv));
    return g.sunlight.rgb*g.sunlight.a*min(14.,spec);
}

fn froth(p: vec2f, cover: f32, fresh: f32, agitated: f32, width: f32) -> vec2f {
    let t = g.eye.w;
    let rest = p;
    let q = vec2f(dot(rest,vec2f(.98,.2)),dot(rest,vec2f(-.2,.98)));
    let spread = textureSampleLevel(noise_map,wrap,q/vec2f(83.,54.) + g.froth_phase.xy + t*.001,max(0.,log2(width*17.)));
    let distortion = (spread.rg-.5)*1.65;
    let bubble = textureSampleLevel(noise_map,wrap,q/vec2f(17.,9.)+g.froth_phase.zw+distortion*.16 + t*.002,max(0.,log2(width*84.)));
    let salt = textureSampleLevel(noise_map,wrap,q.yx/vec2f(4.9,5.7)+g.foam_phase.xy-distortion*.091 - t*.014,max(0.,log2(width*210.)));
    let cells = 1.-smoothstep(.046,.21,bubble.b);
    let pin = 1.-smoothstep(.04,.28,salt.b);
    let breakup = 1.13*(spread.g-.5) + 1.05*(bubble.r-.5) + .89*(salt.g-.5);
    let lace = .35*cells + .17*pin + breakup;
    let mass = saturate(.805*cover + .17*fresh + agitated*.749);
    let grit = smoothstep(.23,.81,mass + lace);
    let white = mix(saturate(grit*min(1.,mass*5.) + mass*.074),mass,smoothstep(.74,3.7,width));
    let flecks=smoothstep(.44,.77,salt.a*(.69+.62*salt.g))*smoothstep(.21,.36,mass)*(1.-smoothstep(.42,.94,mass));
    return vec2f(white*(1.-.56*flecks),.58+.46*salt.r+.16*pin+.26*bubble.g);

}

// The exterior wave stops at the planking. The separate deck solver
// supplies water that came over the rail. Deeply submerged rails can
// still be buried by a solid crest.
fn inboard(p:vec3f)->bool {
    let local=(g.body*vec4f(p-g.ship.xyz,0.)).xyz;
    let station=local.z/g.ship.w+.5;
    if local.y<.0 || station<.0 || station>=1. {return false;}
    let x=station*16.;
    let i=u32(x);
    let edge_data=mix(g.rail[i],g.rail[i+1u],fract(x));
    let above=(local.y-edge_data.y)/edge_data.z;
    let taper=1.-smoothstep(1.,1.85,above);
    return abs(local.x)<(edge_data.x-.049)*taper;
}

@fragment fn ocean_color(water: Water) -> @location(0) vec4f {
    let p = water.p;
    let uv = water.rest;
    let dist = length(g.eye.xyz-p);
    let v = normalize(g.eye.xyz-p);
    let footprint = max(length(dpdx(uv)),length(dpdy(uv)));
    let fine_width = min(footprint,max(.001,dist/g.lens.z)*1.95);
    let s0 = coastal(uv,footprint,2,textureSample(ocean_s,wrap,uv/g.lengths.x,0));
    let s1 = coastal(uv,footprint,3,textureSample(ocean_s,wrap,uv/g.lengths.y,1));
    let s2 = textureSample(ocean_s,wrap,uv/g.lengths.z,2);
    let s3 = textureSample(ocean_s,wrap,uv/g.lengths.w,3);
    if g.rail[0].w>.0 && dist < distance(g.eye.xyz,g.ship.xyz)+g.ship.w && inboard(p) {
        discard;
    }
    let wind = length(water.breeze.xy);
    let storm = g.weather.w;
    let state = saturate(wind/13.);
    var swash = wakes(p.xz);
    let reaches = abs(p.xz-g.wake.xy)/g.wake.z;
    let outside = smoothstep(.335,.442,max(reaches.x,reaches.y));
    if g.trail.z>0. && outside>.0 {
        let offset=p.xz-g.trail.xy;
        let eddy = field(p.xz*.053+g.wake_phase.zw+g.eye.w*.001).rg-.5;
        let q = (offset+eddy*5.6)/g.trail.z+.5;
        let a=textureSampleLevel(trails,edge,q,0.).rg;
        let edge_fade=1.-smoothstep(.444,.493,max(abs(q.x-.5),abs(q.y-.5)));
        swash=vec4f(swash.xy,mix(swash.zw,a*edge_fade,outside));
    }
    let grad_w=textureSampleLevel(wake_field,edge,wake_pos(p.xz),0.).zw*(1.-outside);
    let bank=runup(p.xz);
    let long = surf_slope(s0.xy+s1.xy+join_gradient(uv,footprint),bank);
    let cat = field(uv/270.+g.wave_phase.xy).r;
    // A wind line darkens and roughens the surface before it reaches
    // the sails. Fast ripples turn more readily than the long waves.
    let gust=clamp(water.breeze.z,-.45,.61);
    let across=vec2f(-g.breeze.mean.y,g.breeze.mean.x);
    let veer=dot(across,water.breeze.xy)/max(.5,dot(across,across));
    let short=s2.xy*(.97+gust*1.36)+s3.xy*(.87+gust*1.84);
    let ripple=(short+vec2f(-short.y,short.x)*veer*.84)*(.52+.78*cat);
    let drops=rain_impact(uv,g.cover_phase.zw,fine_width,water.breeze.w);
    let slope = long+ripple*sqrt(surf_detail(bank))+grad_w+drops.xy;
    var n = normalize(vec3f(-slope.x,1.,-slope.y));
    // A filtered normal can point behind the geometric horizon. Fold just
    // these microsurfaces back before computing reflection and masking.
    n = normalize(n-2.*min(0.,dot(n,v))*v);
    let ndv = saturate(dot(n,v));
    let r = reflect(-v,n);
    let t = refract(-v,n,1./1.333);
    let contact = swash.y*(1.-outside);
    let surface_height = water.signal.x + water.signal.y;
    let sun_step = g.sun.xz * mix(7.,18.,storm);
    let ahead = displacement(uv+sun_step,.6,0).y+displacement(uv+sun_step,.6,1).y;
    let sun_rise = g.sun.y * length(sun_step);
    let far_shadow = smoothstep(-.065,.087,(ahead - surface_height - sun_rise)/length(sun_step));
    let world = wake_pos(p.xz);
    let distance_to_center = max(reaches.x,reaches.y);
    let near = 1.-smoothstep(.315,.471,distance_to_center);
    let exposure=textureSampleLevel(wave_faces,edge,world,1,0.);
    let local_height=textureSampleLevel(wave_faces,edge,world,0,0.).x;
    let src = vec3f(p.x,mix(p.y,local_height,.86),p.z);
    let shaded=mix(far_shadow,exposure.x,near);
    let shade = occlusion(p) * cloud_shadow(p) * (1.-.73*shaded);
    let crest = saturate((s0.w+s1.w*.73+s2.w*.37)*1.96);
    let transmission = pow(saturate(dot(g.sun.xyz,-v)*.5+.5),3.);
    let facing = saturate(dot(g.sun.xyz,n));
    let height = water.signal.x + water.signal.y;
    let ridge = smoothstep(-.2,2.6,height);
    let lip=saturate(.33*crest+.12*(height-ahead)+.21*ridge);
    let tint = .017 + .373*crest + .081*ridge + .087*water.signal.z;
    let scatter = (.092 + transmission*.84 + facing*.26) * tint;
    let side = max(0.,dot(-g.sun.xyz,n));
    let core = g.deep.rgb*(.52+.85*facing);
    let sunlight_in = core+g.crest.rgb*(scatter+.84*side*crest);
    // Green light preferentially escapes through the thinner top of a
    // windward ridge. Thick, self-shadowed troughs keep their deep tint.
    let light_in=g.crest.rgb*lip*lip*(.10+transmission*.42)*(.48+storm*.58);
    var body = sunlight_in * (.37+.63*shade) + light_in;
    // Light entering the short side of a ridge can leave after much
    // less extinction. Forward scattering favours a low backlit view.
    let forward_lobe=pow(saturate(.5-.5*dot(v,g.sun.xyz)),6.);
    let open=1.-near*exposure.w*1.38;
    let thin=near*(1.24*exposure.y+1.23*exposure.z);
    let through=thin*(.36+.87*crest+.88*side)*(.11+1.17*forward_lobe);
    let gain=through*(.53+.62*shade)*(1.-.41*storm);
    body=body*open+g.crest.rgb*(gain/(1.+.19*gain));
    if g.air.w>.01 {
        body = mix(body,shallows(p,t,shade,body),g.air.w);
    }
    let screen_coord = water.clip.xy/g.lens.xy;
    body = under_surface(screen_coord,p,n,dist,body) * (1.-.41*saturate(contact));

    let roughness = saturate(state*.43+storm*.46+footprint*.077);
    let cos_view = saturate(ndv+.099*roughness);
    let fresnel = .0204+.9796*pow5(1.-cos_view);
    let reflected = normalize(vec3f(r.x,max(.001,r.y),r.z));
    let dome = skylight(reflected,false);
    var upper = mix(g.deep.rgb*1.6,dome,smoothstep(-.16,.07,r.y));
    if near>.0 && r.y<.64 && fresnel>.036 {
        let incoming=trace_water(src,r,.047+.056*roughness);
        let facing_water=secondary_light(r,incoming.xyz);
        upper=mix(upper,facing_water,incoming.w*near*smoothstep(.036,.084,fresnel));
    }
    let specular_env = near_reflection(p,r,upper,roughness);
    let variance = .00039 + (.00099*state + .0024*storm + state*.013*smoothstep(.026,1.15,footprint))*(1.+gust*1.21);
    let sparkle = sunlight(n,v,ndv,variance)*shade*.67;
    let fracturing = clamp(.88+1.45*s1.w+.64*s2.w,.12,1.18);
    let cross = clamp(1.+.95*s2.w,.26,1.22);
    let cover = saturate(1.-(1.-s0.z*fracturing)*(1.-s1.z*cross)*(1.-s2.z)*(1.-s3.z));
    var churning = swash.z;
    if g.shelf.w>.5 {
        // Breaking in shallow water. The crest-to-bed depth limits the
        // wave a shoal can carry. A calm shore shows just a rim of wash.
        let depth=chart_depth(p.xz);
        let below=max(.0,depth+g.weather.x);
        let surface=max(.0,depth+p.y);
        let energy=abs(height)+abs(water.signal.w)+.76*length(slope);
        let rim=(1.-smoothstep(.045,.41,surface))*smoothstep(.0,.16,energy);
        let breaking=smoothstep(.16,.94,energy-.36*below)*
                     (1.-smoothstep(.9,6.,below));
        let flow=field((p.xz-g.chart.xy)/21.+g.eye.w*.004).rg;
        let wakeup=bank.wet.y;
        let wash=(.36*rim+.89*breaking)*(.25+1.31*flow.r);
        // Highly aerated water appears in both the transported history
        // and the moving bore. Keep the stronger contribution. This
        // preserves clear seams where tongues of foam fold back.
        let strands=field((p.xz-g.chart.xy-bank.flow.zw*.38)/9.+flow*.33).rg;
        let jet=wakeup*(.49+strands.r*.74+.26*strands.g);
        churning=saturate(max(churning,jet)+wash*(1.-.89*bank.wet.w));
        body+=vec3f(.096,.28,.198)*wakeup*(1.-.8*g.celestial.x);
        body+=vec3f(.012,.089,.056)*(rim+breaking)*(1.-g.celestial.x*.73);
    }
    let foam = froth(uv,cover,water.signal.z,churning,fine_width);
    let foam_ao=(.79+.21*smoothstep(-1.,1.26,height))*(.28+.72*open);
    let foam_light = (g.ambient.rgb*1.08 + g.sunlight.rgb*(.27+.87*facing)*shade + storm*vec3f(.21,.20,.19))*foam_ao;
    let whitewater = foam_light * vec3f(.68,.76,.762)*foam.y;
    let bubbles = saturate(cover*.62 + swash.w*.61 + bank.wet.y*.17);
    body += g.crest.rgb*bubbles*.43;
    let water_color = mix(body,specular_env,fresnel) + sparkle;
    var color = mix(water_color,whitewater,foam.x)+foam_light*drops.z*.71;
    color += (foam.x*.65 + .15 + fresnel)*g.modes.w*vec3f(.40,.58,.83);
    // Light from agitated plankton. Broad, slow bands in bubbles below
    // the surface, sharper bursts in fresh propulsive and breaker foam.
    if g.celestial.x>.01 {
        let offset = uv;
        let streak = field(offset/27.+g.plankton_phase.xy+g.eye.w*.003).rg;
        let points = textureSampleLevel(noise_map,wrap,offset/4.1+g.plankton_phase.zw+streak*.076,max(0.,log2(fine_width*220.)));
        let flare = smoothstep(.19,.65,points.a*.74 + points.r*.36);
        let swirl = smoothstep(.28,.73,streak.r*.67 + streak.g*.33);
        let churn = saturate(.48*swash.w+.89*swash.z+.065*water.signal.z+.018*cover);
        let spark = pow(flare,4.)*(.217+foam.x*1.66);
        let bloom = (churn*(.052+swirl*swirl*.548+spark)+.036*abs(water.signal.w)) * g.celestial.x;
        color += mix(vec3f(.0,.423,1.17),vec3f(.025,1.05,.816),swirl)*bloom;
    }
    color = atmosphere(color,p,dist);
    if g.modes.w>.001 { color += smoothstep(75.,640.,dist)*bolt(normalize(p-g.eye.xyz))*.66; }
    return vec4f(color,dist);
}
