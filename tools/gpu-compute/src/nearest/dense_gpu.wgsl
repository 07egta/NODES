// Finite rectangular voxel-centre distance transform.
// Three complete-axis sweeps; do not split an axis into independent tiles.
struct Params {
    dims: vec4<u32>,
    weights: vec4<f32>,
}
@group(0) @binding(0) var<storage, read> source: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> destination: array<vec4<f32>>;
@group(0) @binding(2) var<uniform> params: Params;

const FAR: f32 = 1e30;

fn sweep(i: u32, axis_len: u32, stride: u32, weight: f32) {
    if (i >= params.dims.w) {
        return;
    }
    let coordinate = (i / stride) % axis_len;
    let base = i - coordinate * stride;
    var best = FAR;
    for (var q = 0u; q < axis_len; q += 1u) {
        let delta = f32(coordinate) - f32(q);
        best = min(best, source[base + q * stride].x + weight * delta * delta);
    }
    destination[i] = vec4<f32>(best, 0.0, 0.0, 0.0);
}

@compute @workgroup_size(64)
fn along_x(@builtin(global_invocation_id) id: vec3<u32>) {
    sweep(id.x, params.dims.x, 1u, params.weights.x);
}
@compute @workgroup_size(64)
fn along_y(@builtin(global_invocation_id) id: vec3<u32>) {
    sweep(id.x, params.dims.y, params.dims.x, params.weights.y);
}
@compute @workgroup_size(64)
fn along_z(@builtin(global_invocation_id) id: vec3<u32>) {
    sweep(id.x, params.dims.z, params.dims.x * params.dims.y, params.weights.z);
}
