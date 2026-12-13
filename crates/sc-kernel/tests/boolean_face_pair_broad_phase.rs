//! Exercise the actual private face broad-phase source in workspace CI. The
//! vendored crate is excluded from the workspace, so its own tests do not run here.
#[path = "../../../vendor/truck-shapeops/src/transversal/loops_store/broad_phase.rs"]
mod broad_phase;

use broad_phase::{Bounds, CandidateRows, worth_indexing};
use truck_meshalgo::prelude::*;
use truck_modeling::{Point3, Solid, Vector3, builder};

type Box3 = ([f64; 3], [f64; 3]);

fn bounds(b: Box3) -> Option<Bounds> {
    Bounds::from_points([b.0, b.1])
}

fn brute(a: Box3, b: Box3) -> bool {
    for k in 0..3 {
        if a.1[k] < b.0[k] || b.1[k] < a.0[k] {
            return false;
        }
    }
    true
}

fn verify(a: &[Box3], b: &[Box3]) {
    assert!(worth_indexing(a.len(), b.len()));
    let mut rows = CandidateRows::new(a.iter().copied().map(bounds).collect(), b.iter().copied().map(bounds).collect(), 0.0);
    for (i, &box_a) in a.iter().enumerate() {
        let expected: Vec<_> = b.iter().enumerate().filter_map(|(j, &box_b)| brute(box_a, box_b).then_some(j)).collect();
        assert_eq!(rows.row(i), expected.as_slice(), "row {i}");
    }
}

#[test]
fn random_face_pairs_match_ordered_brute_force() {
    let mut state = 0xabc9_8765_u64;
    let mut next = || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (state >> 32) % 31
    };
    for _ in 0..300 {
        let mut generate = |n| -> Vec<Box3> {
            (0..n)
                .map(|_| {
                    let min = std::array::from_fn(|_| next() as f64 - 15.0);
                    let max = std::array::from_fn(|i| min[i] + (next() % 7) as f64);
                    (min, max)
                })
                .collect()
        };
        let a = generate(37);
        let b = generate(61);
        verify(&a, &b);
        verify(&b, &a);
    }
}

#[test]
fn contact_dense_and_extreme_boxes_are_not_lost() {
    let a = vec![([0.0; 3], [1.0; 3]); 17];
    let next = f64::from_bits(1.0_f64.to_bits() + 1);
    let cases = [
        ([1.0, 0.0, 0.0], [2.0, 1.0, 1.0]),
        ([1.0; 3], [1.0; 3]),
        ([next, 0.0, 0.0], [2.0, 1.0, 1.0]),
        ([-f64::MAX; 3], [f64::MAX; 3]),
        ([0.5; 3], [0.5; 3]),
        ([-1.0; 3], [0.0; 3]),
        ([0.0, 0.0, 0.0], [1.0, 1.0, 0.0]),
    ];
    let b: Vec<_> = cases.into_iter().cycle().take(70).collect();
    verify(&a, &b);
    verify(&b, &a);
    verify(&a, &a);
    let extreme = vec![([f64::MAX; 3], [f64::MAX; 3]); 17];
    verify(&extreme, &b);
    let separated = vec![([100.0; 3], [101.0; 3]); 17];
    verify(&a, &separated);
}

#[test]
fn unknown_bounds_and_small_inputs_keep_the_legacy_pairs() {
    let good = bounds(([0.0; 3], [1.0; 3]));
    let far = bounds(([100.0; 3], [101.0; 3]));
    assert!(Bounds::from_points([]).is_none());
    assert!(Bounds::from_points([[0.0; 3], [f64::NAN; 3]]).is_none());
    assert!(Bounds::from_points([[f64::INFINITY; 3]]).is_none());
    let expected: Vec<_> = (0..12).collect();
    let mut left = vec![good; 12];
    left[7] = None;
    let mut rows = CandidateRows::new(left, vec![far; 12], 0.0);
    for i in 0..12 {
        assert_eq!(rows.row(i), expected.as_slice());
    }
    let mut right = vec![far; 12];
    right[4] = None;
    let mut rows = CandidateRows::new(vec![good; 12], right, 0.0);
    assert_eq!(rows.row(0), expected.as_slice());
    let mut rows = CandidateRows::new(vec![good; 4], vec![far; 4], 0.0);
    assert_eq!(rows.row(3), &[0, 1, 2, 3]);
    assert!(CandidateRows::new(vec![good; 12], vec![], 0.0).row(0).is_empty());
}

#[test]
fn tolerance_boundary_and_invalid_tolerance_are_conservative() {
    // Binary fractions make the expected gap exact. Cover both operand orders,
    // a zero-thickness face, an exact tolerance gap, and a strictly larger gap.
    let a = bounds(([0.0; 3], [1.0; 3]));
    let touch = bounds(([1.0, 0.0, 0.0], [1.0, 1.0, 1.0]));
    let near = bounds(([1.125, 0.0, 0.0], [1.125, 1.0, 1.0]));
    let far = bounds(([1.25, 0.0, 0.0], [1.25, 1.0, 1.0]));
    let right: Vec<_> = [touch, near, far].into_iter().cycle().take(15).collect();
    let expected: Vec<_> = (0..15).filter(|i| i % 3 != 2).collect();
    let mut rows = CandidateRows::new(vec![a; 12], right.clone(), 0.125);
    for i in 0..12 {
        assert_eq!(rows.row(i), expected.as_slice());
    }
    let mut reversed = CandidateRows::new(right.clone(), vec![a; 12], 0.125);
    for i in 0..15 {
        assert_eq!(reversed.row(i).len(), if i % 3 == 2 { 0 } else { 12 });
    }
    // No strictly separated whole-shell shortcut at the tolerance boundary.
    let mut shell = CandidateRows::new(vec![a; 12], vec![near; 12], 0.125);
    assert_eq!(shell.row(0).len(), 12);
    let mut shell = CandidateRows::new(vec![a; 12], vec![far; 12], 0.125);
    assert!(shell.row(0).is_empty());
    for tol in [f64::NAN, f64::INFINITY, -0.125] {
        let mut fallback = CandidateRows::new(vec![a; 12], right.clone(), tol);
        assert_eq!(fallback.row(0).len(), 15);
    }
    // Outward rounding at an ULP-sized gap, and overflow at extreme finite bounds.
    let ulp = 1.0_f64.next_up() - 1.0;
    let adjacent = bounds(([1.0_f64.next_up(), 0.0, 0.0], [2.0, 1.0, 1.0]));
    let mut rows = CandidateRows::new(vec![a; 12], vec![adjacent; 12], ulp);
    assert_eq!(rows.row(0).len(), 12);
    let extreme = bounds(([f64::MAX; 3], [f64::MAX; 3]));
    let mut rows = CandidateRows::new(vec![extreme; 12], vec![extreme; 12], f64::MAX);
    assert_eq!(rows.row(0).len(), 12);
}

fn grid(n: usize, shift: f64) -> Vec<Box3> {
    (0..n)
        .map(|i| {
            let x = (i % 100) as f64 * 4.0 + shift;
            let y = (i / 100) as f64 * 4.0;
            ([x, y, 0.0], [x + 1.0, y + 1.0, 1.0])
        })
        .collect()
}

#[test]
fn repeated_structure_has_one_candidate_per_face() {
    let a = grid(10_000, 0.0);
    let b = grid(10_000, 0.5);
    let mut rows = CandidateRows::new(a.into_iter().map(bounds).collect(), b.into_iter().map(bounds).collect(), 0.05);
    for i in 0..10_000 {
        assert_eq!(rows.row(i), &[i]);
    }
}

fn cube(origin: Point3) -> Solid {
    let v = builder::vertex(origin);
    let e = builder::tsweep(&v, Vector3::new(1.0, 0.0, 0.0));
    let f = builder::tsweep(&e, Vector3::new(0.0, 1.0, 0.0));
    builder::tsweep(&f, Vector3::new(0.0, 0.0, 1.0))
}

fn repeated_meshes(shift: [f64; 3]) -> Vec<PolygonMesh> {
    (0..12)
        .flat_map(|i| {
            let solid = cube(Point3::new(i as f64 * 4.0 + shift[0], shift[1], shift[2]));
            truck_shapeops::meshes(&solid, 0.05).iter().flat_map(|shell| shell.face_iter().map(|face| face.surface().unwrap())).collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn real_mesh_interferences_match_exhaustive_search() {
    let a = repeated_meshes([0.0; 3]);
    let b = repeated_meshes([0.5, 0.25, 0.25]);
    let mesh_bounds = |meshes: &[PolygonMesh]| meshes.iter().map(|m| Bounds::from_points(m.positions().iter().map(|p| [p.x, p.y, p.z]))).collect();
    let mut rows = CandidateRows::new(mesh_bounds(&a), mesh_bounds(&b), 0.05);
    let mut calls = 0;
    let mut hits = 0;
    for (i, m) in a.iter().enumerate() {
        let expected: Vec<_> = b
            .iter()
            .enumerate()
            .filter_map(|(j, n)| {
                let lines = m.extract_interference(n);
                (!lines.is_empty()).then_some((j, lines))
            })
            .collect();
        let row = rows.row(i);
        calls += row.len();
        let actual: Vec<_> = row
            .iter()
            .filter_map(|&j| {
                let lines = m.extract_interference(&b[j]);
                (!lines.is_empty()).then_some((j, lines))
            })
            .collect();
        hits += actual.len();
        assert_eq!(actual, expected, "face {i}");
    }
    assert!(hits > 0);
    assert!(calls < a.len() * b.len() / 4);
}

#[test]
#[ignore = "release-mode candidate-selection measurement"]
fn measure_candidate_selection() {
    use std::hint::black_box;
    use std::time::Instant;
    for n in [1000, 10_000] {
        let a = grid(n, 0.0);
        let b = grid(n, 0.5);
        let start = Instant::now();
        let mut baseline = 0;
        for &box_a in &a {
            for &box_b in &b {
                baseline += usize::from(brute(black_box(box_a), black_box(box_b)));
            }
        }
        let baseline_time = start.elapsed();
        let start = Instant::now();
        let mut rows = CandidateRows::new(a.into_iter().map(bounds).collect(), b.into_iter().map(bounds).collect(), 0.05);
        let indexed: usize = (0..n).map(|i| black_box(rows.row(i)).len()).sum();
        let indexed_time = start.elapsed();
        assert_eq!(baseline, indexed);
        println!(
            "n={n} legacy_intersection_calls={} indexed_calls={indexed} brute_aabb={baseline_time:?} indexed_with_build={indexed_time:?}",
            n * n
        );
    }
}
