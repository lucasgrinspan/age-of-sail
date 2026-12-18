// Glyph coverage in R8. Solid geometry uses the white texel in the corner.
@group(0) @binding(0) var glyphs: texture_2d<f32>;
@group(0) @binding(1) var bilinear: sampler;
@group(0) @binding(2) var chart:texture_2d<f32>;
struct Mark {
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
    @location(1) color:vec4f,
}
@vertex fn vertex(@location(0) p:vec2f,@location(1) uv:vec2f,@location(2) color:vec4f)->Mark {
    return Mark(vec4f(p,0.,1.),uv,color);
}
fn mark_contour(d:f32,t:f32,w:f32)->f32 {
    return 1.-smoothstep(.19*w,1.03*w,abs(d-t));
}
fn lead_line(p:vec2f, data:vec4f)->vec4f {
    let t=textureSampleLevel(chart,bilinear,p,0.).r;
    let dx=vec2f(1./data.z,0.);
    let dy=vec2f(0.,1./data.w);
    let a=textureSampleLevel(chart,bilinear,p+dx,0.).r-textureSampleLevel(chart,bilinear,p-dx,0.).r;
    let b=textureSampleLevel(chart,bilinear,p+dy,0.).r-textureSampleLevel(chart,bilinear,p-dy,0.).r;
    let fall=vec2f(a,b)*.5;
    let d=t+data.x;
    let w=max(.035,length(fall));
    let relief=dot(normalize(vec3f(-fall,2.)),vec3f(-.55,-.62,.53));
    let ochre=vec3f(.22,.161,.083)*(.82+.49*relief);
    let land=mix(ochre,vec3f(.087,.091,.057)*(.7+.75*relief),smoothstep(.15,15.,-d));
    let contour=mark_contour(d,5.,w)+mark_contour(d,8.,w)+mark_contour(d,12.,w)+mark_contour(d,16.,w)+mark_contour(d,20.,w);
    let channels=mix(vec3f(.028,.184,.184),vec3f(.006,.038,.071),smoothstep(3.,20.,d));
    let caution=vec3f(.48,.223,.08)*(.72+.25*relief);
    var shallow=mix(channels,caution,1.-smoothstep(-.1,.11,d-data.y));
    shallow+=vec3f(.074,.155,.147)*contour*.41;
    let water=mix(shallow,land,1.-smoothstep(-w*.5,w*.52,d));
    let beach=mark_contour(d,0.,w*1.24);
    let c=mix(water,vec3f(.68,.53,.23),beach*.74);
    return vec4f(c,.972);
}
@fragment fn paint(i:Mark)->@location(0) vec4f {
    if i.uv.x< -3.5 {
        return lead_line(i.uv+vec2f(5.,0.),i.color);
    }
    if i.uv.x < -.5 {
        let uv = i.uv + vec2f(2., 0.);
        let soft = vec2f(1.) - smoothstep(vec2f(.32), vec2f(1.), uv);
        return vec4f(i.color.rgb, i.color.a * soft.x * soft.y);
    }
    let coverage=textureSampleLevel(glyphs,bilinear,i.uv,0.).r;
    if i.uv.x<.0004 { return i.color; }
    let d = vec2f(1.)/vec2f(textureDimensions(glyphs));
    let edge = textureSampleLevel(glyphs,bilinear,i.uv+d*vec2f(.9,-.8),0.).r
             + textureSampleLevel(glyphs,bilinear,i.uv+d*vec2f(-.9,-.8),0.).r
             + textureSampleLevel(glyphs,bilinear,i.uv+d*vec2f(0.,-1.3),0.).r
             + textureSampleLevel(glyphs,bilinear,i.uv+d*vec2f(0.,.9),0.).r;
    let alpha = coverage + (1.-coverage)*min(.76,edge*.31);
    return vec4f(i.color.rgb*(coverage/max(.001,alpha)),i.color.a*alpha);
}
