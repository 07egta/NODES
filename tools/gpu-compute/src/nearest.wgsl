// Model-unit distance and first nearest seed index. Voxel samples only:
// no exact CAD Voronoi geometry. One thread per query, bounded host-side work.
struct Params {
    counts: vec4<u32>,
    pad0: vec4<u32>,
    pad1: vec4<u32>,
    pad2: vec4<u32>,
}
@group(0) @binding(0) var<storage, read> queries: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> seeds: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> result_data: array<vec4<f32>>;
@group(0) @binding(3) var<uniform> params: Params;

@compute @workgroup_size(64)
fn nearest(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= params.counts.x {
        return;
    }
    let p = queries[i].xyz;
    let initial = p - seeds[0].xyz;
    var best = dot(initial, initial);
    var label = 0u;
    for (var s = 1u; s < params.counts.y; s += 1u) {
        let delta = p - seeds[s].xyz;
        let squared = dot(delta, delta);
        if squared < best {
            best = squared;
            label = s;
        }
    }
    result_data[i] = vec4<f32>(sqrt(best), f32(label), 0.0, 0.0);
}
