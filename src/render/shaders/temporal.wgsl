// Signed distance is stored alongside HDR radiance. Negative identifies
// the player's vessel. Zero is sky (directions at infinity). For other
// pixels the world frame is a better approximation, with less history
// trusted for changing wave normals, flying spray and thin distant rigging.
fn encode(rgb:vec3f)->vec3f {
    let y=dot(rgb,vec3f(.25,.5,.25));
    return vec3f(y,(rgb.r-rgb.b)*.5,rgb.g-y)/(1.+y);
}
fn decode(c:vec3f)->vec3f {
    return max(vec3f(0.),vec3f(c.x+c.y-c.z,c.x+c.z,c.x-c.y-c.z)/max(.002,1.-c.x));
}

@fragment fn temporal(input:Full)->@location(0) vec4f {
    let xy=vec2i(input.position.xy);
    let current=textureLoad(scene,xy,0);
    if g.temporal.w<.5 {return current;}
    let uv=input.uv;
    let ray=ray_for(uv+g.temporal.xy);
    let ship=current.a<0.;
    let sky=current.a==0.;
    var depth=abs(current.a);
    if ship {
        // Partly covered MSAA samples over sky can underestimate depth
        // along a rope. Constrain them to the vicinity of the mast.
        depth=max(depth,distance(g.eye.xyz,g.ship.xyz)-g.ship.w*.71);
    }
    var p=g.eye.xyz+ray*depth;
    if ship {p=(g.ship_back*vec4f(p,1.)).xyz;}
    let clip=g.last_vp*select(vec4f(p,1.),vec4f(ray,0.),sky);
    let st=screen_uv(clip);
    if clip.w<=0. || any(st<=vec2f(0.)) || any(st>=vec2f(1.)){return current;}
    let previous=textureSampleLevel(glare,edge,st,0.);
    let z=abs(previous.a);
    let mismatch=abs(distance(p,g.last_eye.xyz)-z);
    let motion=length((uv-st)*g.lens.xy);
    let trust=smoothstep(0.,.13,mismatch/max(.25,depth));
    var weight=mix(.79,.48,smoothstep(.001,.028,g.last_eye.w));
    weight*=1.-.74*trust;
    if ship {weight=.774-.28*trust;}
    if sky {weight=select(.22,.88,z<.1);}
    if previous.a*current.a<0. {weight*=.25;}
    weight*=g.temporal.z*(1.-smoothstep(12.,84.,motion));
    // Variance clipping in compressed luma & chroma space keeps a hot
    // glint or a limb of a sail from leaving a trail across the sea.
    let center=encode(current.rgb);
    var lo=center;
    var hi=center;
    var sum=vec3f(0.);
    var sq=vec3f(0.);
    for(var y=-1;y<=1;y++) {
        for(var x=-1;x<=1;x++) {
            let q=clamp(xy+vec2i(x,y),vec2i(0),vec2i(g.lens.xy)-vec2i(1));
            let a=encode(textureLoad(scene,q,0).rgb);
            sum+=a;
            sq+=a*a;
            lo=min(lo,a);
            hi=max(hi,a);
        }
    }
    let mean=sum/9.;
    let sigma=sqrt(max(vec3f(0.),sq/9.-mean*mean));
    let radius=sigma*select(1.11,1.53,ship||sky)+vec3f(.0018,.001,.001);
    let history=clamp(encode(previous.rgb),max(lo,mean-radius),min(hi,mean+radius));
    let reactive=1.-smoothstep(.128,.52,abs(history.x-center.x));
    return vec4f(decode(mix(center,history,weight*reactive)),current.a);
}
