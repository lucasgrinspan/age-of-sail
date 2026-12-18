// The crest surface is built once at launch, in material coordinates.
// Keep trajectories in metres, with gravity in the vertical direction.
// Material coordinates also drive the texture when a sheet rolls over.
@group(2) @binding(0) var<uniform> clock:History;
@group(2) @binding(1) var heights:texture_2d_array<f32>;

struct Parcel {
    @location(0) birth:vec4f,
    @location(1) launch:vec4f,
    @location(2) rest:vec4f,
    @builtin(vertex_index) vertex:u32,
}
struct Roller {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) tex:vec4f,
    @location(2) aeration:vec4f,
}
fn advance(parcel:Parcel)->Roller {
    let reference=clock.origin[parcel.vertex/CAP];
    let t=reference.z+parcel.birth.w;
    let offset=vec3f(reference.x,0.,reference.y);
    let position=offset+parcel.birth.xyz+parcel.launch.xyz*t+vec3f(0.,-4.905*t*t,0.);
    let weight=parcel.launch.w;
    let age=t/(.32+.64*weight);
    let flow=parcel.rest.xy+reference.xy;
    let material=vec4f(flow,parcel.rest.z,age);
    let signal=vec4f(weight,t,parcel.launch.y-9.81*t,parcel.launch.y);
    return Roller(g.vp*vec4f(position,1.),position,material,signal);
}

@vertex fn flight(parcel:Parcel)->Roller {return advance(parcel);}

@fragment fn roller(i:Roller)->@location(0) vec4f{
    let distance=length(g.eye.xyz-i.p);
    let gradient_x=dpdx(i.p);
    let gradient_y=dpdy(i.p);
    let normal=cross(gradient_y,gradient_x);
    let n=normalize(normal+vec3f(0.,1e-10,0.));
    let du=dpdx(i.tex.xy);
    let dv=dpdy(i.tex.xy);
    let strain=min(4.,abs(du.x*dv.y-du.y*dv.x)/max(1e-9,length(normal)));
    let age=i.tex.w;
    let agitation=i.aeration.x;
    let pos=i.tex.xy*.093+g.wake_phase.xy;
    let width=clamp(max(length(du),length(dv)),.0001,2.23*distance/g.lens.z);
    let bore=textureSampleLevel(noise_map,wrap,pos,max(0.,log2(width*100.)));
    let froth=textureSampleLevel(noise_map,wrap,pos*3.+.18*bore.rg,max(0.,log2(width*310.)));
    let fine=textureSampleLevel(noise_map,wrap,pos*10.+.156*froth.rg,max(0.,log2(width*1160.)));
    let spread=(bore.r-.5)*.83+(froth.g-.5)*1.4+(fine.g-.5)*1.28;
    let dense=agitation*flight_weight(i.aeration.y,age)*smoothstep(.061,.47,strain);
    let stretch=sqrt(length(normal)/max(1e-6,length(du)*length(dv)));
    let harm=1.-smoothstep(1.15,2.8,stretch);
    let opacity=smoothstep(.13,.64,dense*(.82+1.48*spread)*harm)*sheet_fraction(distance);
    if opacity<.007 {discard;}
    let ship=(g.body*vec4f(i.p-g.ship.xyz,0.)).xyz;
    if abs(ship.x)<g.course.z*.51 && abs(ship.z)<g.ship.w*.5 && ship.y<g.course.z*.65 {discard;}
    let shadow=occlusion(i.p)*cloud_shadow(i.p);
    let lambert=saturate(dot(n,g.sun.xyz)*.55+.5);
    let light=(g.ambient.rgb+g.sunlight.rgb*shadow*lambert+g.weather.w*vec3f(.22,.22,.235));
    let dots=1.-smoothstep(.015,.2,fine.b);
    let air=light*vec3f(.72,.78,.79)*(.38+.59*froth.g+.22*dots+.43*bore.r+.36*fine.g);
    let clear=g.crest.rgb*(.25+.37*lambert)+g.ambient.rgb*.26;
    let fade=saturate(.27+.73*age+spread*1.24+.3*agitation);
    let glow=g.celestial.x*vec3f(.011,.4,.72)*agitation;
    let color=mix(clear,air,fade)+g.modes.w*vec3f(.47,.52,.67)+glow;
    return vec4f(atmosphere(color,i.p,distance),opacity*.96);
}

fn sea(p:vec2f)->vec3f{
    let a=coastal(p,0.,0,textureSampleLevel(heights,wrap,p/g.lengths.x,0,0.));
    let b=coastal(p,0.,1,textureSampleLevel(heights,wrap,p/g.lengths.y,1,0.));
    return a.xyz+b.xyz;
}
struct Return {
    @builtin(position) clip:vec4f,
    @location(0) energy:vec3f,
}
@vertex fn impact(parcel:Parcel)->Return {
    let i=advance(parcel);
    let p=i.p.xz;
    var q=i.tex.xy+parcel.launch.xz*i.aeration.y;
    for(var j=0;j<2;j++) {
        q=p-sea(q).xz;
    }
    let height=g.weather.x+sea(q).y;
    let f=i.aeration.x*(1.-smoothstep(.69,1.07,i.tex.w));
    let velocity=-i.aeration.z;
    let coords=vec4f((p-g.wake.xy)*vec2f(2.,-2.)/g.wake.z,0.,1.);
    return Return(coords,vec3f(i.p.y-height,f,velocity));
}
@fragment fn aerate(i:Return)->@location(0) vec4f{
    let f=i.energy.y*(1.-smoothstep(.14,.56,abs(i.energy.x)))*smoothstep(-.3,1.7,i.energy.z);
    return vec4f(0.,0.,f*1.10,f*.68);
}
