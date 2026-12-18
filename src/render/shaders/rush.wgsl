// The solver supplies depth, relative XZ velocity and aeration. Resolve the
// moving foam on a much finer grid, in ship coordinates. The last channel
// gives the wetting pass a surface elevation in the hull's own Y axis.
struct DeckParameters {
    model:mat4x4f,
    timing:vec4f,
}
@group(1) @binding(0) var<uniform> deck:DeckParameters;
@group(1) @binding(1) var volume:texture_2d<f32>;
@group(1) @binding(2) var bed:texture_2d<f32>;
@group(1) @binding(3) var history:texture_2d<f32>;
@group(1) @binding(4) var next:texture_storage_2d<rgba16float,write>;

@group(1) @binding(5) var paths:texture_2d<f32>;
@group(1) @binding(6) var route:texture_storage_2d<rgba16float,write>;

fn column(uv:vec2f)->vec4f {
    return textureSampleLevel(volume,edge,uv,0.);
}

@compute @workgroup_size(8,8)
fn rush(@builtin(global_invocation_id) id:vec3u) {
    let uv=(vec2f(id.xy)+.5)/vec2f(textureDimensions(next));
    let extent=vec2f(g.course.z,g.ship.w);
    let p=(uv-.5)*extent;
    let dt=deck.timing.x;
    let state=column(uv-column(uv).yz*deck.timing.y/extent);
    let bottom=textureSampleLevel(bed,edge,uv,0.);
    // Do not bridge air gaps between the bulwark and the narrowing bow.
    if state.x<.0002 || bottom.w<.065 || bottom.z< -.065 {
        textureStore(next,vec2i(id.xy),vec4f(0.));
        textureStore(route,vec2i(id.xy),vec4f(0.));
        return;
    }
    let velocity=state.yz;
    let speed=length(velocity);
    let cells=vec2f(textureDimensions(volume));
    let dx=vec2f(.63/cells.x,0.);
    let dz=vec2f(0.,.63/cells.y);
    let left=column(uv-dx);
    let right=column(uv+dx);
    let fore=column(uv-dz);
    let aft=column(uv+dz);
    let grad=vec2f(right.x-left.x,aft.x-fore.x)*cells/(1.26*extent);
    let strain=vec2f(right.y-left.y,aft.z-fore.z)*cells/(1.26*extent);
    let compression=saturate(-(strain.x+strain.y)*.19);
    let edge_break=smoothstep(.026,.32,length(grad))*(.36+.64*smoothstep(.24,2.4,speed));
    let churn=saturate(state.a*.87+compression*.52+edge_break*.59);
    let eddy=field(p/1.83+g.eye.w*vec2f(.049,.078));
    let swirl=(eddy.rg-.5)*min(1.,speed)*(.12+churn*.46);
    let fine=field(p.yx/.84+eddy.rg*.09+g.eye.w*vec2f(.234,.0084));
    let local=clamp(.39*eddy.r+.62*fine.g+.49*(fine.a-.5),.0,1.);
    var foam=churn;
    var grit=local;
    // Two overlapping sets of material labels, reinitialized half a
    // cycle apart. Stored as displacements in metres for half precision.
    // On the visible half of each interval the label follows the fluid.
    let cycle=.73;
    let age=fract(vec2f(g.eye.w/cycle)+vec2f(0.,.5))*cycle;
    var shift=velocity.xyxy*min(age.xxyy,vec4f(.069));
    if dt>0. && dt<.3 {
        // Midpoint trace. A backwards characteristic leaving the rail is
        // fresh inflow, never a sample wrapped round from the opposite side.
        let middle=column(uv-velocity*.5*dt/extent);
        let origin_uv=uv-(mix(velocity,middle.yz,.72)+swirl)*dt/extent;
        let prev=textureSampleLevel(history,edge,origin_uv,0.);
        let keep=smoothstep(.0005,.005,prev.x);
        if all(origin_uv>=vec2f(0.)) && all(origin_uv<=vec2f(1.)) {
            foam=max(foam,prev.y*keep*exp(-dt*1.93));
            grit=mix(local,prev.z,keep*exp(-dt*(2.4+compression*5.3)));
            let memory=textureSampleLevel(paths,edge,origin_uv,0.);
            let carried=memory+((uv-origin_uv)*extent).xyxy;
            let joined=mix(shift,carried,keep);
            shift=select(velocity.xyxy*age.xxyy,joined,age.xxyy>=vec4f(dt));
        }
    }
    // A dry mast or hatch carries no sheet. Connect the surface across
    // obstacles only where a column above the obstacle actually exists.
    let h=state.x/max(.5,bottom.w);
    let step=min(bottom.y*smoothstep(.003,.053,h),h*.72);
    let chop=(grit-.5)*min(.075,h*.51)*(.16+.84*churn);
    let top=max(.0,h+step+chop);
    textureStore(route,vec2i(id.xy),shift);
    textureStore(next,vec2i(id.xy),vec4f(top,foam,grit,bottom.x+top));
}
