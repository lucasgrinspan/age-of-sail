// Average foam *coverage* before filtering instead of thresholding a distant,
// nearly flat filtered wave. Preserve first moments of displacement and slope.
@group(0) @binding(0) var input_d: texture_2d_array<f32>;
@group(0) @binding(1) var input_s: texture_2d_array<f32>;
@group(0) @binding(2) var linear_filter: sampler;
@group(0) @binding(3) var output_d: texture_storage_2d_array<rgba16float, write>;
@group(0) @binding(4) var output_s: texture_storage_2d_array<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn reduce(@builtin(global_invocation_id) p: vec3u) {
    let size = textureDimensions(output_d);
    if (any(p.xy >= size)) {
        return;
    }
    let uv = (vec2f(p.xy) + 0.5) / vec2f(size);
    let d = textureSampleLevel(input_d, linear_filter, uv, p.z, 0.0);
    let s = textureSampleLevel(input_s, linear_filter, uv, p.z, 0.0);
    textureStore(output_d, p.xy, p.z, d);
    textureStore(output_s, p.xy, p.z, s);
}
