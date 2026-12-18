struct Basis {
    model: mat4x4f,
    runoff: vec4f,
    boarding: vec4f,
}
@group(1) @binding(0) var waves: texture_2d_array<f32>;
@group(1) @binding(1) var pressure: texture_2d<f32>;
@group(1) @binding(2) var last_film: texture_3d<f32>;
@group(1) @binding(3) var film: texture_storage_3d<rgba16float,write>;
@group(1) @binding(4) var<uniform> basis: Basis;
@group(1) @binding(5) var shipped: texture_2d<f32>;

// Locate the water surface at a world coordinate even though crests
// move horizontally. Very short ripples are filtered at the voxel scale.
fn sea_at(rest:vec2f) -> vec4f {
    return coastal(rest,0.,0,textureSampleLevel(waves,wrap,rest/g.lengths.x,0,0.))+
           coastal(rest,0.,1,textureSampleLevel(waves,wrap,rest/g.lengths.y,1,0.));
}
@compute @workgroup_size(4,4,4)
fn soak(@builtin(global_invocation_id) id:vec3u) {
    let uv=(vec3f(id)+.5)/vec3f(textureDimensions(film));
    let p=(basis.model*vec4f(uv-FILM_CENTER,1.)).xyz;
    var rest=p.xz;
    for(var i=0;i<3;i++) {
        rest=mix(rest,p.xz-sea_at(rest).xz,.77);
    }
    let fine=textureSampleLevel(waves,wrap,rest/g.lengths.z,2,1.);
    let wave=sea_at(rest);
    let wake=textureSampleLevel(pressure,edge,(p.xz-g.wake.xy)/g.wake.z+.5,0.);
    let bank=runup(p.xz);
    let air=p.y-(surf_level(g.weather.x+wave.y,bank)+fine.y*surf_detail(bank)+wake.x);
    let dt=basis.runoff.w;
    let froth=saturate((wave.w+fine.w)*.83+.235*abs(wake.y)+1.31*length(wake.zw));
    var now=1.-smoothstep(.015,.27+.24*froth,air);
    if basis.boarding.w>.5 {
        let local=(uv-FILM_CENTER)*basis.boarding.xyz;
        let st=local.xz/vec2f(g.course.z,g.ship.w)+.5;
        let sheet=textureSampleLevel(shipped,edge,st,0.);
        if sheet.x>.001 && all(abs(st-.5)<vec2f(.5)) {
            let wet=smoothstep(-.33,.015,sheet.a-local.y)*smoothstep(.0,.012,sheet.x);
            now=max(now,wet*smoothstep(-.38,-.099,local.y-sheet.a+sheet.x));
        }
    }
    var surface=now;
    var moisture=now;
    if dt>0. && dt<.35 {
        let prev=textureLoad(last_film,vec3i(id),0);
        let source_uv=uv-basis.runoff.xyz*dt;
        let advected=textureSampleLevel(last_film,edge,source_uv,0.);
        surface=max(surface,advected.y*exp(-dt*1.94));
        moisture=max(moisture,prev.z*exp(-dt*.29));
    }
    textureStore(film,vec3i(id),vec4f(air,surface,moisture,froth));
}
