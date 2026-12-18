// Four 256² inverse transforms. Each workgroup completes one whole row in
// shared memory. Four complex channels pack eight real fields. Horizontal
// displacement, spectral slopes and all entries of the symmetric horizontal
// deformation gradient come from the same elevation coefficient.
const TAU = 6.283185307179586;
const N = 256u;
const MASK = 255u;
const N2 = 65536u;

struct Band {
    // metres, front blend, horizontal orbit scale, mean-volume correction
    wave: vec4f,
    // wrapped (current displacement - origin), history backtrace in texels
    flow: vec4f,
}

struct State {
    band: array<Band, 4>,
    // local time, dt, preserve history, whitecap exposure
    clock: vec4f,
    // wind unit XZ, gale intensity, fractionally translated band mask
    weather: vec4f,
    // strain before limiting horizontal displacement, relative to actual
    break_gain: vec4f,
}

struct Packed {
    // In the spatial domain: Dx, h, Dz, dDx/dx
    a: vec4f,
    // In the spatial domain: dh/dx, dh/dz, dDx/dz, dDz/dz
    b: vec4f,
}

@group(0) @binding(0) var<uniform> state: State;
@group(0) @binding(1) var<storage, read> coefficients: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> intermediate: array<Packed>;
@group(0) @binding(3) var<storage, read> history: array<vec2f>;
@group(0) @binding(4) var<storage, read_write> foam: array<vec2f>;
@group(0) @binding(5) var displacement: texture_storage_2d_array<rgba16float, write>;
@group(0) @binding(6) var surface: texture_storage_2d_array<rgba16float, write>;

var<workgroup> row: array<Packed, 256>;

fn multiply(c: vec2f, d: vec2f) -> vec2f {
    return c.x * d + c.y * vec2f(-d.y, d.x);
}

fn multiply_both(v: vec4f, w: vec2f) -> vec4f {
    return w.x * v + w.y * vec4f(-v.y, v.x, -v.w, v.z);
}

fn coefficient(x: u32, z: u32, band: u32) -> Packed {
    let p = state.band[band];
    if ((x | z) == 0u) {
        return Packed(vec4f(0.0, p.wave.w, 0.0, 0.0), vec4f(0.0));
    }
    let pos = coefficients[band * N2 + z * N + x];
    let neg = coefficients[band * N2 + ((N - z) & MASK) * N + ((N - x) & MASK)];
    if (all((abs(pos) + abs(neg)) == vec4f(0.0))) {
        return Packed(vec4f(0.0), vec4f(0.0));
    }
    let ij = vec2f(vec2i((vec2u(x, z) + 128u) & vec2u(MASK)) - 128);
    let kxz = ij * (TAU / p.wave.x);
    let k = length(kxz);
    let w = sqrt((9.81 + 0.000073 * k * k) * k);
    let phase = -w * state.clock.x;
    let rot = vec2f(cos(phase), sin(phase));
    let a = multiply(mix(pos.xy, pos.zw, p.wave.y), rot);
    let b = multiply(mix(neg.xy, neg.zw, p.wave.y), rot);
    // Shift by half a texel here. Texture readers can use local XZ / length
    // directly for *all* mip levels including the filtered distant ocean.
    let shift = TAU * dot(ij, vec2f(0.5 / 256.0) - p.flow.xy);
    let h = multiply(a + b * vec2f(1.0, -1.0), vec2f(cos(shift), sin(shift)));
    let ih = vec2f(-h.y, h.x);
    let orbit = kxz * (p.wave.z / k);
    return Packed(
        vec4f(ih * (1.0 + orbit.x), ih * (orbit.y - kxz.x * orbit.x)),
        vec4f(ih * kxz.x - h * kxz.y, -kxz.y * (h * orbit.x + ih * orbit.y))
    );
}

// Each thread owns both outputs of one butterfly. Inputs are bit reversed,
// output is in natural order. The unnormalized convention is shared with CPU.
fn inverse(id: u32) {
    for (var stride = 1u; stride < N; stride *= 2u) {
        let lane = id & (stride - 1u);
        let even = 2u * id - lane;
        let odd = even + stride;
        let angle = (0.5 * TAU) * f32(lane) / f32(stride);
        let w = vec2f(cos(angle), sin(angle));
        workgroupBarrier();
        let a = row[even];
        let b = row[odd];
        let c = multiply_both(b.a, w);
        let d = multiply_both(b.b, w);
        row[even] = Packed(a.a + c, a.b + d);
        row[odd] = Packed(a.a - c, a.b - d);
    }
    workgroupBarrier();
}

@compute @workgroup_size(128)
fn horizontal(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) id: u32) {
    let j = id + 128u;
    row[reverseBits(id) >> 24u] = coefficient(id, group.x, group.y);
    row[reverseBits(j) >> 24u] = coefficient(j, group.x, group.y);
    inverse(id);
    let offset = group.y * N2 + group.x;
    intermediate[offset + id * N] = row[id];
    intermediate[offset + j * N] = row[j];
}

fn read_history(p: vec2i, band: u32) -> vec2f {
    let q = vec2u(p) & vec2u(MASK);
    return history[band * N2 + q.y * N + q.x];
}

fn cubic(a: vec2f, b: vec2f, c: vec2f, d: vec2f, t: f32) -> vec2f {
    let p = 2.*a - 5.*b + 4.*c - d;
    let q = d - a + 3.*(b - c);
    return b + 0.5*t*((c-a) + t*(p+t*q));
}

fn trace_row(p: vec2i, band: u32, t: f32) -> vec2f {
    return cubic(read_history(p-vec2i(1,0),band), read_history(p,band),
                 read_history(p+vec2i(1,0),band), read_history(p+vec2i(2,0),band), t);
}

// Backtrace the integrated current, residual wind, local slip and change
// in origin. Carry coverage and the previous compression together so fast
// crests leave foam in their wake.
fn backtrace(cell: vec2u, band: u32, slip: vec2f) -> vec2f {
    let p = vec2f(cell) - state.band[band].flow.zw - slip * state.clock.y;
    let base = vec2i(floor(p));
    let f = fract(p);
    // A fractional rebase can smooth a sharp peak of the old compression.
    // Preserve it with a cubic stencil to avoid detecting a spurious new
    // breaker at every crest. Ordinary advection needs just four reads.
    if ((u32(state.weather.w) & (1u << band)) != 0u) {
        let trace = cubic(trace_row(base-vec2i(0,1),band,f.x), trace_row(base,band,f.x),
                          trace_row(base+vec2i(0,1),band,f.x),
                          trace_row(base+vec2i(0,2),band,f.x), f.y);
        return vec2f(saturate(trace.x),trace.y);
    }
    let a = read_history(base, band);
    let b = read_history(base + vec2i(1, 0), band);
    let c = read_history(base + vec2i(0, 1), band);
    let d = read_history(base + vec2i(1, 1), band);
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

fn publish(cell: vec2u, band: u32, fields: Packed) {
    let xx = 1.0 + fields.a.w;
    let xz = fields.b.z;
    let zz = 1.0 + fields.b.w;
    let jacobian = xx * zz - xz * xz;
    // Inverse-transpose of the horizontal deformation. Bounded at folds.
    let slope = (fields.b.xy * vec2f(zz, xx) - xz * fields.b.yx) / max(0.25, jacobian);
    let compression = 1.0 - jacobian;
    let gale = state.weather.z;
    let intensity = state.clock.w;
    let dt = state.clock.y;
    // The wind pushes bubbles over the face and along the least-compressed
    // direction. Project the horizontal deformation onto the wind to get
    // a shear term. Slip is in grid cells per second for each wavelength band.
    let wind = state.weather.xy;
    let crosswind = vec2f(-wind.y, wind.x);
    let tangent = dot(fields.b.xy, crosswind);
    let shear_dir = vec2f(xx*wind.x + xz*wind.y, xz*wind.x + zz*wind.y);
    let slip = (wind * (0.58 + 0.50 * compression) - 2.75 * tangent * crosswind
          + 0.72 * (wind - shear_dir)) * vec4f(0.21,0.45,0.87,1.48)[band];
    let old = state.clock.z * backtrace(cell, band, slip);
    // Both convergence and the smaller principal stretch detect breaking.
    // Prefer the steepening, forward face over the expanding back of a crest.
    let rate = (compression - old.y) / max(0.001, dt);
    let rising = smoothstep(-0.16, 0.24, rate * vec4f(1.24, 0.58, 0.24, 0.10)[band]);
    let streak = 1.0 - 0.5 * (xx + zz - length(vec2f(xx - zz,2.0*xz)));
    let threshold = vec4f(0.252, 0.236, 0.271, 0.310)[band]
        - vec4f(0.073, 0.090, 0.148, 0.14)[band] * (intensity - 0.8);
    // Excess strain that would have overturned a large crest still makes
    // foam. Use the actual map for normals, coverage transport and dilution.
    let gain = state.break_gain[band];
    var pressure = compression;
    if (gain > 1.) {
        let attempted = 1. + gain * vec2f(fields.a.w, fields.b.w);
        pressure = 1. - (attempted.x * attempted.y - gain * gain * xz * xz);
    }
    let stress = mix(pressure, gain * streak, 0.40) - 0.20 * dot(fields.b.xy, wind);
    let strength = vec4f(1.0, 1.0, 0.56, 0.10)[band] * smoothstep(0.0, 0.65, intensity);
    let breaking = strength * smoothstep(threshold, threshold + 0.149, stress) * (0.26 + 0.74 * rising);
    // As a compressed patch opens out, dilute bubbles by the change in
    // material area. The exponent interpolates between a free surface film
    // and entrained foam supplied by the near-surface water column.
    let life = vec4f(3.65, 1.49, 0.61, 0.22)[band] * (1.0 + 0.28 * gale);
    let dilution = pow(clamp((1.0 - old.y)/max(0.22, jacobian), 0.42, 1.0), 0.44);
    let persistent = max(breaking, old.x * dilution * exp(-dt/life));
    foam[band * N2 + cell.y * N + cell.x] = vec2f(persistent, compression);
    textureStore(displacement, cell, band, vec4f(fields.a.xyz, breaking));
    textureStore(surface, cell, band, vec4f(slope, persistent, compression));
}

@compute @workgroup_size(128)
fn vertical(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) id: u32) {
    let j = id + 128u;
    let offset = group.y * N2 + group.x * N;
    row[reverseBits(id) >> 24u] = intermediate[offset + id];
    row[reverseBits(j) >> 24u] = intermediate[offset + j];
    inverse(id);
    publish(vec2u(group.x, id), group.y, row[id]);
    publish(vec2u(group.x, j), group.y, row[j]);
}
