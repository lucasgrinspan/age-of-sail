// Real data packed as two complex transforms. N is supplied by pressure.rs.
const MASK = N - 1u;
const THREADS = N / 4u;
const CONJUGATE = vec4f(1.,-1.,1.,-1.);
const TAU = 6.283185307179586;
const NORMALIZE = 1.0 / f32(N);

struct Step {
    shift: vec2f, // metres in the current frame
    dt: f32,
    width: f32,
    reset: f32,
}

@group(0) @binding(0) var<uniform> step: Step;
@group(0) @binding(1) var<storage,read> input: array<vec4f>;
@group(0) @binding(2) var<storage,read_write> result: array<vec4f>;
@group(0) @binding(3) var footprint: texture_2d<f32>;
@group(0) @binding(4) var linear: sampler;
@group(0) @binding(5) var surface: texture_storage_2d<rgba16float,write>;
var<workgroup> row: array<vec4f,N>;

fn times_i(z: vec2f) -> vec2f {
    return vec2f(-z.y,z.x);
}

fn rotate(z: vec2f, unit: vec2f) -> vec2f {
    return z * unit.x + times_i(z) * unit.y;
}

fn reverse(index: u32) -> u32 {
    return reverseBits(index) >> countLeadingZeros(MASK);
}

fn multiply(u: vec4f, v: vec2f) -> vec4f {
    return u*v.x + vec4f(-u.y,u.x,-u.w,u.z)*v.y;
}

// Two consecutive stages of the bit-reversed FFT. One invocation owns
// all four values, so it needs only one barrier and a single twiddle pair.
fn radix4(id: u32, sign: f32, stride: u32) {
    workgroupBarrier();
    let lane = id & (stride - 1u);
    let a = 4u*id - 3u*lane;
    let b = a + stride;
    let c = b + stride;
    let d = c + stride;
    let angle = sign * (0.25 * TAU) * f32(lane) / f32(stride);
    let w = vec2f(cos(angle),sin(angle));
    let w2 = rotate(w,w);
    let v0 = row[a];
    let v1 = multiply(row[b],w2);
    let v2 = row[c];
    let v3 = multiply(row[d],w2);
    let m = multiply(v2 + v3, w);
    let p = multiply(v2 - v3, sign * times_i(w));
    row[a] = v0 + v1 + m;
    row[b] = v0 - v1 + p;
    row[c] = v0 + v1 - m;
    row[d] = v0 - v1 - p;
}

// 1024 = 4^5. Explicit strides let the compiler precompute the indices.
fn fft(id: u32, sign: f32) {
    radix4(id,sign,1u);
    radix4(id,sign,4u);
    radix4(id,sign,16u);
    radix4(id,sign,64u);
    radix4(id,sign,256u);
    workgroupBarrier();
}

// Intermediate rows use 2x8 tiles. A column read then gathers eight
// values before moving to the next tile, avoiding 16 KiB strides.
fn tile(x: u32, z: u32) -> u32 {
    return (z & ~7u)*N + (x & ~1u)*8u + (z & 7u)*2u + (x & 1u);
}

fn edge(uv: vec2f) -> f32 {
    let d = abs(uv - 0.5);
    return 0.5 - max(d.x,d.y);
}

fn head(uv: vec2f) -> f32 {
    // Fade pressure sources before they enter the absorbing layer.
    return textureSampleLevel(footprint,linear,uv,0.).x * smoothstep(0.025,0.12,edge(uv));
}

@compute @workgroup_size(THREADS)
fn pressure_rows(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) id: u32) {
    let z = group.x;
    for (var x = id; x < N; x += THREADS) {
        // Discard old pressure too. Packing a residual with the new head
        // would leak roundoff from the previous scenario into a clean reset.
        let last = select(input[z*N+x],vec4f(0.),step.reset > 0.5);
        let uv = (vec2f(f32(x),f32(z)) + 0.5) * NORMALIZE;
        row[reverse(x)] = vec4f(last.xyz,head(uv));
    }
    fft(id,-1.);
    for (var x = id; x < N; x += THREADS) {
        result[tile(x,z)] = row[x] * NORMALIZE;
    }
}

fn evolve(k: vec2f, pos: vec4f, neg: vec4f) -> vec4f {
    // The half-cell Nyquist modes have no conjugate partner when the
    // moving origin is translated by a non-integer number of wave samples.
    let m = length(k);
    if (m == 0. || m >= 0.5*TAU*f32(N)/step.width) { return vec4f(0.); }
    // Each transformed channel packs two real fields as A + i B.
    // Conjugating the negative partner gives A - i B. Recover all four
    // spectra here, keeping a single shared-memory plane per FFT row.
    let even = 0.5 * (pos + neg);
    let odd = 0.5 * (pos - neg);
    // f_new(r) = f_old(r + delta). Translation is exact in the represented
    // modes, so fractional cell moves do not introduce artificial viscosity.
    let phase = dot(k, step.shift);
    let unit = vec2f(cos(phase),sin(phase));
    // Suppress the highest radial band before subpixel hull motion can
    // alias into a second set of short, backward-travelling ripples.
    let cutoff = 1. - smoothstep(0.77,1.,m * step.width * (2.*NORMALIZE/TAU));
    let p1 = -times_i(odd.zw) * cutoff;
    var h = -p1;
    var v = vec2f(0.);
    if (step.reset < 0.5) {
        let p0 = rotate(even.zw,unit) * cutoff;
        let delta = p1 - p0;
        let dt = step.dt;
        let w2 = 9.81*m;
        let x2 = w2*dt*dt;
        // Linear pressure over the step, integrated against the oscillator's
        // Green function. Evaluate (cos(x)-1)/x² and sinc(x)-1 without loss
        // of significance in long waves or at very high frame rates.
        var c = -0.5 + x2*(1./24. + x2*(-1./720. + x2*(1./40320. - x2/3628800.)));
        var s = x2*(-1./6. + x2*(1./120. + x2*(-1./5040. + x2*(1./362880. - x2/39916800.))));
        if (x2 > 1.5) {
            let a = sqrt(x2);
            c = (cos(a) - 1.) / x2;
            s = sin(a)/a - 1.;
        }
        // Symmetric half-steps of velocity damping. Static pressure tends
        // to hydrostatic equilibrium regardless of the dissipation rate.
        let decay = exp(-dt * (0.024 + m * (0.008 + 0.006*m)));
        let h0 = rotate(even.xy,unit);
        let v0 = rotate(-times_i(odd.xy),unit) * decay;
        h = h0 + x2*c*(h0+p0) + dt*(1.+s)*v0 + s*delta;
        v = (v0 + x2*c*v0 + w2*dt*(c*delta - (1.+s)*(h0+p0))) * decay;
    }
    return vec4f(h,v);
}

// Pack elevation and upward velocity into one transform, and the two
// surface slopes into another by spectral differentiation.
fn packed(k: vec2f, hv: vec4f) -> vec4f {
    let h = hv.xy;
    let v = hv.zw;
    return vec4f(h + times_i(v), k.x * times_i(h) - k.y * h);
}

@compute @workgroup_size(THREADS)
fn gravity_waves(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) id: u32) {
    // Pair each +kx column with its -kx mirror. Transform them in turn,
    // retaining four coefficients per invocation while reusing the same
    // shared row. Each workgroup owns its two columns throughout.
    let x = group.x;
    let mirror = (N-x) & MASK;
    var pos: array<vec4f,4>;
    var neg: array<vec4f,4>;

    for (var z = id; z < N; z += THREADS) {
        row[reverse(z)] = result[tile(x,z)];
    }
    fft(id,-1.);
    for (var z = id; z < N; z += THREADS) {
        pos[z / THREADS] = row[z] * NORMALIZE;
    }
    workgroupBarrier();

    for (var z = id; z < N; z += THREADS) {
        row[reverse(z)] = result[tile(mirror,z)];
    }
    fft(id,-1.);
    for (var z = id; z < N; z += THREADS) {
        let i = z / THREADS;
        let partner = row[(N-z)&MASK] * NORMALIZE * CONJUGATE;
        let j = i32((z + N/2u) & MASK) - i32(N/2u);
        let k = vec2f(f32(x),f32(j)) * (TAU / step.width);
        let hv = evolve(k,pos[i],partner);
        pos[i] = packed(k,hv);
        neg[i] = packed(-k,hv*CONJUGATE);
    }
    storageBarrier();
    workgroupBarrier();

    for (var z = id; z < N; z += THREADS) {
        row[reverse(z)] = pos[z / THREADS];
    }
    fft(id,1.);
    for (var z = id; z < N; z += THREADS) {
        result[tile(x,z)] = row[z];
    }
    workgroupBarrier();

    // At kx = 0 the two columns coincide. The Nyquist column kx = N/2
    // is removed during the final row transform.
    for (var z = id; z < N; z += THREADS) {
        row[reverse((N-z)&MASK)] = neg[z / THREADS];
    }
    fft(id,1.);
    for (var z = id; z < N; z += THREADS) {
        if (x > 0u) { result[tile(mirror,z)] = row[z]; }
    }
}

@compute @workgroup_size(THREADS)
fn pressure_surface(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) id: u32) {
    let z = group.x;
    for (var x = id; x < N; x += THREADS) {
        row[reverse(x)] = select(input[tile(x,z)],vec4f(0.),x == N/2u);
    }
    fft(id,1.);
    for (var x = id; x < N; x += THREADS) {
        let uv = (vec2f(f32(x),f32(z)) + 0.5) * NORMALIZE;
        // Sponge wave energy out gradually, then zero the rim. A moving
        // patch also discards any incoming strip outside the previous grid.
        let d = edge(uv);
        let fringe = 1. - smoothstep(0.,0.14,d);
        let incoming = edge(uv + step.shift/step.width);
        let absorb = exp(-18.*step.dt*fringe*fringe) * smoothstep(0.003,0.014,min(d,incoming));
        let field = row[x] * absorb;
        result[z*N+x] = vec4f(field.xy,head(uv),0.);
        textureStore(surface,vec2u(x,z),field);
    }
}
