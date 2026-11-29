// Four independent scalar outputs. The original point port aliases input.
@group(0) @binding(0) var<storage, read> points: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> xs: array<f32>;
@group(0) @binding(2) var<storage, read_write> ys: array<f32>;
@group(0) @binding(3) var<storage, read_write> zs: array<f32>;
@group(0) @binding(4) var<storage, read_write> lengths: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= arrayLength(&points)) { return; }
    let p = points[i].xyz;
    xs[i] = p.x;
    ys[i] = p.y;
    zs[i] = p.z;
    lengths[i] = length(p);
}
