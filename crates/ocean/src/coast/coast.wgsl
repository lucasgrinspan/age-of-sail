// The CPU spline grids carry the independent complex wave fields. Upsample
// once at fixed material positions, retaining the same cubic used by probes.
// Subsequent chart lookups use a hardware bilinear fetch.
@group(0) @binding(0) var<storage,read> nodes:array<vec4f>;
@group(0) @binding(1) var incident_out:texture_storage_2d_array<rgba16float,write>;

fn source(x:u32, row:u32) -> vec4f { return nodes[row + (x & 127u)]; }
fn halfstep(a:vec4f,b:vec4f,c:vec4f,d:vec4f)->vec4f {
    return ((b+c)*9.-a-d)*(1./16.);
}
fn interpolate(x:u32,y:u32,offset:u32)->vec4f {
    let row=offset+128u*(y&127u);
    let i=x/2u;
    if ((x&1u)==0u) {return source(i,row);}
    return halfstep(source(i-1u,row),source(i,row),source(i+1u,row),source(i+2u,row));
}
@compute @workgroup_size(8,8)
fn incident(@builtin(global_invocation_id) p:vec3u) {
    let k=p.z*16384u;
    let j=p.y/2u;
    var a=interpolate(p.x,j,k);
    if ((p.y&1u)==1u) {
        a=halfstep(interpolate(p.x,j-1u,k),a,interpolate(p.x,j+1u,k),interpolate(p.x,j+2u,k));
    }
    textureStore(incident_out,p.xy,p.z,a);
}

struct Frame {
    // centre XZ, width, tide
    geometry:vec4f,
    // phase shift XZ, weather envelope, volume correction
    phase:array<vec4f,2>,
    // swell A, swell B, wind sea variances, foam persistence
    energy:array<vec4f,2>,
    indices:vec4i,
    weights:vec4f,
}
@group(0) @binding(2) var<uniform> state:Frame;
@group(0) @binding(3) var transfer:texture_2d_array<f32>;
@group(0) @binding(4) var soundings:texture_2d<f32>;
@group(0) @binding(5) var incoming:texture_2d_array<f32>;
@group(0) @binding(6) var ocean:texture_2d_array<f32>;
@group(0) @binding(7) var wrap:sampler;
@group(0) @binding(8) var edge:sampler;
@group(0) @binding(9) var position_out:texture_storage_2d_array<rgba16float,write>;
@group(0) @binding(10) var local_out:texture_storage_2d<rgba8unorm,write>;

@group(0) @binding(16) var tidal_maps:texture_2d_array<u32>;
@group(0) @binding(17) var tidal_out:texture_storage_2d_array<rgba16float,write>;
fn unpack_transfer(v:u32)->vec3f {
    let i=bitcast<i32>(v);
    return vec3f(f32((i<<20u)>>20u),f32((i<<8u)>>20u),f32(i>>24u))/vec3f(1024.,1024.,127.);
}
@compute @workgroup_size(8,8)
fn tide(@builtin(global_invocation_id) p:vec3u) {
    var signal=vec3f(0.);
    let w=state.phase[p.z/3u].z;
    for(var i=0; i<4; i++) {
        let layer=5*i32(p.z)+state.indices[i];
        let v=textureLoad(tidal_maps,p.xy,layer,0);
        signal+=state.weights[i]*mix(unpack_transfer(v.x),unpack_transfer(v.y),w);
    }
    textureStore(tidal_out,p.xy,p.z,vec4f(signal,0.));
}

const LENGTHS=vec2f(1187.,191.);
const SIZE=1024.;

fn response(uv:vec2f,i:i32)->vec3f {
    return textureSampleLevel(transfer,edge,uv,i,0.).xyz;
}
fn orbit(t:vec3f, real:vec3f, imag:vec3f)->vec3f {
    let d=real*t.x-imag*t.y;
    let r=normalize(vec2f(1.,t.z));
    let lateral=d.xz*r.x + vec2f(-d.z,d.x)*r.y;
    return vec3f(lateral.x,d.y,lateral.y);
}

fn sample_wave(uv:vec2f,i:i32)->vec3f {
    return textureSampleLevel(incoming,wrap,uv,i,0.).xyz;
}

struct Wave {
    d:vec3f,
    variance:f32,
    setup:f32,
    gain:f32,
    fresh:f32,
}

fn project(uv:vec2f,p:vec2f,band:i32)->Wave {
    let phase=state.phase[band];
    let q=p/LENGTHS[band];
    let st=q-phase.xy+vec2f(.5/256.);
    let base=textureSampleLevel(ocean,wrap,q,band,0.);
    let real=base.xyz-vec3f(0.,phase.w,0.);
    let a=response(uv,3*band);
    let b=response(uv,3*band+1);
    let c=response(uv,3*band+2);
    let i=5*band;
    let ar=sample_wave(st,i);
    let ai=sample_wave(st,i+1);
    let br=sample_wave(st,i+2);
    let bi=sample_wave(st,i+3);
    let d=orbit(a,ar,ai)+orbit(b,br,bi)+orbit(c,real-ar-br,sample_wave(st,i+4)-ai-bi);
    let power=state.energy[band].xyz;
    let local=dot(power,vec3f(dot(a.xy,a.xy),dot(b.xy,b.xy),dot(c.xy,c.xy)));
    let gain=min(1.4,local/max(1e-12,dot(power,vec3f(1.))));
    return Wave(d,local,phase.w*gain,gain,base.w);
}
fn shoulder(x:f32)->f32{
    let r=max(.65,x);
    return (.65+.35*(r-.65)/(r-.30))/r;
}
@compute @workgroup_size(8,8)
fn transform(@builtin(global_invocation_id) p:vec3u) {
    let uv=(vec2f(p.xy)+.5)/SIZE;
    let loc=state.geometry.xy+(uv-.5)*state.geometry.z;
    let depth=max(0.,textureSampleLevel(soundings,edge,uv,0.).x+state.geometry.w);
    if (depth==0.) {
        textureStore(position_out,p.xy,0,vec4f(0.));
        textureStore(position_out,p.xy,1,vec4f(0.));
        textureStore(local_out,p.xy,vec4f(0.));
        return;
    }
    let a=project(uv,loc,0);
    let b=project(uv,loc,1);
    let height=.73*depth;
    let lost=exp(-height*height/max(1e-12,8.*(a.variance+b.variance)));
    let energy=1.-lost;
    let gain=sqrt(energy);
    let da=vec3f(a.d*gain)+vec3f(0.,a.setup*energy,0.);
    let db=vec3f(b.d*gain)+vec3f(0.,b.setup*energy,0.);
    let sum=da+db;
    let relative=sum.y/(.5*height);
    let h=shoulder(abs(relative));
    let lateral=shoulder(length(sum.xz)/(.32*depth));
    let scale=vec3f(lateral,h,lateral);
    let crest=smoothstep(.37,1.13,relative);
    let plume=crest*min(1.,lost*2.5+smoothstep(.65,1.23,relative));
    let mask=saturate(vec2f(a.gain,b.gain))*energy;
    textureStore(position_out,p.xy,0,vec4f(da*scale,max(a.fresh*mask.x,plume)));
    textureStore(position_out,p.xy,1,vec4f(db*scale,b.fresh*mask.y));
    textureStore(local_out,p.xy,vec4f(mask,plume,depth));
}

@group(0) @binding(11) var positions:texture_2d_array<f32>;
@group(0) @binding(12) var local:texture_2d<f32>;
@group(0) @binding(13) var offshore:texture_2d_array<f32>;
@group(0) @binding(14) var<storage,read_write> history:array<vec2f>;
@group(0) @binding(15) var surface:texture_storage_2d_array<rgba16float,write>;

fn at(q:vec2i,band:i32)->vec3f {
    return textureLoad(positions,clamp(q,vec2i(0),vec2i(1023)),band,0).xyz;
}
@compute @workgroup_size(8,8)
fn publish(@builtin(global_invocation_id) p:vec3u) {
    let q=vec2i(p.xy);
    let uv=(vec2f(p.xy)+.5)/SIZE;
    let loc=state.geometry.xy+(uv-.5)*state.geometry.z;
    let source=textureLoad(local,q,0);
    let id=p.x+1024u*p.y;
    let exposure=source.xy;
    var foam=history[id]*vec2f(state.energy[0].w,state.energy[1].w);
    let ds=.5*SIZE/state.geometry.z;
    for (var k=0;k<2;k++) {
        let dx=vec3f(1.,0.,0.)+(at(q+vec2i(1,0),k)-at(q-vec2i(1,0),k))*ds;
        let dz=vec3f(0.,0.,1.)+(at(q+vec2i(0,1),k)-at(q-vec2i(0,1),k))*ds;
        let normal=cross(dz,dx);
        let slope=-normal.xz/max(.25,normal.y);
        let cover=textureSampleLevel(offshore,wrap,loc/LENGTHS[k],k,0.).z;
        let breaking=textureLoad(positions,q,k,0).w;
        // Clear dry land. A paused render must not dilute a wet beach.
        foam[k]=max(select(0.,foam[k],source.w>0.),breaking);
        textureStore(surface,q,k,vec4f(slope,max(cover*exposure[k],foam[k]),1.-normal.y));
    }
    history[id]=foam;
}
