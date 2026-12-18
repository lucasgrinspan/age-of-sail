// Cone trace over the Eulerian chart. Sample the neighbourhood densely,
// then step progressively farther into the next train of waves. Each new
// horizon can hide only the portion of the cone still exposed to the sky.
// The result stores the weighted gradient, foam and blocked fraction.
fn trace_water(p:vec3f,ray:vec3f,spread:f32)->vec4f {
    let uv=wake_pos(p.xz);
    let step=ray.xz/g.wake.z;
    var l=1.27;
    var sum=vec4f(0.);
    let bias=.083;
    for(var i=0;i<9;i++) {
        let point=uv+step*l;
        let value=textureSampleLevel(wave_faces,edge,point,0,0.);
        let delta=(value.x-p.y-bias)/l-ray.y;
        let q=abs(point-.5);
        let reach=1.-smoothstep(.442,.499,max(q.x,q.y));
        let cone=spread+.068/l;
        let fraction=reach*smoothstep(-cone,cone,delta);
        sum+=vec4f(value.yzw,1.)*max(.0,fraction-sum.w);
        l*=1.732;
    }
    return vec4f(sum.xyz/max(.01,sum.w),sum.w);
}

// Secondary water radiance averaged over the reflection cone. Include
// the approximate sky return, finite surface reflectance and aeration.
// Suppress a third bounce in the troughs.
fn secondary_light(ray:vec3f,hit:vec3f)->vec3f {
    let n=normalize(vec3f(-hit.x,1.,-hit.y));
    let up=reflect(ray,n);
    let v=saturate(dot(-ray,n));
    let f=.02+.98*pow5(1.-v);
    let light=saturate(dot(n,g.sun.xyz));
    let scattered=(g.deep.rgb+.048*g.crest.rgb)*(.43+light);
    let reflection=mix(g.horizon.rgb,g.zenith.rgb,saturate(up.y*2.))*.64;
    let base=mix(scattered,reflection,min(.64,f)*smoothstep(-.38,.3,up.y));
    let froth=(g.ambient.rgb+g.sunlight.rgb*(.25+.56*light))*vec3f(.64,.72,.77);
    return mix(base,froth,saturate(hit.z*.86));
}
