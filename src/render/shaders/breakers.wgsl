// Sample a lattice moving with the regional current. Phi is the wave
// slope in the direction of crest travel. Its zero near a compressive
// maximum is a line in XZ, a two-dimensional surface in XZ and time.
struct Sample {
    displacement:vec4f, // horizontal and vertical excursion, phi
    velocity:vec4f,     // relative orbital velocity, strain
    jet:vec4f,          // ejection, strength
}
struct Parcel {
    birth:vec4f, // position relative to the grid centre, time before slice end
    launch:vec4f, // speed relative to the moving grid, strength
    rest:vec4f, // corresponding material coordinates
}
struct DrawArgs {
    indices:atomic<u32>, instances:u32, first:u32, base:i32, layer:u32,
}
struct Counters {
    draws:array<DrawArgs,SLOTS>,
    points:array<atomic<u32>,SLOTS>,
}
@group(1) @binding(0) var<uniform> clock:History;
@group(1) @binding(1) var heights:texture_2d_array<f32>;
@group(1) @binding(2) var slopes:texture_2d_array<f32>;
@group(1) @binding(3) var<storage,read> prior:array<Sample>;
@group(1) @binding(4) var<storage,read_write> grid:array<Sample>;
@group(1) @binding(5) var<storage,read_write> cell:array<vec2u>; // index and crossing bits
@group(1) @binding(6) var<storage,read_write> released:array<Parcel>;
@group(1) @binding(7) var<storage,read_write> connections:array<u32>;
@group(1) @binding(8) var<storage,read_write> counters:Counters;

fn xy(id:vec2u)->vec2f {return (vec2f(id)-f32(N)*.5)*DX;}
fn inside(q:vec2i)->bool {return all(q>=vec2i(0)) && all(q<vec2i(i32(N)-1));}
fn linear(q:vec2i)->u32 {return u32(q.x+q.y*i32(N));}

@compute @workgroup_size(8,8)
fn observe(@builtin(global_invocation_id) id:vec3u) {
    let k=linear(vec2i(id.xy));
    let offset=xy(id.xy);
    let p=clock.origin[clock.slot].xy+offset;
    let old=vec2i(id.xy)+clock.shift;
    cell[k+(clock.slot&1u)*N*N]=vec2u(0xffffffffu,0u);
    let d0=coastal(p,DX,0,textureSampleLevel(heights,wrap,p/g.lengths.x,0,0.));
    let d1=coastal(p,DX,1,textureSampleLevel(heights,wrap,p/g.lengths.y,1,1.21));
    let s0=coastal(p,DX,2,textureSampleLevel(slopes,wrap,p/g.lengths.x,0,0.));
    let s1=coastal(p,DX,3,textureSampleLevel(slopes,wrap,p/g.lengths.y,1,1.21));
    let d=vec3f(0.,g.weather.x,0.)+d0.xyz+d1.xyz;
    let dt=clock.elapsed;
    if dt<=0. || !inside(old) {
        grid[k]=Sample(vec4f(d,0.),vec4f(0.),vec4f(0.));
        return;
    }
    let before=prior[linear(old)];
    let u=(d-before.displacement.xyz)/max(.001,dt);
    let blend=dt/(dt+.096);
    let v=mix(before.velocity.xyz,u,blend);
    // Near the crest of a travelling harmonic, orbital speed is the
    // product of phase speed and shortening of the material coordinate.
    // Use this as a bounded speed estimate in crossed seas. Only the two
    // gravity bands contribute to detached sheets, never capillary waves.
    let speed=length(v.xz);
    let dir=v.xz/max(.001,speed);
    let strain=s0.w+s1.w-s0.w*s1.w;
    let slope=s0.xy+s1.xy;
    let phi=dot(slope,dir);
    let active_crest=saturate(d0.w+.88*d1.w);
    let c=clamp(speed/max(.21,strain),2.7,18.);
    let energy=smoothstep(.158,.445,strain)*smoothstep(.57,3.3,speed);
    let strength=sqrt(energy*active_crest)*(1.-smoothstep(120.,156.,max(abs(offset.x),abs(offset.y))));
    let phase=speed+.82*c;
    let kick=clamp(.34*v.y+.52+.205*c*sqrt(strength),.2,4.35);
    let jet=vec3f(dir.x*phase,kick,dir.y*phase);
    grid[k]=Sample(vec4f(d,phi),vec4f(v,strain),vec4f(jet,strength));
}

// Surface nets on eight samples in material space-time. A vertex is
// the mean of the intersected edge points, never a cell centre snapped
// to the grid. The cut has no preferred diagonal on a turning crest.
fn crossing(a:Sample,b:Sample,axis:vec3f,origin:vec3f)->vec4f{
    let p=a.displacement.w;
    let q=b.displacement.w;
    if (p<0.)==(q<0.) {return vec4f(0.);}
    return vec4f(origin+axis*(p/(p-q)),1.);
}
fn combine(a:Sample,b:Sample,x:f32)->Sample{
    return Sample(mix(a.displacement,b.displacement,x),mix(a.velocity,b.velocity,x),mix(a.jet,b.jet,x));
}
@compute @workgroup_size(8,8)
fn release(@builtin(global_invocation_id) id:vec3u) {
    let q=vec2i(id.xy);
    let r=q+clock.shift;
    if !inside(q)||!inside(r) {return;}
    let m=linear(q);
    let n=linear(r);
    let a=prior[n]; let b=prior[n+1u]; let c=prior[n+N]; let d=prior[n+N+1u];
    let e=grid[m]; let f=grid[m+1u]; let h=grid[m+N]; let j=grid[m+N+1u];
    let strength=max(vec4f(a.jet.w,b.jet.w,c.jet.w,d.jet.w),vec4f(e.jet.w,f.jet.w,h.jet.w,j.jet.w));
    if all(strength<vec4f(.032)) {return;}
    let o=vec3f(0.);
    let x=vec3f(1,0,0); let z=vec3f(0,1,0); let t=vec3f(0,0,1);
    let sx=crossing(a,b,x,o);
    let sz=crossing(a,c,z,o);
    let st=crossing(a,e,t,o);
    let sum=sx+sz+st+
      crossing(c,d,x,z)+crossing(e,f,x,t)+crossing(h,j,x,z+t)+
      crossing(b,d,z,x)+crossing(e,h,z,t)+crossing(f,j,z,x+t)+
      crossing(b,f,t,x)+crossing(c,h,t,z)+crossing(d,j,t,x+z);
    if sum.w<1. {return;}
    let w=sum.xyz/sum.w;
    let front=combine(
        combine(combine(a,b,w.x),combine(c,d,w.x),w.y),
        combine(combine(e,f,w.x),combine(h,j,w.x),w.y),w.z);
    let out=atomicAdd(&counters.points[clock.slot],1u);
    if out>=CAP {atomicMin(&counters.points[clock.slot],CAP); return;}
    let slot=clock.slot*CAP+out;
    let at=xy(id.xy)+w.xy*DX;
    let birth=vec3f(at.x,0.,at.y)+front.displacement.xyz;
    let moment=(1.-w.z)*clock.elapsed;
    let flags=u32(sx.w)+2u*u32(sz.w)+4u*u32(st.w);
    cell[m+(clock.slot&1u)*N*N]=vec2u(slot,flags);
    let phase=hash(vec2f(id.xy)+f32(clock.slot)*vec2f(.231,1.575));
    released[slot]=Parcel(vec4f(birth,moment),front.jet,vec4f(at,front.velocity.w,phase));
}

fn quad(a:u32,b:u32,c:u32,d:u32) {
    if max(max(a,b),max(c,d))==0xffffffffu {return;}
    let i=atomicAdd(&counters.draws[clock.slot].indices,6u)+clock.slot*CAP*18u;
    connections[i]=a; connections[i+1u]=b; connections[i+2u]=c;
    connections[i+3u]=c; connections[i+4u]=d; connections[i+5u]=a;
}
@compute @workgroup_size(8,8)
fn connect(@builtin(global_invocation_id) id:vec3u) {
    let p=vec2i(id.xy);
    let q=p+clock.shift;
    if any(p<=vec2i(0)) || any(q<=vec2i(0)) || !inside(q) || !inside(p) {return;}
    let row=(clock.slot&1u)*N*N;
    let i=linear(p)+row;
    let j=linear(q)+(N*N-row);
    let a=cell[i];
    if (a.y&1u)!=0u {quad(a.x,cell[i-N].x,cell[j-N].x,cell[j].x);}
    if (a.y&2u)!=0u {quad(a.x,cell[i-1u].x,cell[j-1u].x,cell[j].x);}
    if (a.y&4u)!=0u {quad(a.x,cell[i-1u].x,cell[i-N-1u].x,cell[i-N].x);}
}
