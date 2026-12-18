// Connected part of a displaced sheet. The free edge thins, tears
// and lays bubbles down where it comes back into the sea.
struct Point {
    @location(0) position:vec4f, // relative xyz, visibility
    @location(1) velocity:vec4f, // m/s, strength
    @location(2) phase:vec4f,    // station, age, breakup, impact
}
struct Air {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) phase:vec4f,
    @location(2) age:vec2f,
}
@vertex fn arc(point:Point)->Air{
    let pos=g.ship.xyz+point.position.xyz;
    let uv=vec2f(point.phase.x*g.ship.w*.29,(point.phase.y-g.eye.w)*1.67);
    return Air(g.vp*vec4f(pos,1.),pos,vec4f(uv,point.position.w,point.velocity.w),point.phase.yz);
}
@fragment fn spilling(i:Air)->@location(0) vec4f {
    let d=g.eye.xyz-i.p;
    let distance=length(d);
    let facing=d/distance;
    let axis=cross(dpdy(i.p),dpdx(i.p));
    let n=normalize(axis+vec3f(.0,1e-10,.0));
    // The ratio of material area to world area is a thickness proxy.
    // Thin sheets tear readily where neighbouring jets separate.
    let du=dpdx(i.phase.xy);
    let dv=dpdy(i.phase.xy);
    let area=max(1e-10,abs(du.x*dv.y-du.y*dv.x));
    let strain=area/max(1e-9,length(axis));
    let stretch=length(dpdx(i.p)*dv.y-dpdy(i.p)*du.y)*.29/area;
    let speed=length(dpdy(i.p)*du.x-dpdx(i.p)*dv.x)*1.67/area;
    let tex=textureSample(noise_map,wrap,i.phase.xy*.76);
    let wisps=textureSample(noise_map,wrap,i.phase.xy*vec2f(2.63,1.58)+tex.rg*.17);
    let cells=textureSample(noise_map,wrap,(i.p.xz*.093+g.wake_phase.xy)*4.+vec2f(.17,.283)*i.p.y+wisps.rg*.062);
    let spray=(tex.g-.5)*1.36+(wisps.g-.5)*1.13+.24*(wisps.r-.5);
    let tear=i.age.y;
    let thickness=smoothstep(.007,.121,strain)*(1.-smoothstep(2.7,6.,stretch))*
                  (1.-smoothstep(16.,28.,speed));
    let weight=i.phase.z*(.76+spray+cells.r-.5)-tear*.64;
    let opacity=smoothstep(.14,.94,weight)*thickness*(.81-.47*tear);
    if opacity<.002 {discard;}
    let l=g.sun.xyz;
    let visibility=occlusion(i.p+.066*n)*cloud_shadow(i.p);
    let cos=abs(dot(l,n));
    let air=saturate(.38+i.phase.w*.37+i.age.x*.72+spray*.91);
    let white=(g.ambient.rgb*1.08+g.sunlight.rgb*(.52+.59*cos)*visibility
             +vec3f(.21,.2,.19)*g.weather.w)*vec3f(.68,.746,.753);
    let light=g.crest.rgb*(.18+.37*cos)*(.55+.45*visibility);
    let r=reflect(-facing,n);
    let sky=skylight(normalize(vec3f(r.x,abs(r.y),r.z)),false);
    let sheet=mix(light,sky,.08+.62*pow5(1.-saturate(abs(dot(facing,n)))));
    let glow=vec3f(.033,.71,1.28)*g.celestial.x*(.21+tex.r)*air;
    let foam=white*(.47+.76*tex.g+.29*wisps.g);
    let color=mix(sheet,foam,air)+glow+g.modes.w*vec3f(.34,.53,.674);
    return vec4f(atmosphere(color,i.p,distance),opacity);
}

struct Boil {
    @builtin(position) clip:vec4f,
    @location(0) uv_weight:vec3f,
}
@vertex fn splash(i: Point, @builtin(vertex_index) vertex: u32)->Boil{
    if i.phase.w<=.001 {return Boil(vec4f(.0,.0,-1.,1.),vec3f(.0));}
    let corner=array<vec2f,6>(vec2f(-1,-1),vec2f(1,-1),vec2f(-1,1),
                               vec2f(-1,1),vec2f(1,-1),vec2f(1,1))[vertex];
    let width=.28+.48*i.velocity.w;
    let xz=g.ship.xz+i.position.xz+width*corner;
    return Boil(vec4f((xz-g.wake.xy)*vec2f(2.,-2.)/g.wake.z,.0,1.),vec3f(corner,i.phase.w));
}
@fragment fn entrain(i:Boil)->@location(0) vec4f{
    let r=i.uv_weight.xy;
    let f=sqr(saturate(1.-dot(r,r)))*i.uv_weight.z;
    return vec4f(.0,.0,.23*f,.16*f);
}

// Approximate the attached water below the separating sheet with a
// line integral of pressure head. Add its analytical derivative to
// the slope field so reflections and refraction follow the same wave.
struct Pile {
    @builtin(position) clip:vec4f,
    @location(0) radial:vec4f, // radius in sigma units, gain, inverse sigma
}
@vertex fn bank(p:Point,@builtin(vertex_index) vertex:u32)->Pile {
    let head=-p.phase.w;
    let corner=array<vec2f,6>(vec2f(-1,-1),vec2f(1,-1),vec2f(-1,1),
                               vec2f(-1,1),vec2f(1,-1),vec2f(1,1))[vertex];
    let sigma=.33+g.course.z*.05+.56*head;
    let r=3.15*corner;
    let xz=g.ship.xz+p.position.xz+sigma*r;
    let dl=g.ship.w*(1.+.4*p.velocity.w)/127.;
    let coeff=dl*head/(2.50663*sigma);
    return Pile(vec4f((xz-g.wake.xy)*vec2f(2.,-2.)/g.wake.z,.0,1.),vec4f(r,coeff,1./sigma));
}
@fragment fn swell(i:Pile)->@location(0) vec4f{
    let r=i.radial.xy;
    let h=i.radial.z*exp(-.5*dot(r,r));
    return vec4f(h,.0,-r*i.radial.w*h);
}
