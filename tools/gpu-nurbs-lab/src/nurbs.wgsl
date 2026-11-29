// Independent preview-only de Boor evaluator. No exact topology decisions.
// Storage vec4 stride is 16 bytes; points are homogeneous and locally rebased.
struct Config {
    degree: u32,
    count: u32,
    sample_count: u32,
    padding: u32,
}
@group(0) @binding(0) var<storage, read> controls: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> knots: array<f32>;
@group(0) @binding(2) var<storage, read> parameters: array<f32>;
@group(0) @binding(3) var<storage, read_write> points: array<vec4<f32>>;
@group(0) @binding(4) var<uniform> config: Config;

@compute @workgroup_size(64)
fn evaluate(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.x;
    if index >= config.sample_count { return; }
    let p = config.degree;
    let n = config.count;
    let t = parameters[index];
    var s = n - 1u;
    if t < knots[n] {
        var lo = p;
        var hi = n;
        loop {
            if hi - lo <= 1u { break; }
            let middle = lo + (hi - lo) / 2u;
            if knots[middle] <= t { lo = middle; }
            else { hi = middle; }
        }
        s = lo;
    }
    var d: array<vec4<f32>, 13>;
    for (var j = 0u; j <= p; j += 1u) {
        d[j] = controls[s - p + j];
    }
    for (var r = 1u; r <= p; r += 1u) {
        for (var j = p; j >= r; j -= 1u) {
            let i = s - p + j;
            let den = knots[i + p - r + 1u] - knots[i];
            var alpha = 0.0;
            if den > 0.0 { alpha = (t - knots[i]) / den; }
            d[j] = (1.0 - alpha) * d[j - 1u] + alpha * d[j];
        }
    }
    let h = d[p];
    if h.w > 0.0 {
        points[index] = vec4<f32>(h.xyz / h.w, h.w);
    } else {
        points[index] = vec4<f32>(0.0);
    }
}
