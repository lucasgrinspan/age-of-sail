struct Jet {
    birth: vec4f,
    launch: vec4f,
    material: vec4f,
}
struct Drop {
    origin: vec4f,
    velocity: vec4f,
    life: vec4f,
}
struct Counts {
    draws:array<u32,SLOTS*5u>,
    points:array<u32,SLOTS>,
}
struct Ranges {
    vertices:u32,count:atomic<u32>,first:u32,offset:u32,
}
@group(1) @binding(0) var<uniform> clock:History;
@group(1) @binding(1) var<storage,read> jets:array<Jet>;
@group(1) @binding(2) var<storage,read> counts:Counts;
@group(1) @binding(3) var<storage,read_write> drops:array<Drop>;
@group(1) @binding(4) var<storage,read_write> draw:Ranges;

@compute @workgroup_size(128)
fn shed(@builtin(global_invocation_id) id:vec3u) {
    let slot=id.y;
    let reference=clock.origin[slot];
    if reference.z>1.068 || id.x>=counts.points[slot] {return;}
    let jet=jets[slot*CAP+id.x];
    let power=jet.launch.w;
    if power<.135 {return;}
    let centre=vec3f(reference.x,0.,reference.y);
    let age=reference.z+jet.birth.w;
    let bone=centre+jet.birth.xyz;
    let q=bone+age*jet.launch.xyz-vec3f(0.,4.905*age*age,0.);
    let projected=g.vp*vec4f(q,1.);
    if projected.w < -2. || any(abs(projected.xy)>projected.ww+vec2f(23.)) {return;}
    // Close to the camera a large, torn triangle turns into a mist
    // sample along the very same arc. The integral of a Gaussian
    // footprint is 2 pi sigma². Weight it by swept area per parcel.
    let near=1.-sheet_fraction(distance(q,g.eye.xyz));
    if near>0. {
        let phase=age/(.32+.64*power);
        let sigma=.33+.26*near;
        let area=DX*length(jet.launch.xz)*reference.w;
        let tau=.054*power*near*flight_weight(age,phase)*area/(TAU*sigma*sigma);
        if tau>.0002 {
            let index=atomicAdd(&draw.count,1u);
            let cap=arrayLength(&drops);
            if index>=cap {atomicMin(&draw.count,cap); return;}
            // Negative generation means a local optical contribution,
            // already at q, with no independent trajectory or shadow.
            drops[index]=Drop(vec4f(q,sigma),vec4f(0.,0.,0.,tau),vec4f(-1.,0.,1.,1.));
        }
    }
    let samples=select(3u,6u,projected.w<68.);
    let seed=jet.material.w*313.587;
    for(var i=0u;i<samples;i++){
        // A fixed random offset per material point travels with the jet.
        // Large drops return under gravity, fine spray blows off to lee.
        let a=fract(vec4f(seed+.735*f32(i))*vec4f(137.25,571.93,91.64,497.43));
        let b=fract(vec4f(seed+.443*f32(i))*vec4f(4.645,219.33,382.22,59.303));
        let mist=i==0u;
        if a.z>power*1.28 {continue;}
        let speed=jet.launch.y;
        let collapse=i==2u || i==4u;
        let delay=select(b.z*b.z*.23, .185*speed*(.72+.47*b.z), collapse);
        let t=age-delay;
        let lifetime=select(.22+.41*a.x, .52+.48*a.x,mist);
        if t<=0. || t>lifetime {continue;}
        let size=select(.035+.097*b.y*b.y,.157+.31*b.y,mist)*(.68+.48*power);
        let density=select(.52,.025,mist)*power;
        let initial=jet.launch.xyz;
        let spread=vec3f(b.x-.5,max(.1,a.y),b.w-.5);
        let s=spread*select(.81+power*1.47,1.40+power*1.27,mist);
        let up=select(speed-9.81*delay, .57*speed,collapse);
        let flow=initial.xz*select(.92+.14*a.w,.36+.35*a.w,collapse);
        let u=vec3f(flow.x,up,flow.y)*select(1.,.795,mist)+s;
        let spawn=bone+delay*(initial-vec3f(0.,4.905*delay,0.));
        let key=select(.70*a.x,.71+.288*a.x,mist);
        let index=atomicAdd(&draw.count,1u);
        let cap=arrayLength(&drops);
        if index>=cap {atomicMin(&draw.count,cap); return;}
        drops[index]=Drop(vec4f(spawn,size),vec4f(u,density),vec4f(0.,t,lifetime,key));
    }
}
