// Keep the storage layout consistent with the host's padded f32 vectors.
@group(0) @binding(0) var<storage, read> lhs: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> rhs: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> output_data: array<vec4<f32>>;

@compute @workgroup_size(64)
fn vector_add(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i < arrayLength(&output_data) {
        output_data[i] = vec4<f32>(lhs[i].xyz + rhs[i].xyz, 0.0);
    }
}
