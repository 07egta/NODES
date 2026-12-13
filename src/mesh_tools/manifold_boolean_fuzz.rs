//! Deterministic randomized checks for the closed-mesh Boolean node.
//!
//! Boxes, UV spheres and cylinders are placed at random rigid transforms and
//! scales (1e-2 to 1e5), and in the hard configurations a mesh Boolean meets in
//! practice: identical solids, coplanar faces, faces / edges / single points in
//! contact and nested solids. Every result must be a closed, edge-manifold,
//! consistently oriented mesh the node output accepts, and the volumes must
//! satisfy V(A∪B) + V(A∩B) = V(A) + V(B) and V(A−B) = V(A) − V(A∩B).
use super::apply;
use crate::engine::{box_mesh, validate_mesh};
use crate::model::Mesh;
use solidcraft_kernel::fuzz::Rng;
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

type M3 = [[f64; 3]; 3];

pub(super) fn sphere_mesh(radius: f64, segments: usize, rings: usize) -> Mesh {
    let mut m = Mesh {
        vertices: vec![[0., 0., radius]],
        triangles: Vec::new(),
    };
    for row in 1..rings {
        let p = PI * row as f64 / rings as f64;
        for j in 0..segments {
            let a = TAU * j as f64 / segments as f64;
            m.vertices.push([
                radius * p.sin() * a.cos(),
                radius * p.sin() * a.sin(),
                radius * p.cos(),
            ]);
        }
    }
    let south = m.vertices.len() as u32;
    m.vertices.push([0., 0., -radius]);
    let s = segments as u32;
    for j in 0..s {
        m.triangles.push([0, 1 + j, 1 + (j + 1) % s]);
    }
    for row in 0..rings as u32 - 2 {
        for j in 0..s {
            let a = 1 + row * s + j;
            let b = 1 + row * s + (j + 1) % s;
            m.triangles.extend([[a, a + s, b], [b, a + s, b + s]]);
        }
    }
    let last = 1 + (rings as u32 - 2) * s;
    for j in 0..s {
        m.triangles.push([south, last + (j + 1) % s, last + j]);
    }
    m
}

pub(super) fn cylinder_mesh(radius: f64, height: f64, segments: usize) -> Mesh {
    let s = segments as u32;
    let mut m = Mesh::default();
    for z in [0., height] {
        for j in 0..segments {
            let a = TAU * j as f64 / segments as f64;
            m.vertices.push([radius * a.cos(), radius * a.sin(), z]);
        }
    }
    m.vertices.extend([[0., 0., 0.], [0., 0., height]]);
    let (bottom, top) = (2 * s, 2 * s + 1);
    for a in 0..s {
        let b = (a + 1) % s;
        m.triangles.extend([
            [a, b, a + s],
            [b, b + s, a + s],
            [bottom, b, a],
            [top, a + s, b + s],
        ]);
    }
    m
}

fn mul(m: &M3, p: [f64; 3]) -> [f64; 3] {
    m.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2])
}

fn transformed(mesh: &Mesh, rot: &M3, scale: f64, shift: [f64; 3]) -> Mesh {
    Mesh {
        vertices: mesh
            .vertices
            .iter()
            .map(|&p| {
                let q = mul(rot, p);
                [0, 1, 2].map(|i| q[i] * scale + shift[i])
            })
            .collect(),
        triangles: mesh.triangles.clone(),
    }
}

/// Uniform random rotation (Shoemake), or one of the 24 cube rotations so that
/// coplanar faces stay exactly coplanar.
fn rotation(r: &mut Rng, exact: bool) -> M3 {
    if exact {
        let perm = [[0, 1, 2], [1, 2, 0], [2, 0, 1]][r.below(3)];
        let sign = [r.chance(0.5), r.chance(0.5)].map(|s| if s { -1. } else { 1. });
        let mut m = [[0.; 3]; 3];
        m[0][perm[0]] = sign[0];
        m[1][perm[1]] = sign[1];
        // Third row = row0 × row1 keeps the determinant +1.
        let c = cross(m[0], m[1]);
        m[2] = c;
        return m;
    }
    let (u1, u2, u3) = (r.unit(), r.unit(), r.unit());
    let (a, b) = ((1. - u1).sqrt(), u1.sqrt());
    let [x, y, z, w] = [
        a * (TAU * u2).sin(),
        a * (TAU * u2).cos(),
        b * (TAU * u3).sin(),
        b * (TAU * u3).cos(),
    ];
    [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y - z * w),
            2. * (x * z + y * w),
        ],
        [
            2. * (x * y + z * w),
            1. - 2. * (x * x + z * z),
            2. * (y * z - x * w),
        ],
        [
            2. * (x * z - y * w),
            2. * (y * z + x * w),
            1. - 2. * (x * x + y * y),
        ],
    ]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn signed_volume(m: &Mesh) -> f64 {
    let Some(&o) = m.vertices.first() else {
        return 0.;
    };
    m.triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| {
                let p = m.vertices[i as usize];
                [p[0] - o[0], p[1] - o[1], p[2] - o[2]]
            });
            let n = cross(b, c);
            (a[0] * n[0] + a[1] * n[1] + a[2] * n[2]) / 6.
        })
        .sum()
}

/// Closed, edge-manifold and consistently oriented: each directed edge occurs
/// exactly once, and its reverse occurs exactly once.
pub(super) fn closed_oriented(m: &Mesh) -> Result<(), String> {
    validate_mesh(m, &|| false)?;
    let mut edges: HashMap<(u32, u32), usize> = HashMap::new();
    for t in &m.triangles {
        if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
            return Err(format!("repeated vertex in triangle {t:?}"));
        }
        for k in 0..3 {
            *edges.entry((t[k], t[(k + 1) % 3])).or_default() += 1;
        }
    }
    for (&(a, b), &n) in &edges {
        if n != 1 || edges.get(&(b, a)) != Some(&1) {
            return Err(format!("edge {a}-{b} is open, repeated or misoriented"));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Config {
    Random,
    Identical,
    CoplanarFace,
    FaceContact,
    EdgeContact,
    PointContact,
    Nested,
}

fn random_shape(r: &mut Rng) -> Mesh {
    match r.below(3) {
        0 => box_mesh(
            r.grid(1., 6., 0.5),
            r.grid(1., 6., 0.5),
            r.grid(1., 6., 0.5),
        ),
        1 => sphere_mesh(r.grid(1., 4., 0.5), 6 + r.below(19), 3 + r.below(10)),
        _ => cylinder_mesh(r.grid(0.5, 3., 0.5), r.grid(1., 6., 0.5), 3 + r.below(30)),
    }
}

/// What a configuration guarantees about A∩B.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Known {
    Unknown,
    Empty,
    IsA,
    IsB,
}

/// One case: the operands and what the configuration guarantees about A∩B.
fn case(seed: u64) -> (Config, Mesh, Mesh, Known) {
    let mut r = Rng::new(seed);
    let config = [
        Config::Random,
        Config::Random,
        Config::Identical,
        Config::CoplanarFace,
        Config::FaceContact,
        Config::EdgeContact,
        Config::PointContact,
        Config::Nested,
    ][r.below(8)];
    // Smaller parts are a few micrometres across: there the output check's
    // absolute zero-area bound (1e-12) and the 10 nm sliver collapse are no
    // longer negligible against the part, so exact volumes are not expected.
    let scale = [1e-2, 0.1, 1., 1., 1., 37.5, 1e3, 1e5][r.below(8)];
    let exact = r.chance(0.5);
    let common = rotation(&mut r, exact);
    let shift = [0; 3].map(|_| (r.unit() - 0.5) * 20. * scale);
    let place = |m: &Mesh| transformed(m, &common, scale, shift);
    let (w, d, h) = (
        r.grid(1., 6., 0.5),
        r.grid(1., 6., 0.5),
        r.grid(1., 6., 0.5),
    );
    let a_box = box_mesh(w, d, h);
    // box_mesh spans x ∈ [−w/2, w/2], y ∈ [−d/2, d/2], z ∈ [0, h].
    let offset = |m: &Mesh, t: [f64; 3]| Mesh {
        vertices: m
            .vertices
            .iter()
            .map(|p| [p[0] + t[0], p[1] + t[1], p[2] + t[2]])
            .collect(),
        triangles: m.triangles.clone(),
    };
    let (a, b, inter) = match config {
        Config::Random => {
            let a = random_shape(&mut r);
            let b = random_shape(&mut r);
            let exact_b = r.chance(0.3);
            let rb = rotation(&mut r, exact_b);
            let t = [0; 3].map(|_| (r.unit() - 0.5) * 6.);
            (a, transformed(&b, &rb, 1., t), Known::Unknown)
        }
        Config::Identical => {
            let a = random_shape(&mut r);
            (a.clone(), a, Known::IsA)
        }
        Config::CoplanarFace => {
            // Same bottom and top planes, overlapping half way in x.
            let b = box_mesh(r.grid(1., 6., 0.5), r.grid(1., 6., 0.5), h);
            (a_box, offset(&b, [w / 2., 0.25, 0.]), Known::Unknown)
        }
        Config::FaceContact => {
            let b = box_mesh(w, r.grid(1., 6., 0.5), r.grid(1., 6., 0.5));
            (a_box, offset(&b, [w, 0., 0.]), Known::Empty)
        }
        Config::EdgeContact => (a_box.clone(), offset(&a_box, [w, d, 0.]), Known::Empty),
        Config::PointContact => (a_box.clone(), offset(&a_box, [w, d, h]), Known::Empty),
        Config::Nested => {
            let a = random_shape(&mut r);
            // A shrunken copy about the centroid stays strictly inside a convex A.
            let n = a.vertices.len() as f64;
            let c = a.vertices.iter().fold([0.; 3], |s, p| {
                [s[0] + p[0] / n, s[1] + p[1] / n, s[2] + p[2] / n]
            });
            let k = 0.25 + 0.5 * r.unit();
            let b = Mesh {
                vertices: a
                    .vertices
                    .iter()
                    .map(|p| [0, 1, 2].map(|i| c[i] + (p[i] - c[i]) * k))
                    .collect(),
                triangles: a.triangles.clone(),
            };
            (a, b, Known::IsB)
        }
    };
    (config, place(&a), place(&b), inter)
}

/// Relative volume tolerance. The exact engine rounds each new vertex to f64
/// once; 1e-9 of the larger operand leaves orders of magnitude of headroom
/// over that and still catches a lost or doubled sliver of real volume.
const REL: f64 = 1e-9;

/// Runs the three operations of one seed and returns what went wrong.
fn check_seed(seed: u64) -> Result<f64, String> {
    let (config, a, b, known) = case(seed);
    let tag = format!("seed {seed} {config:?}");
    let va = signed_volume(&a);
    let vb = signed_volume(&b);
    if !(va > 0. && vb > 0.) {
        return Err(format!("{tag}: bad operands {va} {vb}"));
    }
    let mut v = [0.; 3];
    for (k, op) in [0., 1., 2.].into_iter().enumerate() {
        let out = std::panic::catch_unwind(|| apply(&a, &b, op, &|| false))
            .map_err(|_| format!("{tag}: op {op} panicked"))?
            .map_err(|e| format!("{tag}: op {op} failed: {e}"))?;
        if out.triangles.is_empty() {
            if !out.vertices.is_empty() {
                return Err(format!("{tag}: op {op} left loose vertices"));
            }
            continue;
        }
        closed_oriented(&out).map_err(|e| format!("{tag}: op {op}: {e}"))?;
        v[k] = signed_volume(&out);
        if v[k].is_nan() || v[k] <= 0. {
            return Err(format!("{tag}: op {op} volume {} (inside out?)", v[k]));
        }
    }
    let [u, d, i] = v;
    let s = va.max(vb);
    let tol = REL * s;
    let e1 = (u + i - va - vb).abs();
    let e2 = (d - (va - i)).abs();
    let bounds = u + tol >= s && u <= va + vb + tol && i <= va.min(vb) + tol;
    let expected = match known {
        Known::Unknown => true,
        Known::Empty => i <= tol,
        Known::IsA => (i - va).abs() <= tol && (u - va).abs() <= tol && d <= tol,
        Known::IsB => (i - vb).abs() <= tol && (u - va).abs() <= tol,
    };
    if !(e1 <= tol && e2 <= tol && bounds && expected) {
        return Err(format!(
            "{tag}: volumes A {va} B {vb} union {u} difference {d} intersection {i}"
        ));
    }
    Ok(e1.max(e2) / s)
}

/// 2000 seeds by default (a few seconds in the test profile); set
/// `NODES_BOOLEAN_FUZZ_SEEDS` for a longer sweep.
#[test]
fn randomized_closed_mesh_booleans_are_closed_oriented_and_volume_exact() {
    let started = std::time::Instant::now();
    let mut failures = Vec::new();
    let mut worst = 0f64;
    for seed in 0..std::env::var("NODES_BOOLEAN_FUZZ_SEEDS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(2000)
    {
        match check_seed(seed) {
            Ok(residual) => worst = worst.max(residual),
            Err(e) => failures.push(e),
        }
    }
    eprintln!(
        "mesh boolean fuzz: {} failures, worst relative residual {worst:e}, {:?}",
        failures.len(),
        started.elapsed()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Seeds that failed before the sheet and sliver repairs: a face-contact
/// intersection returned a flat sheet (1446), a coplanar cut left a sheet
/// beside the solid (1209), and cap or tiny triangles made the node output
/// check reject a correct result (6915, 14426, 1694, 1153).
#[test]
fn boolean_fuzz_seeds_that_once_failed_stay_fixed() {
    for seed in [1446, 1209, 6915, 14426, 1694, 1153] {
        check_seed(seed).unwrap();
    }
}
