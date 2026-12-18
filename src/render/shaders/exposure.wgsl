// Shade one small part of a wave, independently of the camera. The
// chart moves with the water. The outer band fades into the offshore
// approximation, so lighting is continuous as the wake patch slides.
@group(1) @binding(0) var faces:texture_2d<f32>;
@group(1) @binding(1) var light:texture_storage_2d<rgba16float,write>;

fn level(uv:vec2f)->f32 {return textureSampleLevel(faces,edge,uv,0.).x;}

// Sample the sky above the wave at eight azimuths. The solid angle of
// the hidden sky contracts towards the horizon on exposed ridges.
fn surroundings(uv:vec2f,y:f32)->vec2f {
    let step=1./g.wake.z;
    var obscured=.0;
    var relief=.0;
    var u=vec2f(1.,0.);
    for(var i=0;i<8;i++){
        let axis=u*step;
        let a=(level(uv+axis*3.)-y)/3.;
        let b=(level(uv+axis*12.)-y)/12.;
        let c=(level(uv+axis*36.)-y)/36.;
        let high=max(.0,max(a,max(b,c)));
        obscured+=high*inverseSqrt(1.+high*high);
        relief+=.21*a+.57*b+.22*c;
        u=vec2f(u.x-u.y,u.x+u.y)*.70710678;
    }
    return vec2f(smoothstep(.027,.205,-relief*.125),min(.36,obscured*.114));
}

@compute @workgroup_size(8,8)
fn illuminate(@builtin(global_invocation_id) id:vec3u) {
    let uv=(vec2f(id.xy)+.5)/vec2f(textureDimensions(faces));
    let f=textureLoad(faces,vec2i(id.xy),0);
    let step=g.sun.xz/g.wake.z;
    var l=.84;
    var shadow=.0;
    var path=.0;
    // Follow the solar ray as it leaves the surface and a nearby
    // chord through a thin layer of water. Integrate the length of
    // the immersed parts, even when several crests block the same ray.
    for(var i=0;i<18;i++) {
        let next=uv+step*l;
        let h=level(next)-f.x-g.sun.y*l;
        let d=abs(next-.5);
        let edge_fade=1.-smoothstep(.444,.499,max(d.x,d.y));
        let spread=.084+.032*l;
        let blocked=smoothstep(-spread,spread,h-.046);
        shadow=max(shadow,blocked*edge_fade);
        path+=smoothstep(-spread,spread,h+.39)*edge_fade*l*.298;
        l*=1.348;
    }
    let sky=surroundings(uv,f.x);
    // Approximate transmission through a narrow top. The chords have
    // a longer path where a wave rises between the surface and the sun.
    let high=smoothstep(-.037,.36,dot(f.yz,g.sun.xz));
    let thin=high*exp(-path*.187);
    textureStore(light,vec2i(id.xy),vec4f(shadow,thin,sky));
}
