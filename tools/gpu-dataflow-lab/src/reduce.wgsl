// Workgroup sum, including partial final workgroup. Host recursively
// dispatches this kernel until one value remains; approximate preview only.
@group(0) @binding(0) var<storage, read> values: array<f32>;
@group(0) @binding(1) var<storage, read_write> sums: array<f32>;
var<workgroup> scratch: array<f32, 64>;

@compute @workgroup_size(64)
fn main(
    @builtin(global_invocation_id) id: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
    @builtin(workgroup_id) group: vec3<u32>,
) {
    var value = 0.0;
    if (id.x < arrayLength(&values)) {
        value = values[id.x];
    }
    scratch[lane] = value;
    workgroupBarrier();
    for (var stride = 32u; stride > 0u; stride = stride / 2u) {
        if (lane < stride) {
            scratch[lane] = scratch[lane] + scratch[lane + stride];
        }
        workgroupBarrier();
    }
    if (lane == 0u) {
        sums[group.x] = scratch[0];
    }
}
