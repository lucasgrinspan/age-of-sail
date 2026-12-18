// Direction-space cloud cache. Storing cloud light & transmittance separately
// keeps sub-texel details like the solar disk sharp even in water reflections.
@group(1) @binding(0) var dome: texture_storage_2d<rgba16float, write>;

@group(1) @binding(1) var direct_light: texture_2d<f32>;

// Air below the clouds. Integrate scattering where a line of sight cuts
// the moving gaps between shadow columns. Denser steps near the observer.
fn shafts(dir:vec3f, distance:f32, jitter:f32)->vec3f {
    let sun=clamp(dot(dir,g.sun.xyz),-1.,1.);
    let range=min(distance,11900.);
    let sigma=mix(.000172,.000467,g.weather.w);
    let phase=.065/pow(1.18-.97*sun,1.24);
    var radiance=0.;
    var prev=0.;
    for (var i=0;i<24;i++) {
        let t=sqr((f32(i)+1.)/24.)*range;
        let ds=t-prev;
        let p=g.eye.xyz+dir*(prev+ds*jitter);
        let uv=projected_light_uv(p);
        let beam=textureSampleLevel(direct_light,edge,uv,0.).rg;
        let volume=exp(-sigma*prev)*exp(-.0012*max(0.,p.y));
        radiance+=ds*volume*dot(beam,vec2f(.82,.18))*projected_light_edge(uv);
        prev=t;
    }
    return g.sunlight.rgb*phase*radiance*sigma*(.73+.68*g.air.z)*(1.-.77*g.celestial.x);
}

// Approximate multiple scattering with a wide, lower extinction lobe.
// Weather and flow are measured in world space, independent of camera heading.
fn integrate(dir: vec3f, jitter: f32) -> vec4f {
    let storm = g.weather.w;
    let sun = g.sun.xyz;
    let cover = g.weather.z;
    let base = mix(1040.,470.,storm);
    let depth = mix(1900.,2730.,cover);
    let eye = g.eye.xyz + vec3f(1900.,0.,-3200.);
    let elevation = max(.001,dir.y);
    let start = max(0., (base-eye.y)/elevation);
    let end = min(42000., (base+depth-eye.y)/elevation);
    if start >= end { return vec4f(0.,0.,0.,1.); }
    let count = 104.;
    let ds = (end-start)/count;
    let cosine = clamp(dot(dir,sun),-1.,1.);
    let phase = .23 + .059 / pow(1.56-1.49*cosine,1.24);
    let warm = g.air.z;
    let sky = mix(g.ambient.rgb,vec3f(.27,.265,.41), warm);
    var light = vec3f(0.);
    var transmit = 1.;
    var dist = start + ds*jitter;
    let inv_depth = 1./depth;
    let extinction = .0064 + .0012*storm;
    for (var i=0; i<104; i++) {
        let p = eye + dist * dir;
        let h = (p.y - base)*inv_depth;
        // A cloud break near the low sun. The opposite horizon stays leaden.
        let opening = smoothstep(.72,.999,cosine)*storm*(1.-smoothstep(.10,.31,dir.y));
        let rho = density(p,h,true)*(1.-.95*opening);
        if rho > .001 {
            var tau = 0.;
            var to_sun = 35.;
            for (var j=0; j<5; j++) {
                let pos = p + sun*to_sun;
                tau += density(pos,(pos.y-base)*inv_depth,false)*to_sun;
                to_sun *= 2.45;
            }
            tau *= extinction;
            let silver = (1. - exp(-1.75*rho))*.62 + .52;
            let direct = (exp(-tau)*phase*1.46 + .18*exp(-.26*tau)) * silver;
            let soft = (1.-.22*rho) * (.40+1.48*h)*(1.-.67*storm);
            let local = sky*soft + g.sunlight.rgb*direct + opening*vec3f(.097,.13,.174);
            let factor = exp(-dist * mix(.000025,.000085,storm));
            let radiance = mix(horizon_color(dir),local,factor);
            let dt = exp(-rho*ds*extinction);
            light += transmit*(1.-dt)*radiance;
            transmit *= dt;
            if transmit < .009 { break; }
        }
        dist += ds;
    }
    let beams=shafts(dir,start,.5+.36*(jitter-.5));
    return vec4f(light+beams,transmit);
}

@compute @workgroup_size(8,8)
fn sky_job(@builtin(global_invocation_id) id: vec3u) {
    let dims = textureDimensions(dome);
    let stride = max(1u, u32(g.modes.y));
    let pixel = vec2u(id.x*stride + (id.y*5u+u32(g.modes.x))%stride, id.y);
    if any(pixel >= dims) { return; }
    let uv = (vec2f(pixel)+.5)/vec2f(dims);
    let azimuth = uv.x*TAU;
    let theta = uv.y*uv.y*PI*.5;
    let dir = vec3f(sin(azimuth)*cos(theta),sin(theta),-cos(azimuth)*cos(theta));
    let xi = .5 + (hash(vec2f(pixel))-.5)*.70;
    let value = integrate(dir,xi);
    textureStore(dome,pixel,value);
}
