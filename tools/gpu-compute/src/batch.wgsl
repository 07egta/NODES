// Approximate, local-coordinate preview only. No exact CAD decisions.
struct Params {
    count: u32,
    operation: u32,
    padding: vec2<u32>,
    row0: vec4<f32>,
    row1: vec4<f32>,
    row2: vec4<f32>,
}
@group(0) @binding(0) var<storage, read> lhs: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> rhs: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> output_data: array<vec4<f32>>;
@group(0) @binding(3) var<uniform> params: Params;

@compute @workgroup_size(64)
fn batch(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= params.count {
        return;
    }
    let a = lhs[i];
    let b = rhs[i];
    var result = vec3<f32>(0.0);
    switch params.operation {
        case 0u: { result = a.xyz + b.xyz; }
        case 1u: {
            let p = vec4<f32>(a.xyz, 1.0);
            result = vec3<f32>(dot(params.row0, p), dot(params.row1, p), dot(params.row2, p));
        }
        case 2u: { result.x = length(a.xyz - b.xyz); }
        case 3u: {
            let n = cross(a.xyz, b.xyz);
            let norm = length(n);
            if norm > 0.0 { result = n / norm; }
        }
        case 4u: { result.x = length(a.xyz - b.xyz) - b.w; }
        default: {}
    }
    output_data[i] = vec4<f32>(result, 0.0);
}
