//! Compatibility and opt-in timings for the existing position-only WeldMesh.
use super::{cancelled, validate_mesh, weld};
use crate::model::Mesh;
use std::collections::HashMap;

// Frozen pre-change implementation from b6e1480, including its rounding,
// representative order, face collapse and validation behavior.
fn weld_reference(m: &Mesh, tolerance: f64, cancel: &dyn Fn() -> bool) -> Result<Mesh, String> {
    if !(tolerance.is_finite() && tolerance > 0.) {
        return Err("許容差は 0 より大きくしてください。".into());
    }
    let mut out = Mesh::default();
    let mut cells: HashMap<[i64; 3], u32> = HashMap::new();
    let mut remap: Vec<u32> = Vec::with_capacity(m.vertices.len());
    for (k, p) in m.vertices.iter().enumerate() {
        if k % 512 == 0 {
            cancelled(cancel)?;
        }
        let key = [
            (p[0] / tolerance).round() as i64,
            (p[1] / tolerance).round() as i64,
            (p[2] / tolerance).round() as i64,
        ];
        let index = match cells.get(&key) {
            Some(&index) => index,
            None => {
                let index = out.vertices.len() as u32;
                out.vertices.push(*p);
                cells.insert(key, index);
                index
            }
        };
        remap.push(index);
    }
    for t in &m.triangles {
        let [Some(a), Some(b), Some(c)] = t.map(|v| remap.get(v as usize).copied()) else {
            return Err("メッシュの頂点番号が無効です。".into());
        };
        if a != b && b != c && a != c {
            out.triangles.push([a, b, c]);
        }
    }
    validate_mesh(&out, cancel)?;
    Ok(out)
}

fn assert_same(m: &Mesh, tolerance: f64) -> Mesh {
    let old = weld_reference(m, tolerance, &|| false).unwrap();
    let new = weld(m, tolerance, &|| false).unwrap();
    assert_eq!(new.triangles, old.triangles);
    assert_eq!(new.vertices.len(), old.vertices.len());
    for (a, b) in new.vertices.iter().zip(&old.vertices) {
        assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits));
    }
    new
}

#[test]
fn weld_preserves_cell_rounding_representatives_and_face_order() {
    let m = Mesh {
        vertices: vec![
            [-0., 0., 0.],
            [0., 0., 0.],
            [0.49, 0., 0.],
            [0.5, 0., 0.],
            [-0.5, 0., 0.],
            [-0.5, 0., 0.],
            [0., 1., 0.],
            [0.49, 0., 0.],
        ],
        triangles: vec![[0, 1, 6], [3, 6, 0], [4, 0, 6], [3, 6, 7]],
    };
    let out = assert_same(&m, 1.);
    assert_eq!(
        out.vertices,
        vec![[-0., 0., 0.], [0.5, 0., 0.], [-0.5, 0., 0.], [0., 1., 0.]]
    );
    assert_eq!(out.vertices[0][0].to_bits(), (-0.0_f64).to_bits());
    assert_eq!(out.triangles, vec![[1, 3, 0], [2, 0, 3], [1, 3, 0]]);
}

#[test]
fn weld_preserves_saturation_and_error_paths() {
    let m = Mesh {
        vertices: vec![
            [1e9, 0., 0.],
            [1e9, 0., 0.],
            [1e9 - 1., 0., 0.],
            [-1e9, 0., 0.],
            [-1e9, 0., 0.],
            [0., 0., 0.],
        ],
        triangles: vec![],
    };
    assert_eq!(assert_same(&m, f64::MIN_POSITIVE).vertices.len(), 3);
    for tolerance in [0., -1., f64::NAN, f64::INFINITY] {
        assert_eq!(
            weld(&m, tolerance, &|| false),
            weld_reference(&m, tolerance, &|| false)
        );
    }
    let mut bad = m.clone();
    bad.triangles.push([0, 1, u32::MAX]);
    assert_eq!(
        weld(&bad, 0.01, &|| false),
        weld_reference(&bad, 0.01, &|| false)
    );
    bad.vertices[0][0] = f64::NAN;
    bad.triangles.clear();
    assert_eq!(
        weld(&bad, 0.01, &|| false),
        weld_reference(&bad, 0.01, &|| false)
    );
    assert_eq!(
        weld(&m, 0.01, &|| true),
        weld_reference(&m, 0.01, &|| true)
    );
    assert_same(&Mesh::default(), 0.01);
}

const FACES: [[usize; 3]; 4] = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];

fn tetrahedra(n: usize, grouped: bool) -> Mesh {
    let mut m = Mesh::default();
    for i in 0..n {
        let x = i as f64 * 3.;
        let points = [[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.], [x, 0., 1.]];
        let base = m.vertices.len() as u32;
        if grouped {
            for p in points {
                m.vertices.extend([p; 3]);
            }
            let mut used = [0_u32; 4];
            for face in FACES {
                m.triangles.push(face.map(|k| {
                    let id = base + k as u32 * 3 + used[k];
                    used[k] += 1;
                    id
                }));
            }
        } else {
            for face in FACES {
                let base = m.vertices.len() as u32;
                m.vertices.extend(face.map(|k| points[k]));
                m.triangles.push([base, base + 1, base + 2]);
            }
        }
    }
    m
}

fn unique_triangles(n: usize) -> Mesh {
    let mut m = Mesh::default();
    for i in 0..n {
        let x = i as f64 * 3.;
        let base = m.vertices.len() as u32;
        m.vertices.extend([[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.]]);
        m.triangles.push([base, base + 1, base + 2]);
    }
    m
}

#[test]
fn weld_large_mesh_preserves_sharp_tetrahedra_and_indexed_topology() {
    for grouped in [true, false] {
        let m = tetrahedra(20_000, grouped);
        assert_eq!(m.vertices.len(), 240_000);
        let out = assert_same(&m, 0.01);
        assert_eq!(out.vertices.len(), 80_000);
        assert_eq!(out.triangles.len(), 80_000);
        let audit = crate::mesh_fabrication::audit(&out, &|| false).unwrap();
        assert!(audit.closed_oriented(), "{audit:?}");
        assert_eq!(audit.duplicate_vertices, 0);
        assert_eq!(audit.isolated_vertices, 0);
        // The three perpendicular faces of every tetrahedron remain intact;
        // the first tetrahedron has the same geometric face winding.
        let faces: Vec<_> = out.triangles[..4]
            .iter()
            .map(|f| f.map(|k| out.vertices[k as usize]))
            .collect();
        let p = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        assert_eq!(faces, FACES.map(|f| f.map(|k| p[k])));
    }
}

#[test]
fn weld_cancellation_is_checked_during_cached_runs() {
    let m = Mesh {
        vertices: vec![[1., 2., 3.]; 1024],
        triangles: vec![],
    };
    let calls = std::cell::Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() == 2
    };
    assert!(weld(&m, 0.01, &stop).is_err());
    assert_eq!(calls.get(), 2);
}

// cargo test --release --lib weld_benchmark -- --ignored --nocapture
#[test]
#[ignore = "opt-in release timing; not a CI speed assertion"]
fn weld_benchmark() {
    use std::hint::black_box;
    use std::time::Instant;

    for (name, m) in [
        ("grouped duplicates", tetrahedra(20_000, true)),
        ("triangle soup", tetrahedra(20_000, false)),
        ("unique triangles", unique_triangles(80_000)),
    ] {
        let expected = assert_same(&m, 0.01);
        let mut old_ms = Vec::new();
        let mut new_ms = Vec::new();
        for sample in 0..7 {
            for old in [sample % 2 == 0, sample % 2 != 0] {
                let start = Instant::now();
                let output = if old {
                    weld_reference(black_box(&m), 0.01, &|| false).unwrap()
                } else {
                    weld(black_box(&m), 0.01, &|| false).unwrap()
                };
                black_box(&output);
                let elapsed = start.elapsed();
                assert_eq!(output, expected);
                if old {
                    old_ms.push(elapsed);
                } else {
                    new_ms.push(elapsed);
                }
            }
        }
        old_ms.sort_unstable();
        new_ms.sort_unstable();
        let old = old_ms[3].as_secs_f64() * 1000.;
        let new = new_ms[3].as_secs_f64() * 1000.;
        eprintln!(
            "{name}: old {old:.3} ms, new {new:.3} ms, ratio {:.3}x",
            old / new
        );
    }
}
