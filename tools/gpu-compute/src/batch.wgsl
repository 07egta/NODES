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

// Negative inside. TPMS level functions are dimensionless, not metric SDFs.
fn primitive_value(kind: u32, p: vec3<f32>, s: f32) -> f32 {
    switch kind {
        case 0u: { return length(p) - s; }
        case 1u: {
            let q = abs(p) - vec3<f32>(s);
            return length(max(q, vec3<f32>(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0);
        }
        case 2u: { return length(vec2<f32>(length(p.xy) - s, p.z)) - 0.3 * s; }
        default: {
            let q = vec2<f32>(length(p.xy) - s, abs(p.z) - s);
            return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0);
        }
    }
}

fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    if k == 0.0 { return min(a, b); }
    let h = max(k - abs(a - b), 0.0) / k;
    return min(a, b) - h * h * (0.25 * k);
}

fn combine_field(kind: u32, a: f32, b: f32, k: f32) -> f32 {
    switch kind {
        case 0u: { return min(a, b); }
        case 1u: { return max(a, b); }
        case 2u: { return max(a, -b); }
        case 3u: { return smooth_min(a, b, k); }
        case 4u: { return -smooth_min(-a, -b, k); }
        default: { return -smooth_min(-a, b, k); }
    }
}

fn tpms_level(kind: u32, p: vec3<f32>, cell: f32) -> f32 {
    let q = p * (6.283185307179586 / cell);
    let s = sin(q);
    let c = cos(q);
    switch kind {
        case 0u: { return dot(s, c.yzx) / 1.5; }
        case 1u: { return (c.x + c.y + c.z) / 3.0; }
        case 2u: {
            return (s.x*s.y*s.z + s.x*c.y*c.z + c.x*s.y*c.z + c.x*c.y*s.z) / 1.5;
        }
        case 3u: { return (3.0*(c.x+c.y+c.z) + 4.0*c.x*c.y*c.z) / 13.0; }
        default: {
            let twice = cos(2.0*q);
            return (2.0*dot(c, c.yzx) - (twice.x+twice.y+twice.z)) / 3.0;
        }
    }
}

fn strut_distance(kind: u32, p: vec3<f32>, cell: f32) -> f32 {
    let r = p / cell;
    let q = abs(r - floor(r + vec3<f32>(0.5))) * cell;
    if kind == 0u {
        return min(length(q.xy), min(length(q.yz), length(q.zx)));
    }
    // Nearest of the eight centre-to-corner segments lies in q's octant.
    // Projection onto that diagonal is always in the segment.
    let mean = (q.x + q.y + q.z) / 3.0;
    return length(q - vec3<f32>(mean));
}

fn density(p: vec3<f32>, radius: f32) -> f32 {
    let d = length(p) / radius;
    if d > 1.0 {
        let inv = 1.0 / d;
        let sq = inv * inv;
        return sq / (1.0 + sq);
    }
    return 1.0 / (1.0 + d * d);
}

fn grid_field(p: vec3<f32>) -> f32 {
    let a = params.row0;
    let b = params.row1;
    let c = params.row2;
    switch params.padding.x {
        case 0u: { return primitive_value(u32(b.x), p - a.xyz, a.w); }
        case 1u: { return dot(p, a.xyz) - a.w; }
        case 2u: {
            let da = primitive_value(u32(c.x), p, a.x);
            let db = primitive_value(u32(c.y), p - b.xyz, a.y);
            return combine_field(u32(c.z), da, db, a.z);
        }
        case 3u: { return tpms_level(u32(a.y), p, a.x); }
        case 4u: {
            let half_size = b.xyz * 0.5;
            let t = a.z + (a.w - a.z) * clamp(p.z / b.z, 0.0, 1.0);
            var outside_xy = max(abs(p.x) - half_size.x, abs(p.y) - half_size.y);
            if b.w > 0.5 { outside_xy = length(p.xy) - min(half_size.x, half_size.y); }
            let outside = max(outside_xy, abs(p.z - half_size.z) - half_size.z);
            return max(abs(tpms_level(u32(a.y), p, a.x)) - t, outside);
        }
        case 5u: {
            let t = clamp((p.z - b.x) / (b.y - b.x), 0.0, 1.0);
            let radius = a.z + (a.w - a.z) * t;
            return strut_distance(u32(a.y), p, a.x) - radius;
        }
        default: {
            let half_sep = vec3<f32>(a.y * 0.5, 0.0, 0.0);
            return a.z - density(p + half_sep, a.x) - density(p - half_sep, a.x);
        }
    }
}

@compute @workgroup_size(64)
fn batch(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= params.count {
        return;
    }
    // A tile uses only two metadata records. Derive coordinates from the
    // global sample index so tile boundaries never restart the grid.
    if params.operation == 5u {
        let origin = lhs[0];
        let step = rhs[0];
        let nx = u32(origin.w);
        let ny = u32(step.w);
        let index = params.padding.y + i;
        let xyz = vec3<u32>(index % nx, (index / nx) % ny, index / (nx * ny));
        let p = origin.xyz + step.xyz * vec3<f32>(xyz);
        output_data[i] = vec4<f32>(grid_field(p), 0.0, 0.0, 0.0);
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
