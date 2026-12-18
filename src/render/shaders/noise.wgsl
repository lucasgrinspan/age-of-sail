// Bake seamless 2D weather/foam noise and a tileable cloud erosion volume once.
// Integer modulo on the lattice lets all octaves meet exactly at texture seams.
@group(0) @binding(0) var field: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(1) var volume: texture_storage_3d<rgba8unorm, write>;

fn random3(cell: vec3i, n: i32) -> vec3f {
    var q = vec3u((cell + n) % vec3i(n));
    q = q*1664525u + 1013904223u;
    q.x += q.y*q.z;
    q.y += q.z*q.x;
    q.z += q.x*q.y;
    q ^= q >> vec3u(16u);
    q.x += q.y*q.z;
    q.y += q.z*q.x;
    q.z += q.x*q.y;
    return vec3f(q) * (1.0/4294967296.0);
}

fn value3(p: vec3f, n: i32) -> f32 {
    let pos = p*f32(n);
    let cell = vec3i(floor(pos));
    let u = smoothstep(vec3f(0.), vec3f(1.), fract(pos));
    let a = mix(random3(cell, n).x, random3(cell+vec3i(1,0,0), n).x, u.x);
    let b = mix(random3(cell+vec3i(0,1,0), n).x, random3(cell+vec3i(1,1,0), n).x, u.x);
    let c = mix(random3(cell+vec3i(0,0,1), n).x, random3(cell+vec3i(1,0,1), n).x, u.x);
    let d = mix(random3(cell+vec3i(0,1,1), n).x, random3(cell+vec3i(1,1,1), n).x, u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}

fn worley(p: vec3f, n: i32) -> f32 {
    let q = p*f32(n);
    let cell = vec3i(q);
    let f = fract(q);
    var d = 1.;
    for (var z = -1; z <= 1; z++) {
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let offset = vec3i(x,y,z);
                let diff = vec3f(offset)+random3(cell+offset, n)-f;
                d = min(d, dot(diff,diff));
            }
        }
    }
    return 1. - sqrt(d);
}

fn gradient(p: vec2f, n: i32) -> f32 {
    let q = p*f32(n);
    let cell = vec3i(vec2i(floor(q)), 1);
    let f = fract(q);
    let w = f*f*f*(f*(f*6.-15.)+10.);
    let v00 = dot(f, random3(cell,n).xy*2.-1.);
    let v10 = dot(f-vec2f(1.,0.), random3(cell + vec3i(1,0,0),n).xy*2.-1.);
    let v01 = dot(f-vec2f(0.,1.), random3(cell + vec3i(0,1,0),n).xy*2.-1.);
    let v11 = dot(f-vec2f(1.,1.), random3(cell + vec3i(1,1,0),n).xy*2.-1.);
    return mix(mix(v00,v10,w.x), mix(v01,v11,w.x), w.y);
}

fn fractal(p: vec2f, n: i32) -> f32 {
    var sum = 0.;
    var amplitude = .765;
    var frequency = n;
    for (var j = 0; j < 6; j++) {
        sum += gradient(p, frequency)*amplitude;
        amplitude *= .534;
        frequency *= 2;
    }
    return .5 + sum;
}

fn bubbles(p: vec2f) -> vec2f {
    let q = p*32.;
    let f = fract(q);
    let cell = vec2i(floor(q));
    var d = vec2f(4.);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let offset = vec2i(x,y);
            let diff = vec2f(offset)+random3(vec3i(cell+offset,3),32).xy-f;
            let v = dot(diff,diff);
            d = vec2f(min(d.x,v),min(d.y,max(d.x,v)));
        }
    }
    return sqrt(d);
}

@compute @workgroup_size(8,8)
fn bake_field(@builtin(global_invocation_id) id: vec3u) {
    let uv = (vec2f(id.xy) + .5)/vec2f(textureDimensions(field));
    let r = fractal(uv, 5);
    let g = fractal(uv.yx, 13);
    let b = bubbles(uv + vec2f(r,g)*.026);
    textureStore(field, id.xy, vec4f(r,g,(b.y-b.x)*1.6,b.x));
}

@compute @workgroup_size(4,4,4)
fn bake_volume(@builtin(global_invocation_id) id: vec3u) {
    let uv = (vec3f(id) + .5)/vec3f(textureDimensions(volume));
    let f = value3(uv, 4)*.615 + value3(uv,8)*.27 + value3(uv,16)*.115;
    let n = vec4f(f, worley(uv,6), worley(uv,13), worley(uv,29));
    textureStore(volume,id,n);
}
