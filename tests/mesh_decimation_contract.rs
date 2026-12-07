//! Independent geometry oracles exercised through the actual MeshDecimate node.
use nodes::gh_params_mesh::run_item;
use nodes::model::{Mesh, NodeKind, Value};
use solidcraft_geom::Vec3;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

fn run(mesh: &Mesh, cell: f64, target: f64, tolerance: f64) -> Result<Mesh, String> {
    let values = [
        Value::Mesh(Arc::new(mesh.clone())),
        Value::Number(cell),
        Value::Number(target),
        Value::Number(tolerance),
    ];
    let refs = values.iter().collect::<Vec<_>>();
    let out = run_item(NodeKind::MeshDecimate, &refs, &|| false)?;
    match out.as_slice() {
        [Value::Mesh(m)] => Ok((**m).clone()),
        _ => Err("expected exactly one mesh".into()),
    }
}

fn grid(n: u32, hole: bool) -> Mesh {
    let mut mesh = Mesh::default();
    for y in 0..=n {
        for x in 0..=n {
            mesh.vertices.push([f64::from(x), f64::from(y), 0.]);
        }
    }
    for y in 0..n {
        for x in 0..n {
            if hole && (4..8).contains(&x) && (4..8).contains(&y) {
                continue;
            }
            let a = y * (n + 1) + x;
            let b = a + 1;
            let c = a + n + 1;
            mesh.triangles.extend([[a, b, c + 1], [a, c + 1, c]]);
        }
    }
    mesh
}

fn corners(mesh: &Mesh, t: [u32; 3]) -> [Vec3; 3] {
    t.map(|i| Vec3::from(mesh.vertices[i as usize]))
}

fn area(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|&t| {
            let [a, b, c] = corners(mesh, t);
            (b - a).cross(c - a).len() * 0.5
        })
        .sum()
}

type Edge = ([u64; 3], [u64; 3]);

// Independent oriented incidence and boundary coordinates, not the QEM adjacency.
fn boundary(mesh: &Mesh) -> BTreeSet<Edge> {
    let mut edges = BTreeMap::<(u32, u32), (usize, i32)>::new();
    let mut faces = BTreeSet::new();
    for &t in &mesh.triangles {
        let mut key = t;
        key.sort_unstable();
        assert!(faces.insert(key), "duplicate face");
        let [a, b, c] = corners(mesh, t);
        assert!((b - a).cross(c - a).len() > 0.);
        for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let e = edges.entry((u.min(v), u.max(v))).or_default();
            e.0 += 1;
            e.1 += if u < v { 1 } else { -1 };
        }
    }
    let mut result = BTreeSet::new();
    for ((u, v), (count, direction)) in edges {
        if count == 1 {
            let a = mesh.vertices[u as usize].map(f64::to_bits);
            let b = mesh.vertices[v as usize].map(f64::to_bits);
            result.insert((a.min(b), a.max(b)));
        } else {
            assert_eq!((count, direction), (2, 0), "edge winding or manifold");
        }
    }
    result
}

// Independent point-to-triangle oracle: orthogonal plane projection when
// inside, otherwise minimum of the three clamped segment distances.
fn distance(p: Vec3, [a, b, c]: [Vec3; 3]) -> f64 {
    let n = (b - a).cross(c - a);
    let h = (p - a).dot(n);
    let projected = p - n * (h / n.len2());
    let edges = [(a, b), (b, c), (c, a)];
    if edges
        .iter()
        .all(|&(u, v)| (v - u).cross(projected - u).dot(n) >= 0.)
    {
        return h.abs() / n.len();
    }
    edges
        .iter()
        .map(|&(u, v)| {
            let d = v - u;
            let t = ((p - u).dot(d) / d.len2()).clamp(0., 1.);
            (p - (u + d * t)).len()
        })
        .fold(f64::INFINITY, f64::min)
}

fn sampled_error(a: &Mesh, b: &Mesh) -> (f64, f64) {
    let mut max: f64 = 0.;
    let mut squares = 0.;
    let mut count = 0;
    for (source, dest) in [(a, b), (b, a)] {
        let triangles: Vec<_> = dest.triangles.iter().map(|&t| corners(dest, t)).collect();
        for &t in &source.triangles {
            let [u, v, w] = corners(source, t);
            for p in [
                u,
                v,
                w,
                (u + v) * 0.5,
                (v + w) * 0.5,
                (w + u) * 0.5,
                (u + v + w) * (1. / 3.),
            ] {
                let d = triangles
                    .iter()
                    .map(|&t| distance(p, t))
                    .fold(f64::INFINITY, f64::min);
                max = max.max(d);
                squares += d * d;
                count += 1;
            }
        }
    }
    (max, (squares / f64::from(count)).sqrt())
}

fn sphere() -> Mesh {
    let mut m = Mesh {
        vertices: vec![
            [1., 0., 0.],
            [-1., 0., 0.],
            [0., 1., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
            [0., 0., -1.],
        ],
        triangles: vec![
            [0, 2, 4],
            [2, 1, 4],
            [1, 3, 4],
            [3, 0, 4],
            [2, 0, 5],
            [1, 2, 5],
            [3, 1, 5],
            [0, 3, 5],
        ],
    };
    for _ in 0..3 {
        let mut cache = BTreeMap::new();
        for [a, b, c] in std::mem::take(&mut m.triangles) {
            let mut midpoint = |u: u32, v: u32| {
                *cache.entry((u.min(v), u.max(v))).or_insert_with(|| {
                    let p = Vec3::from(m.vertices[u as usize])
                        + Vec3::from(m.vertices[v as usize]);
                    let p = p * (1. / p.len());
                    let id = m.vertices.len() as u32;
                    m.vertices.push([p.x, p.y, p.z]);
                    id
                })
            };
            let (ab, bc, ca) = (midpoint(a, b), midpoint(b, c), midpoint(c, a));
            m.triangles
                .extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
        }
    }
    m
}

#[test]
fn same_count_grid_comparison_and_exact_outline() {
    let original = grid(12, false);
    let start = Instant::now();
    let legacy = run(&original, 2., 0., 0.).unwrap();
    let old_time = start.elapsed();
    let target = legacy.triangles.len();
    assert!(target < original.triangles.len());
    let start = Instant::now();
    let result = run(&original, 2., target as f64, 1e-8).unwrap();
    let new_time = start.elapsed();
    let (old_max, old_rms) = sampled_error(&original, &legacy);
    let (new_max, new_rms) = sampled_error(&original, &result);
    println!(
        "grid,method=legacy,input={},target={},output={},max_error={old_max:.9},rms={old_rms:.9},ms={:.3}",
        original.triangles.len(),
        target,
        legacy.triangles.len(),
        old_time.as_secs_f64() * 1000.
    );
    println!(
        "grid,method=qem,input={},target={},output={},max_error={new_max:.9},rms={new_rms:.9},ms={:.3}",
        original.triangles.len(),
        target,
        result.triangles.len(),
        new_time.as_secs_f64() * 1000.
    );
    assert_eq!(result.triangles.len(), target);
    assert_eq!(boundary(&result), boundary(&original));
    assert!((area(&result) - 144.).abs() < 1e-9);
    assert!(new_max < 1e-8 && new_max < old_max);
    assert!(new_rms < old_rms);
    for &t in &result.triangles {
        let [a, b, c] = corners(&result, t);
        assert!((b - a).cross(c - a).z > 0.);
    }
    assert_eq!(result, run(&original, 0.1, target as f64, 1e-8).unwrap());
}

#[test]
fn hole_and_closed_sphere_preserve_winding() {
    let sheet = grid(12, true);
    let start = Instant::now();
    let reduced = run(&sheet, 1., 140., 1e-8).unwrap();
    let elapsed = start.elapsed();
    let (max, rms) = sampled_error(&sheet, &reduced);
    println!(
        "hole,method=qem,input={},target=140,output={},max_error={max:.9},rms={rms:.9},ms={:.3}",
        sheet.triangles.len(),
        reduced.triangles.len(),
        elapsed.as_secs_f64() * 1000.
    );
    assert_eq!(reduced.triangles.len(), 140);
    assert_eq!(boundary(&sheet), boundary(&reduced));
    assert!((area(&reduced) - 128.).abs() < 1e-9);
    assert!(max < 1e-8);

    let original = sphere();
    let start = Instant::now();
    let result = run(&original, 1., 129., 0.2).unwrap();
    let elapsed = start.elapsed();
    let (max, rms) = sampled_error(&original, &result);
    println!(
        "sphere,method=qem,input={},target=129,output={},max_error={max:.9},rms={rms:.9},ms={:.3}",
        original.triangles.len(),
        result.triangles.len(),
        elapsed.as_secs_f64() * 1000.
    );
    assert_eq!(result.triangles.len(), 128);
    assert!(boundary(&result).is_empty());
    assert!(max < 0.2);
    for &t in &result.triangles {
        let [a, b, c] = corners(&result, t);
        assert!((b - a).cross(c - a).dot(a + b + c) > 0.);
    }
    assert!(run(&original, 1., 129., 1e-9).is_err());
    assert_eq!(
        run(&original, 1., original.triangles.len() as f64, 0.).unwrap(),
        original
    );
}

#[test]
fn invalid_and_unreachable_requests_are_not_silent() {
    let mesh = grid(4, false);
    for target in [-1., 1.5, f64::NAN, f64::INFINITY, 500_001.] {
        assert!(run(&mesh, 1., target, 0.).is_err());
    }
    assert!(run(&mesh, 1., 20., -1.).is_err());
    assert!(run(&mesh, 1., 1., 0.).is_err());
    let mut duplicate = mesh.clone();
    duplicate.triangles.push(duplicate.triangles[0]);
    assert!(run(&duplicate, 1., 20., 0.).is_err());
    let mut reversed = mesh.clone();
    reversed.triangles[0].swap(0, 1);
    assert!(run(&reversed, 1., 20., 0.).is_err());
    let mut broken = mesh.clone();
    broken.triangles[0][0] = u32::MAX;
    assert!(run(&broken, 1., 20., 0.).is_err());

    let values = [
        Value::Mesh(Arc::new(mesh)),
        Value::Number(1.),
        Value::Number(20.),
        Value::Number(0.),
    ];
    let refs = values.iter().collect::<Vec<_>>();
    let calls = std::cell::Cell::new(0);
    assert!(
        run_item(NodeKind::MeshDecimate, &refs, &|| {
            calls.set(calls.get() + 1);
            calls.get() > 3
        })
        .is_err()
    );
}
