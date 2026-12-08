//! Regression and opt-in release benchmark for the existing WeldMesh contract.
use super::*;
use std::hint::black_box;
use std::time::{Duration, Instant};

// Exact algorithm from the pinned starting main, retained only as a test oracle.
#[allow(clippy::manual_is_multiple_of)]
fn weld_baseline(m: &Mesh, tolerance: f64, cancel: &dyn Fn() -> bool) -> Result<Mesh, String> {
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

#[derive(Clone, Copy, Debug)]
enum Layout {
    Grouped,
    Soup,
    Indexed,
}

// Disjoint outward-oriented tetrahedra. Soup and Grouped use a distinct
// source index for every face corner; Grouped puts equal positions together.
fn tetrahedra(count: usize, layout: Layout) -> Mesh {
    let mut mesh = Mesh::default();
    let faces = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
    for i in 0..count {
        let x = 4. * i as f64;
        let points = [[x, 0., 0.], [x + 2., 0., 0.], [x, 2., 0.], [x, 0., 2.]];
        let base = mesh.vertices.len() as u32;
        match layout {
            Layout::Grouped => {
                for point in points {
                    mesh.vertices.extend([point; 3]);
                }
                let mut used = [0; 4];
                for face in faces {
                    mesh.triangles.push(face.map(|corner| {
                        let index = base + (3 * corner + used[corner]) as u32;
                        used[corner] += 1;
                        index
                    }));
                }
            }
            Layout::Soup => {
                for face in faces {
                    let start = mesh.vertices.len() as u32;
                    mesh.vertices.extend(face.map(|corner| points[corner]));
                    mesh.triangles.push([start, start + 1, start + 2]);
                }
            }
            Layout::Indexed => {
                mesh.vertices.extend(points);
                mesh.triangles
                    .extend(faces.map(|face| face.map(|corner| base + corner as u32)));
            }
        }
    }
    mesh
}

#[test]
fn weld_retains_rounded_cell_first_representative_and_face_order() {
    let mesh = Mesh {
        vertices: vec![
            [-0., 0., 0.],
            [0., 0., 0.],
            [0.49, 0.49, 0.49],
            [-0.49, -0.49, -0.49],
            [0.51, 0., 0.],
            [-0.51, 0., 0.],
            [0.5, 0., 0.],
            [-0.5, 0., 0.],
            [0., 2., 0.],
            [0., 0., 2.],
        ],
        triangles: vec![[0, 8, 9], [1, 2, 8], [4, 8, 9], [5, 9, 8]],
    };
    let out = weld(&mesh, 1., &|| false).unwrap();
    assert_eq!(out, weld_baseline(&mesh, 1., &|| false).unwrap());
    // This is the legacy rounded-cell policy, not a Euclidean radius test.
    assert_eq!(
        out.vertices,
        vec![
            [-0., 0., 0.],
            [0.51, 0., 0.],
            [-0.51, 0., 0.],
            [0., 2., 0.],
            [0., 0., 2.],
        ]
    );
    assert_eq!(out.vertices[0][0].to_bits(), (-0.0_f64).to_bits());
    assert_eq!(out.triangles, vec![[0, 3, 4], [1, 3, 4], [2, 4, 3]]);
}

#[test]
fn weld_duplicate_heavy_closed_shells_match_baseline() {
    let count = 1_000;
    for layout in [Layout::Grouped, Layout::Soup, Layout::Indexed] {
        let mesh = tetrahedra(count, layout);
        let out = weld(&mesh, 0.01, &|| false).unwrap();
        assert_eq!(out, weld_baseline(&mesh, 0.01, &|| false).unwrap());
        assert_eq!(out.vertices.len(), 4 * count);
        assert_eq!(out.triangles.len(), 4 * count);
        let audit = crate::mesh_fabrication::audit(&out, &|| false).unwrap();
        assert!(audit.closed_oriented(), "{layout:?}: {audit:?}");
        assert_eq!(audit.duplicate_vertices, 0);
        assert_eq!(audit.isolated_vertices, 0);
        assert_eq!(weld(&out, 0.01, &|| false).unwrap(), out);
    }
}

#[test]
fn weld_preserves_empty_invalid_and_cancelled_results() {
    let mut mesh = tetrahedra(1, Layout::Grouped);
    assert_eq!(
        weld(&Mesh::default(), 0.01, &|| false).unwrap(),
        Mesh::default()
    );
    for tolerance in [0., -1., f64::NAN, f64::INFINITY] {
        assert_eq!(
            weld(&mesh, tolerance, &|| false),
            weld_baseline(&mesh, tolerance, &|| false)
        );
    }
    assert!(weld(&mesh, 0.01, &|| true).is_err());
    mesh.triangles[0][0] = u32::MAX;
    assert_eq!(
        weld(&mesh, 0.01, &|| false),
        weld_baseline(&mesh, 0.01, &|| false)
    );
}

fn timed(f: impl FnOnce() -> Mesh) -> Duration {
    let start = Instant::now();
    let result = black_box(f());
    let elapsed = start.elapsed();
    drop(result);
    elapsed
}

// Run explicitly in release mode; no noisy wall-clock assertion in ordinary CI.
#[test]
#[ignore = "release-only comparative benchmark"]
fn weld_cell_cache_benchmark() {
    for count in [1_000, 10_000, 20_000] {
        for layout in [Layout::Grouped, Layout::Soup, Layout::Indexed] {
            let mesh = tetrahedra(count, layout);
            let baseline = || weld_baseline(black_box(&mesh), 0.01, &|| false).unwrap();
            let candidate = || weld(black_box(&mesh), 0.01, &|| false).unwrap();
            assert_eq!(baseline(), candidate());

            let mut old = [Duration::ZERO; 5];
            let mut new = [Duration::ZERO; 5];
            for i in 0usize..5 {
                if i.is_multiple_of(2) {
                    old[i] = timed(baseline);
                    new[i] = timed(candidate);
                } else {
                    new[i] = timed(candidate);
                    old[i] = timed(baseline);
                }
            }
            old.sort_unstable();
            new.sort_unstable();
            println!(
                "{layout:?}: vertices={} faces={} baseline={:?} candidate={:?}",
                mesh.vertices.len(),
                mesh.triangles.len(),
                old[2],
                new[2],
            );
        }
    }
}
