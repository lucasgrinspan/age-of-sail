@group(1) @binding(0) var scene: texture_2d<f32>;
@group(1) @binding(1) var glare: texture_2d<f32>;

fn film(x: vec3f) -> vec3f {
    // Luminance and per-channel shoulders are blended to preserve saturated
    // colour in the midtones while pulling the brightest highlights to white.
    let a = x * (x*2.51+.03);
    let b = x * (x*2.43+.59)+.14;
    let f = a/b;
    let l = luma(x);
    let channel = x*((l*2.51+.03)/(l*(l*2.43+.59)+.14));
    return mix(f, channel, .36*(1.-smoothstep(.5,2.,l)));
}

@fragment fn bloom_down(input: Full) -> @location(0) vec4f {
    let size = 1./vec2f(textureDimensions(scene));
    var sum = vec3f(0.);
    for (var i=0; i<4; i++) {
        let offset = vec2f(f32(i%2)*2.-1.,f32(i/2)*2.-1.)*size;
        let col = textureSampleLevel(scene,edge,input.uv+offset,0.).rgb;
        sum += min(col,vec3f(8.))*smoothstep(.59,2.9,luma(col));
    }
    return vec4f(sum*.25,1.);
}

fn blur(uv: vec2f, scale: vec2f) -> vec3f {
    return textureSampleLevel(glare,edge,uv,0.).rgb*.227027
        + .316216*(textureSampleLevel(glare,edge,uv+scale*1.384615,0.).rgb
                 + textureSampleLevel(glare,edge,uv-scale*1.384615,0.).rgb)
        + .07027*(textureSampleLevel(glare,edge,uv+scale*3.230769,0.).rgb
                 + textureSampleLevel(glare,edge,uv-scale*3.230769,0.).rgb);
}

@fragment fn bloom_x(input: Full) -> @location(0) vec4f {
    return vec4f(blur(input.uv,vec2f(1.8,0.)/vec2f(textureDimensions(glare))),1.);
}
@fragment fn bloom_y(input: Full) -> @location(0) vec4f {
    return vec4f(blur(input.uv,vec2f(0.,1.8)/vec2f(textureDimensions(glare))),1.);
}

@fragment fn composite(input: Full) -> @location(0) vec4f {
    let pixel = max(1.,g.modes.z);
    let uv = (floor(input.uv * g.lens.xy/pixel)+.5)*pixel / g.lens.xy;
    var rgb = textureSampleLevel(scene,edge,uv,0.).rgb;
    let span = select(.73,pixel*.27,pixel>1.)/g.lens.xy;
    let off=span*vec2f(-1.,1.);
    let avg=(textureSampleLevel(scene,edge,uv+span,0.).rgb+textureSampleLevel(scene,edge,uv-span,0.).rgb
             +textureSampleLevel(scene,edge,uv+off,0.).rgb+textureSampleLevel(scene,edge,uv-off,0.).rgb)*.25;
    if pixel>1. {rgb=mix(rgb,avg,.70);}
    else if g.temporal.w>.5 {rgb+=clamp((rgb-avg)*.186,-.33*rgb,.33*rgb);}
    let bloom = textureSampleLevel(glare,edge,uv,0.).rgb;
    let r = uv-.5;
    let lens = 1.-.63*dot(r,r);
    rgb = film(max(vec3f(0.),(rgb+.12*bloom)*lens*g.air.x));
    rgb = mix(vec3f(luma(rgb)),rgb,1.079);
    let grain = hash(floor(input.position.xy / pixel));
    if pixel > 1. {
        let srgb = sqrt(saturate(rgb));
        let q = floor(srgb*31. + grain)/31.;
        rgb = q*q;
    } else {
        rgb += (grain-.5)*.004;
    }
    return vec4f(saturate(rgb),1.);
}
