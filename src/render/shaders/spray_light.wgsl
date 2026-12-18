struct Drop {origin:vec4f, initial:vec4f, life:vec4f,}
@group(1) @binding(0) var<storage,read> drops:array<Drop>;
@group(1) @binding(1) var<storage,read> args:array<u32>;
@group(1) @binding(2) var<storage,read_write> medium:array<atomic<u32>>;

@compute @workgroup_size(128)
fn splat(@builtin(global_invocation_id) id:vec3u) {
    if id.x>=args[1] {return;}
    let drop=drops[id.x];
    let t=drop.life.y;
    if drop.life.x<0. || drop.origin.w<=.0 || t>=drop.life.z {return;}
    let progress=t/drop.life.z;
    let mist=drop.life.w>.706;
    let pos=drop_position(drop.origin.xyz,drop.initial.xyz,t,mist);
    let p=cells(pos);
    if !interior(p) {return;}
    let r=drop_radius(drop.origin.w,progress,mist);
    let area=r*r*select(1.66,2.31,mist);
    let tau=drop.initial.w*area*phase_weight(progress)/(METRES.x*METRES.y);
    if tau<.0001 {return;}
    let u=fract(p);
    let base=vec3u(p);
    // A tent kernel, normalized in each dimension. All samples of this
    // cell add with integer arithmetic, independent of workgroup order.
    for(var i=0u;i<8u;i++){
        let corner=vec3u(i&1u,(i>>1u)&1u,i>>2u);
        let w=mix(vec3f(1.)-u,u,vec3f(corner));
        let weight=w.x*w.y*w.z;
        atomicAdd(&medium[bin(base+corner)],u32(round(weight*tau*FIXED)));
    }
}

@compute @workgroup_size(8,8)
fn integrate(@builtin(global_invocation_id) id:vec3u) {
    if any(id.xy>=VOLUME.xy) {return;}
    var k=bin(id);
    var depth=0u;
    for(var i=0u;i<VOLUME.z;i++) {
        let local=atomicLoad(&medium[k]);
        atomicStore(&medium[k],depth+local/2u);
        depth+=local;
        k+=LAYER;
    }
}
