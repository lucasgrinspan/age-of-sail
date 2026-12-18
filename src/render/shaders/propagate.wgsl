// Advect the foam separately from the dispersive pressure waves. Use
// their slopes to break up entrained air into smaller white streaks.
@group(1) @binding(0) var last: texture_2d<f32>;
@group(1) @binding(1) var source: texture_2d<f32>;
@group(1) @binding(2) var result: texture_storage_2d<rgba16float, write>;
@group(1) @binding(3) var<uniform> shift: vec4f;  // cell offset, dt, history weight
@group(1) @binding(4) var pressure_field: texture_2d<f32>;
@group(1) @binding(5) var stream: texture_2d_array<f32>;

// The same bilinear response matrices as passage::CurrentChart. The
// additional slice is the bed elevation, positive below chart datum.
fn tidal_flow(p:vec2f)->vec2f {
    let q=(p-g.shelf.xy)*g.shelf.z;
    let tide=g.regional.z;
    let i=i32(floor(tide));
    let v=textureSampleLevel(stream,edge,q+.5,i,0.);
    let w=textureSampleLevel(stream,edge,q+.5,i+1,0.);
    let m=mix(v,w,fract(tide));
    let u=g.regional.xy;
    let local=vec2f(dot(m.xy,u),dot(m.zw,u));
    let t=smoothstep(.41,g.regional.w,max(abs(q.x),abs(q.y)));
    return mix(local,u,t);
}

@compute @workgroup_size(8,8)
fn advance(@builtin(global_invocation_id) id: vec3u) {
    let p = vec2i(id.xy);
    let ship = textureLoad(source,p,0);
    let dt = shift.z;
    let uv = (vec2f(id.xy)+.5)/vec2f(textureDimensions(last));
    let water = textureSampleLevel(pressure_field,edge,uv,0.);
    let q = abs(uv-.5);
    let border = 1.-smoothstep(.423,.499,max(q.x,q.y));
    let pos = g.wake.xy+(uv-.5)*g.wake.z;
    let eddy = field(pos*.057+g.wave_phase.zw+vec2f(g.eye.w*.011,.04)).rg-.5;
    var flow = g.wind.xy*.012 + eddy*2.63 - water.zw*water.y*.53;
    var flooded=1.;
    var overfall=0.;
    if g.shelf.w>.5 {
        let bank=runup(pos);
        // The moving grid already follows the reference tidal drift.
        // Backtrace the residual, including the return flow down the beach.
        let current=tidal_flow(pos)*(1.-bank.wet.w)+bank.flow.zw;
        let q=(pos-g.shelf.xy)*g.shelf.z;
        let limit=1.-smoothstep(.41,.5,max(abs(q.x),abs(q.y)));
        let h=textureSampleLevel(stream,edge,q+.5,5,0.).x+surf_level(g.weather.x,bank);
        flooded=mix(1.,smoothstep(.0,mix(1.34,.12,bank.wet.w),h),limit);
        flow+=current-g.wind.zw;
        // Prefer the fast, sheared current off a point or over a bar.
        // Slow water and slack tide leave the glass undisturbed.
        let speed=length(current);
        if limit>0. && speed>1.23 {
            let fr=speed*inverseSqrt(9.81*max(.3,h));
            let axis=current/speed;
            let across=vec2f(-axis.y,axis.x);
            let prev=tidal_flow(pos-6.*axis);
            let side=tidal_flow(pos-6.*across);
            let shear=smoothstep(.09,.69,length(side-current)+length(prev-current));
            let rapid=smoothstep(.18,.67,fr)*smoothstep(1.23,2.23,speed);
            let whirl=field(pos*.114+g.wave_phase.zw*2.+eddy*.18);
            let bead=smoothstep(.57,.76,whirl.r+.48*(whirl.g-.5));
            overfall=bead*shear*rapid*limit*(1.-bank.wet.w);
            flow+=eddy*overfall*2.3;
        }
        overfall+=bank.wet.y*.56;
    }
    let back = uv+(shift.xy-flow*dt/g.wake.w)/vec2f(textureDimensions(last));
    let history = textureSampleLevel(last,edge,back,0.).zw*shift.w;
    let white = smoothstep(.207,.53,length(water.zw))*smoothstep(.1,.8,abs(water.y));
    let foam = max(history.x*exp(-dt*.345),max(ship.z,white*.81)+overfall*.67);
    let aeration = max(history.y*exp(-dt*.153),ship.w);
    textureStore(result,p,vec4f(water.x,ship.y,min(1.25,foam),min(1.,aeration+overfall*.53))*border*flooded);
}
