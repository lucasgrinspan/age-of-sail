// A short free jet links each overtopped segment of the rail with the
// adjacent layer. Positive discharge is inboard. Scuppers launch from the
// planks. The exterior end always reaches below the sampled sea surface.
struct CrossSection {
    @location(0) lip:vec4f,
    @location(1) axis:vec4f,
    @location(2) stream:vec4f,
}
struct Veil {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) flow:vec4f,
    @location(2) info:vec4f,
}
const TRI = array<vec2f,6>(
    vec2f(0.,0.),vec2f(1.,0.),vec2f(0.,1.),
    vec2f(0.,1.),vec2f(1.,0.),vec2f(1.,1.));

@vertex fn curtain(q:CrossSection,@builtin(vertex_index) vertex:u32) -> Veil {
    let cell=vertex/6u;
    let uv=(vec2f(f32(cell%7u),f32(cell/7u))+TRI[vertex%6u])/vec2f(7.,22.);
    let lateral=uv.x*2.-1.;
    let axis=q.axis.xy;
    let tangent=vec2f(-axis.y,axis.x);
    let flux=abs(q.stream.z);
    let incoming=q.stream.z>0.;
    let side=select(-1.,1.,incoming);
    let strength=sqrt(flux/(flux+.64));
    let velocity=length(q.axis.zw);
    let jet=select(velocity*.14+.71,velocity*.36+.69,incoming);
    let drop=q.stream.y+.11;
    let exterior=q.stream.x+.44;
    let tag=q.stream.w;
    // Local travel away from the lip in both directions. A high bow
    // can ship a large stream without a wave crest at the rail.
    let s=uv.y*2.-1.;
    let transit=s*side*select(1.,.68,s>.0);
    let space=vec2f(uv.x*.18+tag*13.,(.34*transit-g.eye.w*(.36+jet*.13)));
    let froth=field(space);
    let ridge=1.-lateral*lateral*.84;
    let lift=strength*ridge*(.065+strength*.248)*(.55+.92*froth.r);
    let radial=select(.24+.40*strength,.29+jet*.23,s>.0);
    let u=select(0.,s,s>0.);
    let shear=dot(tangent,q.axis.zw)*u*side*.137;
    let width=max(.046,q.lip.w*.89)*mix(.33,1.1,smoothstep(.0,.15,strength));
    let spread=width*(1.+abs(s)*(.22+.8*strength));
    let jitter=(froth.rg-.5)*.16*strength;
    let shift=tangent*(lateral*spread+shear+jitter.x)
              +axis*(-s*radial+jitter.y);
    let dy=lift*(1.-s*s) - s*s*select(exterior,drop,s>.0)
           +s*strength*side*.19+strength*(froth.b-.5)*.14;
    let local=q.lip.xyz+vec3f(shift.x,dy,shift.y);
    let p=(deck.model*vec4f(local,1.)).xyz;
    return Veil(g.vp*vec4f(p,1.),p,vec4f(space,lateral,s),vec4f(strength,tag,flux,side));
}
@fragment fn overfall(w:Veil)->@location(0) vec4f {
    let v=normalize(g.eye.xyz-w.p);
    let raw=cross(dpdx(w.p),dpdy(w.p));
    let n=normalize(raw+vec3f(.00000001));
    let q=w.flow.xy;
    let bubbles=field(q*2.29);
    let twist=field(q*vec2f(3.2,2.1)+bubbles.gr*.056);
    let foam=saturate(.57+1.21*(bubbles.r-.52)+1.63*(twist.g-.5)+.29*(.37-twist.b));
    let rim=abs(w.flow.z)+.29*(twist.r-.5);
    let edge_alpha=1.-smoothstep(.58,1.,rim);
    let fade=1.-smoothstep(.65,1.,abs(w.flow.w));
    let depth=mix(.083,.85,w.info.x)*fade*edge_alpha;
    let coverage=depth*(.63+.92*foam)*min(1.,sqrt(w.info.z)*8.);
    let shade=occlusion(w.p)*cloud_shadow(w.p);
    let light=g.ambient.rgb+g.sunlight.rgb*shade*(.24+.57*abs(dot(n,g.sun.xyz)));
    let fresnel=pow5(1.-saturate(abs(dot(v,n))));
    let water=vec3f(.064,.30,.35)*(1.09-.34*w.info.w);
    let white=vec3f(.84,.94,.98)*(.69+twist.g*.57);
    let color=light*mix(water,white,saturate(foam+.33*fresnel));
    return vec4f(color,saturate(coverage));
}

// Individual, ballistic fragments. A single burst is shared by a group
// of counter-rotating beads and larger wisps born across the same jet.
struct Splash {
    @location(0) origin:vec4f,
    @location(1) velocity:vec4f,
    @location(2) tangent:vec4f,
    @location(3) up:vec4f,
}
struct Bead {
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
    @location(1) data:vec4f,
}
@vertex fn launch_drop(e:Splash,@builtin(vertex_index) i:u32)->Bead {
    let grain=f32(i/6u);
    let seed=vec2f(e.tangent.w,grain*6.319);
    let a=vec4f(hash(seed),hash(seed+63.),hash(seed+17.),hash(seed+3.7));
    let b=vec3f(hash(seed+1.),hash(seed+5.),hash(seed+9.));
    let t=e.origin.w+a.x*e.up.w;
    let strength=e.velocity.w;
    let spray=grain<2.;
    let life=select(.20+a.w*.68,.44+a.w*.66,spray)*(.63+.45*strength);
    let uv=TRI[i%6u]*2.-1.;
    if t>=life {
        return Bead(vec4f(0.,0.,2.,1.),uv,vec4f(0.));
    }
    let mist=select(0.,1.,spray);
    let speed=e.velocity.xyz+e.up.xyz*(.23+.87*a.y)+(b-.5)*(.74+strength*4.);
    let velocity=speed+vec3f(0.,-9.81*t,0.);
    let wind=vec3f(g.wind.x,0.,g.wind.y);
    let push=(wind-speed)*(.048+.15*mist);
    let p=e.origin.xyz+e.tangent.xyz*(a.z-.5)*1.73+t*(velocity+(vec3f(0.,4.905,0.)+push)*t);
    let clip=g.vp*vec4f(p,1.);
    let projected=g.vp*vec4f(velocity,0.);
    let momentum=(projected.xy-clip.xy*(projected.w/max(.1,clip.w)))*g.lens.xy;
    let axis=normalize(momentum+vec2f(.0002));
    let breadth=vec2f(-axis.y,axis.x);
    let radius=select(.008+.041*b.x*b.x,.067+.19*b.x,spray)*(.41+.71*strength);
    let pixels=min(g.lens.y*.056,max(.9,g.lens.z*radius/max(.24,clip.w)));
    let size=vec2f(1.+.95*(1.-mist),.78+mist*.19)*pixels;
    let offset=axis*uv.x*size.x+breadth*uv.y*size.y;
    let alive=(1.-smoothstep(.51,1.,t/life))*smoothstep(.002,.057,t);
    let amount=min(1.,e.up.w*60.)*smoothstep(.3,1.74,clip.w)*alive;
    let alpha=amount*min(1.,strength)*select(.54,.093,spray);
    return Bead(clip+vec4f(2.*offset*clip.w/g.lens.xy,0.,0.),uv,vec4f(alpha,a.yz,mist));
}
@fragment fn spray_drop(v:Bead)->@location(0) vec4f {
    let n=field(v.uv*.217+v.data.yz);
    let d=v.uv+.55*(n.rg-.5);
    let intensity=1.-saturate(dot(d,d));
    let mask=mix(intensity,saturate(intensity*(.67+2.73*(n.r-.5))),v.data.w);
    let color=(g.ambient.rgb*1.21+g.sunlight.rgb*.39+vec3f(.25)*g.modes.w)*(.71+.65*n.g);
    return vec4f(color,mask*v.data.x);
}
