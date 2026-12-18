// Trace the light to the sea through exactly the same 3D density that
// produces the visible sky. At altitude h the shadow is displaced along
// the beam by h / tan(elevation). All samples below the cloud base can
// share a single sea-level integral.
@group(1) @binding(0) var irradiance:texture_storage_2d<rgba8unorm,write>;
@compute @workgroup_size(8,8)
fn project_clouds(@builtin(global_invocation_id) id:vec3u) {
    let dims=textureDimensions(irradiance);
    if any(id.xy>=dims) {return;}
    let plane = ((vec2f(id.xy)+.5)/vec2f(dims)-.5)*g.sun_patch.z+g.sun_patch.xy;
    let storm=g.weather.w;
    let base=mix(1040.,470.,storm);
    let height=mix(1900.,2730.,g.weather.z);
    let origin=vec3f(plane.x+1900.,0.,plane.y-3200.);
    let ray=g.sun.xyz/g.sun.y;
    let extinction=(.0064+.0012*storm);
    let n=48.;
    let step=height/n;
    var tau=0.;
    var high=0.;
    for (var i=0;i<i32(n);i++) {
        let h=(f32(i)+.5)/n;
        let y=base+h*height;
        let p=origin+ray*y;
        let rho=density(p,h,true);
        tau+=rho;
        high+=rho*h;
        if tau*extinction*step>=14.*g.sun.y {break;}
    }
    let depth=tau*extinction*step/g.sun.y;
    textureStore(irradiance,id.xy,vec4f(exp(-depth),exp(-depth*.19),high/max(tau,.01),1.));
}
