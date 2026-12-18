// Water in the immediate neighbourhood of the planking. The pressure
// solution below this sheet already includes the ship's own depression.
const STATIONS=128u;
const TRACKS=STATIONS*2u;
const STEPS=72u;
struct Entry {
    pose:mat4x4f,
    velocity:vec4f, // origin velocity, design draft
    angular:vec4f,  // angular velocity, freeboard
    offset:vec4f,   // previous centre minus current, elapsed time
    clock:vec4f,    // fraction, crossings, circular index, frequency
    flow:array<array<vec4f,9>,2>,
}
struct Jet {
    p:vec4f,         // origin relative to centre, wet fraction
    velocity:vec4f,  // world velocity, strength
    crossflow:vec4f, // outward normal xz, speed through water, launch head
}
struct Point {
    position:vec4f, // relative xyz, visibility
    velocity:vec4f, // m/s, strength
    phase:vec4f,    // station, age, breakup, impact
}
@group(1) @binding(0) var<uniform> hull:Entry;
@group(1) @binding(1) var lines:texture_2d<f32>;
@group(1) @binding(2) var waves:texture_2d_array<f32>;
@group(1) @binding(3) var wake:texture_2d<f32>;
@group(1) @binding(4) var<storage,read_write> jets:array<Jet>;
@group(1) @binding(5) var<storage,read_write> points:array<Point>;

fn surface(rest:vec2f)->vec3f{
    return coastal(rest,0.,0,textureSampleLevel(waves,wrap,rest/g.lengths.x,0,0.)).xyz+
           coastal(rest,0.,1,textureSampleLevel(waves,wrap,rest/g.lengths.y,1,0.)).xyz;
}
fn height(xz:vec2f)->f32{
    var uv=xz;
    for(var k=0;k<3;k++) { uv=mix(uv,xz-surface(uv).xz,.8); }
    let bank=runup(xz);
    return surf_level(g.weather.x+surface(uv).y,bank)+surf_detail(bank)*textureSampleLevel(waves,wrap,uv/g.lengths.z,2,1.).y
       +textureSampleLevel(wake,edge,(xz-g.wake.xy)/g.wake.z+.5,0.).x;
}
fn skin(s:f32,h:f32,side:f32)->vec3f{
    let size=vec2f(textureDimensions(lines));
    let uv=(vec2f(s,(1.+h)*.5)*(size-1.)+.5)/size;
    let point=textureSampleLevel(lines,edge,uv,0.).xyz*vec3f(side,1.,1.);
    return (hull.pose*vec4f(point,0.)).xyz;
}

// Follow the rail-to-keel section, including the overhanging quarters.
// Use opposing signs to keep successive estimates on the same branch.
fn attached(index:u32)->Jet{
    let side=select(-1.,1.,index>=STATIONS);
    let s=f32(index%STATIONS)/f32(STATIONS-1u);
    let water=clamp(s*8.,.0,7.99999);
    let k=u32(water);
    let flow=mix(hull.flow[index/STATIONS][k],hull.flow[index/STATIONS][k+1u],fract(water));
    var h=0.;
    var lower=-1.;
    var upper=1.;
    let up=hull.pose[1].y;
    for (var i=0;i<6;i++){
        let p=g.ship.xyz+skin(s,h,side);
        let e=height(p.xz)-p.y;
        if abs(e)<.009 {break;}
        if e>0. {lower=h;} else {upper=h;}
        let scale=select(hull.angular.w,hull.velocity.w,h<0.);
        let estimate=h+e/max(.2,up*scale);
        h=select(.5*(upper+lower),estimate,estimate>=lower && estimate<=upper);
    }
    let p=skin(s,h,side);
    let fore=skin(s-.019,h,side);
    let aft=skin(s+.019,h,side);
    let rise=skin(s,h+.034,side)-skin(s,h-.034,side);
    let normal=normalize(side*cross(rise,aft-fore)+vec3f(0.,.00001,0.));
    let facing=normal.xz/max(.21,length(normal.xz));
    let relative=hull.velocity.xyz+cross(hull.angular.xyz,p)-flow.xyz;
    let speed=length(relative.xz);
    let closing=max(0.,dot(relative,normal));
    let entry=max(.0,-relative.y);
    let pace=smoothstep(.7,8.7,speed);
    // The normal component of the displaced flow follows the flare.
    // Strong vertical entry also throws water up the side behind the bow.
    let squeeze=min(10.,closing+.41*entry);
    let power=smoothstep(.37,6.9,squeeze+.52*pace);
    let noise=field(vec2f(s*2.23,g.eye.w*.28+side*.3)).rg-.5;
    let head=(.087*pace+.234*min(3.43,squeeze*squeeze/19.62))*(1.+.53*noise.x);
    let v=saturate(1.-smoothstep(.74,1.,abs(h)))*smoothstep(.07,.56,up);
    let end=1.-smoothstep(.92,1.,s);
    let wet=v*end*smoothstep(.2,1.62,squeeze+1.02*pace);
    let outward=min(8.,squeeze*1.10+.38*pace)*(1.+.25*noise.y);
    let lift=min(7.,.449*squeeze+.37*pace)*(1.+.29*noise.x);
    let along=1.-smoothstep(.0,.9,abs(normal.y));
    let tip=skin(s,h+head/select(hull.angular.w,hull.velocity.w,h<0.),side);
    let origin=tip-normal*.037;
    let lateral=facing*outward + relative.xz*.076*along;
    let u=flow.xyz+vec3f(lateral.x,lift,lateral.y);
    return Jet(vec4f(origin,wet),vec4f(u,power),vec4f(facing,speed,head));
}
fn slot(index:u32,previous:u32)->u32 {
    return index + TRACKS*(1u+(u32(hull.clock.z)+STEPS-previous)%STEPS);
}

@compute @workgroup_size(64)
fn contact_line(@builtin(global_invocation_id) id:vec3u) {
    let k=id.x;
    let now=attached(k);
    var last=jets[k];
    last.p+=vec4f(hull.offset.xyz,0.);
    jets[k]=now;
    let dt=hull.offset.w;
    if dt<=0. || dt>.21 {
        for(var j=0u;j<STEPS;j++) {
            let age=(hull.clock.x+f32(j))/hull.clock.w;
            var first=now;
            first.p-=vec4f(hull.velocity.xyz*age,0.);
            jets[slot(k,j)]=first;
        }
        return;
    }
    // Deposit the new strips at fixed physical times, even on displays
    // refreshing faster than 60 Hz. Old strips do not resample each other.
    for(var j=0u;j<u32(hull.clock.y);j++){
        let weight=saturate((hull.clock.x+f32(j))/(hull.clock.w*dt));
        jets[slot(k,j)]=Jet(mix(now.p,last.p,weight),mix(now.velocity,last.velocity,weight),
                            mix(now.crossflow,last.crossflow,weight));
    }
}

// Signed clearance of a moving parcel from the moulded side it left.
// A bow accelerating or turning into an old parcel can catch up with it.
// Discard it once it is back on the planks. The deck solver owns the
// water that passes the rail, including any that crosses the centreline.
fn clearance(p:vec3f,index:u32)->f32 {
    let local=(transpose(hull.pose)*vec4f(p,0.)).xyz;
    let side=select(-1.,1.,index>=STATIONS);
    let q=vec3f(local.x*side,local.yz);
    let scale=select(hull.angular.w,hull.velocity.w,q.y<0.);
    let size=vec2f(textureDimensions(lines));
    var s=q.z/g.ship.w+.5;
    var h=clamp(q.y/scale,-1.,1.);
    var edge_p=vec3f(0.);
    for(var i=0;i<3;i++){
        let uv=(vec2f(s,h*.5+.5)*(size-1.)+.5)/size;
        edge_p=textureSampleLevel(lines,edge,uv,0.).xyz;
        s+=(q.z-edge_p.z)/g.ship.w;
        h=clamp(h+(q.y-edge_p.y)/scale,-1.,1.);
    }
    return max(q.x-edge_p.x,max(-s,s-1.)*g.ship.w);
}

@compute @workgroup_size(64)
fn free_sheet(@builtin(global_invocation_id) id:vec3u) {
    let k=id.x;
    let row=id.y;
    let j=select(slot(k,max(row,1u)-1u),k,row==0u);
    let age=max(.0,f32(row)-1.+hull.clock.x)/hull.clock.w;
    var jet=jets[j];
    if row>u32(hull.clock.y) && hull.offset.w>0. && hull.offset.w<=.21 {
        jet.p+=vec4f(hull.offset.xyz,0.);
        jets[j].p=jet.p;
    }
    let gravity=vec3f(g.wind.x*.043,-9.81,g.wind.y*.043);
    let v=jet.velocity.xyz+gravity*age;
    let p=jet.p.xyz+(jet.velocity.xyz+.5*age*gravity)*age;
    let s=f32(k%STATIONS)/f32(STATIONS-1u);
    let h=height(p.xz+g.ship.xz)-g.ship.y;
    let air=p.y-h;
    let power=jet.velocity.w;
    var impact=select(.0,-jet.crossflow.w*jet.p.w,row==0u);
    if row>0u && jet.p.w>0. && air<-.016 && age>.05 {
        // A detached element can land only once. Send its turbulence
        // downstream with the foam field even if a trough opens beneath it.
        impact=jet.p.w*smoothstep(.05,.26,age)*power*smoothstep(.0,2.,-v.y);
        jets[j].p.w=0.;
    }
    if row>0u && jet.p.w>0. {
        let gap=clearance(p,k);
        if gap<-.068 && age>.034 {jets[j].p.w=0.;}
        jet.p.w*=smoothstep(-.069,.025,gap);
    }
    let torn=smoothstep(.17,.84,age+.033*air);
    let alpha=jet.p.w*(1.-smoothstep(.75,1.19,age))*smoothstep(-.07,.02,air);
    points[row*TRACKS+k]=Point(vec4f(p,alpha),vec4f(v,power),vec4f(s,age,torn,impact));
}
