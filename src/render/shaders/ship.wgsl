@group(2) @binding(0) var salt_water: texture_3d<f32>;
struct Model {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) mat_id: f32,
    @location(4) uv: vec2f,
    @location(5) a: vec4f,
    @location(6) b: vec4f,
    @location(7) c: vec4f,
    @location(8) translation: vec4f,
    @location(9) lamps: vec4f,
    @location(10) upperworks: vec4f,
    @location(11) battery: vec4f,
    @location(12) trim: vec4f,
    @location(13) bunting: vec4f,
}
struct Hull {
    @builtin(position) clip: vec4f,
    @location(0) n: vec3f,
    @location(1) color: vec3f,
    @location(2) @interpolate(flat) mat_id: f32,
    @location(3) uv: vec2f,
    @location(4) p: vec3f,
    @location(5) local: vec3f,
    @location(6) @interpolate(flat) distance_sign: f32,
    @location(7) @interpolate(flat) lamps: vec4f,
}

fn object(v: Model) -> mat4x4f { return mat4x4f(v.a,v.b,v.c,v.translation); }

@vertex fn caster(v: Model) -> @builtin(position) vec4f {
    return g.light_vp * (object(v)*vec4f(v.position,1.));
}

@vertex fn wide(v:Model)->@builtin(position) vec4f{
    return g.far_vp*(object(v)*vec4f(v.position,1.));
}

fn geometry(v: Model, mirror: bool) -> Hull {
    let m = object(v);
    let p = m * vec4f(v.position,1.);
    let n = (m * vec4f(v.normal,0.)).xyz;
    // The hull and moving rig reference the same paint, even after culling
    // and sorting by LOD. Keep this in the shared reflection/colour path.
    var color = v.color;
    if v.bunting.w > 0. {
        switch u32(v.mat_id) {
            case 9u: { color = v.upperworks.rgb; }
            case 10u: { color = v.battery.rgb; }
            case 11u: { color = v.trim.rgb; }
            case 12u: { color = v.bunting.rgb; }
            case 14u: {
                // Reverse the stripe on ivory and ochre fields.
                let light = dot(v.bunting.rgb, vec3f(.213, .715, .072)) > .26;
                color = select(v.color, v.upperworks.rgb, light);
            }
            case 1u,13u: {
                color *= vec3f(v.upperworks.w, v.battery.w, v.trim.w) * 1.25;
            }
            default: {}
        }
    }
    let bunting = v.mat_id == 12. || v.mat_id == 14.;
    let material = select(v.mat_id, select(0.,5.,bunting), v.mat_id>=9. && v.mat_id<=14.);
    return Hull(select(g.vp*p,g.mirror_vp*p,mirror),n,color,material,v.uv,p.xyz,v.position,select(1.,-1.,all(v.translation.xyz==g.ship.xyz)),v.lamps);
}
@vertex fn solid(v: Model) -> Hull { return geometry(v,false); }
@vertex fn reflected(v: Model) -> Hull { return geometry(v,true); }

fn cloth(uv: vec2f, w: f32) -> f32 {
    let u = uv.x*12.;
    let d = abs(fract(u+.5)-.5);
    let seam = (1.-smoothstep(.014,.028+w,d)) * .032/(.032+w);
    let edge_d = min(uv,1.-uv);
    let patina = field(uv*vec2f(.7,.23));
    let edge_wear = 1.-smoothstep(.0,.16,min(edge_d.x,edge_d.y));
    return 1.+(patina.r-.5)*.15 - .24*seam - edge_wear*(patina.g*.17);
}

fn illuminate(h: Hull, eye: vec3f) -> vec4f {
    let to_eye = eye-h.p;
    let v = normalize(to_eye);
    let l = g.sun.xyz;
    let norm = normalize(h.n);
    let n = select(norm,-norm,dot(norm,v)<0.);
    let sun_cos = dot(l,n);
    var above_water=select(h.local.y,h.p.y-g.weather.x,h.mat_id==8.);
    var wet = saturate((1.-smoothstep(.0,1.74,above_water))+.54*g.weather.y);
    var film=vec4f(1.,0.,0.,0.);
    if h.distance_sign<0. && h.mat_id!=8. {
        let uv=h.local/(vec3f(g.course.z,g.ship.w,g.ship.w)*vec3f(1.44,.46,1.29))+FILM_CENTER;
        let bounds=min(uv,1.-uv);
        if all(bounds>vec3f(0.)) {
            let fade=smoothstep(.0,.055,min(bounds.x,min(bounds.y,bounds.z)));
            film=textureSampleLevel(salt_water,edge,uv,0.);
            above_water=mix(above_water,film.x,fade);
            wet=mix(wet,saturate(.55*g.weather.y+.78*film.z+.26*film.y),fade);
        }
    }
    let ao = mix(.59,1.,smoothstep(-1.,6.,h.local.y));
    let visibility = occlusion(h.p+norm*select(-.105,.105,dot(norm,l)>0.)) * cloud_shadow(h.p);
    let w = fwidth(h.uv.x*12.);
    let uv_w = fwidth(h.uv.y);
    var albedo = h.color;
    var emission = vec3f(0.);
    var shine = .026 + wet*.16;
    var lambert = max(0.,sun_cos*.92+.08);
    var ambient = g.ambient.rgb * (.74+.26*n.y) * ao;
    // Fill light from below. Most visible on the leeward face of canvas.
    ambient += g.crest.rgb * (.037+.097*saturate(-n.y));
    let candle = .955+.053*sin(g.eye.w*8.5+h.local.x)+.032*sin(g.eye.w*14.7+.87*h.local.x);
    let flame = g.celestial.x + .14*g.weather.w + .066*g.air.z;
    if h.lamps.z>0. && flame>.001 {
        let p = vec3f(abs(h.local.x),h.local.yz);
        let side = p - h.lamps.xyz;
        let centre = p - vec3f(0.,h.lamps.w,h.lamps.z);
        let pool = 1./(1.+dot(side,side)*.78) +
                   select(0.,1./(1.+dot(centre,centre)*.78),h.lamps.x>0. && h.lamps.w>0.);
        ambient += vec3f(1.64,.594,.156)*pool*flame*candle;
    }
    switch i32(h.mat_id) {
        case 1,5: {
            if h.mat_id==1. { albedo *= cloth(h.uv,w); }
            let back = max(0.,-sun_cos);
            let scatter = .28*pow5(max(0.,dot(v,-l)));
            lambert += back*(.675+scatter);
            ambient += g.ambient.rgb*.18 + g.sunlight.rgb*.035;
            albedo = mix(albedo,albedo*vec3f(1.11,.916,.734),back*.89);
            shine = .016;
        }
        case 2: {
            ambient *= .67;
            shine = .006;
        }
        case 3: {
            shine = .49;
            ambient *= 1.24;
        }
        case 4: {
            emission = albedo*(.56+g.air.z*.95+g.weather.w*1.7+g.celestial.x*9.*candle);
            shine = .65;
        }
        case 6: {
            let timber = field(h.uv*vec2f(.035,.67));
            let joint = abs(fract(h.uv.y/.23+.5)-.5);
            let line = (1.-smoothstep(.007,.015+uv_w*3.,joint))*.005/(.005+uv_w);
            let mask = smoothstep(.55,.95,n.y);
            albedo *= 1.+(timber.g-.5)*.38*(1.-smoothstep(.03,.16,uv_w)) - line*mask*.64;
        }
        case 7: {
            let lamp = .81 + .23*sin(h.local.x*3.1);
            emission = vec3f(1.82,.544,.081) * flame * candle * lamp;
            shine = .37;
        }
        case 8: {
            shine=.002;
            let q=h.p.xz-g.chart.xy+vec2f(.61,-.74)*h.p.y;
            let tone=field(q/44.).rg;
            let scrub=field(q/13.+tone*.019).rg;
            albedo*=.94+.24*(tone.x+tone.y-1.)+.175*(scrub.x+scrub.y-1.);
            ambient*=.76;
            if abs(above_water)<4. {
                let wash=runup(h.p.xz).wet;
                let local=wash.z+(1.-wash.w)*g.weather.x;
                let stain=local-h.p.y+.21*(scrub.r-.5)+.12*(tone.g-.5);
                let gloss=smoothstep(-.21,.09,stain)*wash.w;
                let splash=wash.y*(1.-smoothstep(.09,.69,abs(stain)));
                wet=max(wet,gloss);
                albedo*=mix(vec3f(1.),vec3f(.47,.57,.68),gloss);
                shine+=.43*gloss+.17*splash;
                ambient+=g.crest.rgb*.24*gloss;
            }
        }
        default: {}
    }
    let fill=select(.071,.201,h.mat_id==1.);
    let diffuse = g.sunlight.rgb*lambert*(fill+(1.-fill)*visibility);
    let soft_light = g.modes.w*vec3f(.34,.49,.72);
    let half_vector = normalize(v+l);
    let spec = pow(saturate(dot(n,half_vector)),52.) * shine * visibility;
    var color = albedo*(ambient + diffuse + soft_light) + g.sunlight.rgb*spec + emission;
    color *= 1.-wet*.149;
    if h.distance_sign<0. && film.z>.02 && (h.mat_id==0. || h.mat_id==3. || h.mat_id==6.) {
        // Wet planks catch the sky. Entrained air leaves a ragged rim
        // under a wave face, strongest near the cutwater and in a slam.
        let salt=field((h.local.xz+vec2f(-.51,.28)*h.local.y)/6.9);
        let runoff=saturate(film.y*(.63+.84*salt.x));
        let strip=1.-smoothstep(.0,.145+.091*film.w,abs(above_water+.069*(salt.r-.5)));
        let glint=.047+.37*pow5(1.-saturate(dot(v,n)));
        let bounce=(.92*g.ambient.rgb+.09*g.sunlight.rgb)*(.44+.37*n.y);
        color=mix(color,bounce,glint*runoff);
        color+=g.ambient.rgb*strip*(.076+.63*film.w)*(.21+salt.y);
        // A thin, torn fringe travels down the copper. The dry part of
        // the hull rising clear of a wave carries only the residual film.
        if abs(above_water)<.52 && h.mat_id!=6. {
            let speed=smoothstep(.65,8.7,abs(g.course.w));
            let st=h.p.xz*.093+g.wake_phase.xy;
            let level=log2(max(1.,length(to_eye)*148./g.lens.z));
            let froth=textureSampleLevel(noise_map,wrap,st*4.+vec2f(-.54,.88)*above_water,level);
            let run=textureSampleLevel(noise_map,wrap,st+vec2f(.1,-.16)*h.p.y,level-1.).g;
            let advance=(.024+.15*film.w+.079*speed)*(.37+1.47*run);
            let line=1.-smoothstep(.0,.047+advance,abs(above_water+.011+.115*(froth.g-.5)));
            let bubbles=saturate(line*(.64+2.23*(froth.g-.5)+run*.29)*(.12+.54*speed+.46*film.w));
            let foam=g.ambient.rgb*.81+g.sunlight.rgb*(.1+.46*abs(sun_cos))*visibility;
            color=mix(color,foam,bubbles);
        }
    }
    if h.mat_id==6. && (g.weather.y>.01 || film.z>.035) && n.y>.58 {
        // Water collects between deck joints. The reflected sky is visible
        // at grazing angles. Rings ride the deck in its own coordinates.
        let q=h.local.xz;
        let d=rain_impact(q,vec2f(0.),length(to_eye)/g.lens.z,g.weather.y);
        let grain=field(q*.163);
        let water=smoothstep(.33,.68,grain.r*.7+grain.g*.3);
        let surface=normalize(n-vec3f(d.x,0.,d.y)+(grain.rgb-.5)*.041);
        let bounce=reflect(-v,surface);
        let reflection=vec3f(bounce.x,max(.0,bounce.y),bounce.z);
        let upper=cloud_sample(reflection);
        let env=upper.rgb+upper.a*sky_clear(reflection);
        let coat=.032+.52*pow5(1.-saturate(dot(v,surface)));
        let wetness=saturate(g.weather.y+film.z)*(.26+.74*water);
        color=mix(color,env,wetness*coat)+g.ambient.rgb*d.z*.31;
    }
    if h.distance_sign < 0. && g.celestial.x>.0 {
        // Diffuse bounce from the aerated strip alongside our hull.
        let glow = (1.-smoothstep(-.12,1.9,abs(above_water)))*smoothstep(1.,6.,g.course.w);
        color += (.016+albedo*.39)*vec3f(.012,.48,.97)*glow*g.celestial.x;
    }
    if h.mat_id==8. {
        let blue=vec3f(.129,.268,.423)*(.79+.21*saturate(n.y));
        let depth=length(to_eye);
        let aerial=1.-exp(-.00236*max(0.,depth-126.));
        let sunlight=dot(g.sun.xyz,n);
        let humid=(.46+.54*saturate(sunlight))*exp(-h.p.y*.012);
        let far_tint=(blue+vec3f(.169,.24,.302)*humid)*(1.-.865*g.celestial.x);
        color=mix(color,mix(color*.45+far_tint*.63,far_tint,.52),aerial*.90);
    }
    return vec4f(atmosphere(color,h.p,length(to_eye)),length(to_eye));
}

@fragment fn paint(h: Hull) -> @location(0) vec4f {
    let result=illuminate(h,g.eye.xyz);
    return vec4f(result.rgb,result.a*h.distance_sign);
}
@fragment fn mirror(h: Hull) -> @location(0) vec4f {
    if h.p.y < g.weather.x-.32 { discard; }
    let eye = vec3f(g.eye.x,2.*g.weather.x-g.eye.y,g.eye.z);
    return illuminate(h,eye);
}
