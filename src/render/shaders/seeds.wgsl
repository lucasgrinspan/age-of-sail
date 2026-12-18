// Stratified emission from Fourier crest compression and the two sides of
// the cutwater. Each slot has a private clock so whole sheets of spray never
// respawn together. Preserve birth position/velocity while waves move on.
struct Drop {
    origin: vec4f,    // world metres, size
    velocity: vec4f,  // m/s, opacity
    life: vec4f,      // generation, age, lifetime, random phase
}
@group(1) @binding(0) var displacement_tex: texture_2d_array<f32>;
@group(1) @binding(1) var gradient_tex: texture_2d_array<f32>;
@group(1) @binding(2) var<storage,read_write> particles: array<Drop>;

fn scramble(a: u32) -> u32 {
    var n = a;
    n ^= n >> 16u;
    n *= 0x7feb352du;
    n ^= n >> 15u;
    n *= 0x846ca68bu;
    return n ^ (n >> 16u);
}
fn dice(v: u32) -> f32 { return f32(scramble(v))*2.32830643654e-10; }
fn wave_at(uv: vec2f, band: i32) -> vec4f {
    let raw=textureSampleLevel(displacement_tex,wrap,uv/g.lengths[band],band,0.);
    if band<2 {return coastal(uv,0.,band,raw);}
    return raw;
}
struct Point {
    position:vec4f,velocity:vec4f,phase:vec4f,
}
@group(1) @binding(3) var<storage,read> sheet:array<Point>;

// Each record after the swash grid holds a cumulative power followed
// by three half pairs. The header gives the count and total in kW.
const COAST_HEAD = 65536u;
fn impact_at(power:f32, count:u32)->vec4u {
    var lo=1u;
    var hi=count;
    while lo<hi {
        let i=(lo+hi)>>1u;
        if bitcast<f32>(fringe[COAST_HEAD+i].x)<power {lo=i+1u;}
        else {hi=i;}
    }
    return fringe[COAST_HEAD+lo];
}

@compute @workgroup_size(128)
fn birth(@builtin(global_invocation_id) invocation: vec3u) {
    let id = invocation.x;
    let hull = id < 12288u;
    let clock = dice(id*7u+16401u);
    // Outside a shoaling patch these slots also sample offshore crests.
    let coastal_slot = id>=118784u && g.shelf.w>.5;
    let period = select(.8 + 1.32*clock,.52 + .61*clock,hull || coastal_slot);
    let f = g.eye.w/period+dice(id*113u+5u);
    let generation = floor(f)+1.;
    let age = fract(f)*period;
    let initial = particles[id].life.x == 0.;
    if !initial && particles[id].life.x==generation {
        particles[id].life.y=age;
        particles[id].origin+=vec4f(g.chart.z,0.,g.chart.w,0.);
        return;
    }
    let seed = scramble(id*193u+u32(generation)*3151u);
    let a = vec4f(dice(seed),dice(seed+1u),dice(seed+2u),dice(seed+3u));
    let b = vec4f(dice(seed+5u),dice(seed+6u),dice(seed+7u),dice(seed+8u));
    let c = vec4f(dice(seed+9u),dice(seed+10u),dice(seed+11u),dice(seed+12u));
    let mist = b.x>.706;
    let storm = g.weather.w;
    let fine = !mist && c.x>.32;
    var pos = vec3f(0.);
    var velocity = vec3f(0.);
    var size = 0.;
    var density = 0.;
    var life = period;
    if hull {
        // Spray is emitted by the turning sheet, by the leading lip and
        // by the displaced water striking the sea. Bias samples to the bow.
        let side=id&1u;
        let station=u32(min(.999,select(a.x*a.x,a.x,b.z<.22))*128.);
        let row=u32(1.+48.*a.y*a.y);
        let point=sheet[row*256u+side*128u+station];
        let visible=point.position.w;
        let power=point.velocity.w;
        let breakup=point.phase.z;
        let weight=visible*saturate(.16+power*1.28+breakup*.37);
        let hit=point.phase.w;
        if c.w < weight*.96+hit {
            let right=vec2f(-g.course.y,g.course.x)*select(-1.,1.,side==1u);
            let jet=point.velocity.xyz;
            let lift=select(max(.0,jet.y)*.65,abs(jet.y)*.84,hit>.0);
            let lateral=jet.xz*(.58+b.y*.61)+right*a.z*(.71+2.49*power)+(c.yz-.5)*2.5*power;
            velocity=vec3f(lateral.x,lift+(.28+power*2.1)*(.31+a.w*1.25),lateral.y);
            pos=g.ship.xyz+point.position.xyz;
            if initial { pos-=vec3f(g.course.x,0.,g.course.y)*g.course.w*age; }
            size=select(.028+.066*b.w,.171+b.w*.376,mist)*(.69+.46*power);
            density=select(.53,.015,mist)*(.47+.69*power);
            life=min(period,.25+.115*velocity.y+select(0.,.24,mist));
        }
    } else if coastal_slot && g.bank.z>0. {
        let header = fringe[COAST_HEAD];
        let power = bitcast<f32>(header.y);
        if header.x>0u && c.w<power/(power+63.) {
            let source = impact_at(a.x*power,header.x);
            let xz = g.bank.xy+unpack2x16float(source.y);
            let level = unpack2x16float(source.z);
            let incident = unpack2x16float(source.w);
            let speed = length(incident);
            let n = incident/max(.01,speed);
            let side = vec2f(n.y,-n.x);
            // Redirect the incident jet into a broad fan. Faster, finer
            // drops travel further up the face, then drift in the wind.
            let kick = min(6.,speed+.69*level.y);
            let h = min(8.,kick*(.41+1.07*a.z)*select(1.,.74,mist));
            let burst = smoothstep(.82,3.6,kick);
            let q = xz + (.5-b.y)*.65*side - n*(.09+.24*a.y);
            let spray = (side*(c.y-.5)*1.14 - n*(.055+.43*b.z))*kick;
            pos = vec3f(q.x,level.x+.021,q.y);
            velocity = vec3f(spray.x,h,spray.y);
            size = select(.024+.064*b.w,.18+.44*b.w,mist)*(.58+.64*burst);
            density = select(.45,.036,mist)*(.31+.8*burst);
            life = min(period,.18+.15*h+select(0.,.47,mist));
        }
    } else {
        // Stratify into a close high-density zone and a wider mist zone.
        let extent = select(442.,124.,(id&1u)==0u);
        let center = mix(g.eye.xz,g.ship.xz,.6);
        let uv = center+(a.xy-.5)*extent;
        let d0 = wave_at(uv,0);
        let d1 = wave_at(uv,1);
        let d2 = wave_at(uv,2);
        let strength = saturate(d0.w+.94*d1.w+.4*d2.w);
        if c.w < strength {
            let d = d0+d1+d2;
            let slope = coastal(uv,0.,2,textureSampleLevel(gradient_tex,wrap,uv/g.lengths.x,0,0.)).xy
                      + coastal(uv,0.,3,textureSampleLevel(gradient_tex,wrap,uv/g.lengths.y,1,0.)).xy;
            let breeze=wind_at(g.breeze,uv+d.xz);
            let wind = breeze.xy/max(.1,length(breeze.xy));
            let burst = (.33+storm*.63)*(.4+.77*a.z)*(1.+.68*breeze.z);
            let uplift = max(.0,-dot(wind,slope)) * (4.7+storm*3.2);
            let h = (1.46+a.w*3.52+uplift) * burst;
            let blow = breeze.xy*(.103+.197*b.y+select(0.,.107,mist)) + g.wind.zw + (b.zw-.5)*2.;
            pos = vec3f(uv.x,g.weather.x,uv.y)+d.xyz;
            velocity = vec3f(blow.x,h,blow.y);
            size = select(.042+.085*b.w,.48+.91*b.w,mist) * (.48+.9*storm);
            density = select(.4,.121,mist)*strength*(.78+.36*c.z);
            life = min(period,.31+.111*h+select(.095,1.12,mist));
        }
    }
    if fine { size *= .285; density *= 1.72; }
    particles[id] = Drop(vec4f(pos,size),vec4f(velocity,density),vec4f(generation,age,life,b.x));
}
