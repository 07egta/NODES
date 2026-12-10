//! Differential oracle and targeted endpoint fixtures.
use super::*;
use crate::model::NodeKind;
use std::time::Instant;

fn polyline(points: Vec<Point>, closed: bool) -> Value {
    Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: None,
    }))
}

fn p(x: f64, y: f64) -> Point {
    [x, y, 0.]
}

fn line(a: Point, b: Point) -> Value {
    polyline(vec![a, b], false)
}

fn fast(list: &[Value], tolerance: f64) -> Vec<Value> {
    try_join(list, tolerance, &|| false).unwrap().unwrap()
}

fn node(list: &[Value], tolerance: f64) -> Vec<Value> {
    super::super::run_list(
        NodeKind::CurveJoin,
        &[list, &[Value::Number(tolerance)]],
        &|| false,
    )
    .unwrap()
}

fn fixture(mode: usize, count: usize) -> Vec<Value> {
    (0..count)
        .map(|i| {
            let k = if mode == 2 { i * 7919 % count } else { i };
            let x = k as f64 * if mode == 0 { 3. } else { 1. };
            if k.is_multiple_of(2) {
                line(p(x, 0.), p(x + 1., 0.))
            } else {
                line(p(x + 1., 0.), p(x, 0.))
            }
        })
        .collect()
}

#[test]
fn four_directions_and_branch_preserve_legacy_order() {
    let input = vec![
        line(p(0., 0.), p(1., 0.)),
        line(p(2., 0.), p(1., 0.)),
        line(p(-1., 0.), p(0., 0.)),
        line(p(-1., 0.), p(-2., 0.)),
        line(p(2., 0.), p(3., 0.)),
        line(p(1., 0.), p(1., 1.)),
    ];
    let result = fast(&input, 0.);
    assert_eq!(
        result,
        vec![
            polyline((-2..=3).map(|i| p(f64::from(i), 0.)).collect(), false),
            input[5].clone(),
        ]
    );
    let Value::Curve(original) = &input[5] else {
        panic!("expected curve");
    };
    let Value::Curve(unmatched) = &result[1] else {
        panic!("expected curve");
    };
    assert!(Arc::ptr_eq(original, unmatched));
}

#[test]
fn closure_near_gap_and_preclosed_identity() {
    let closed = polyline(vec![p(8., 0.), p(9., 0.), p(9., 1.)], true);
    let input = vec![
        line(p(0., 0.), p(1., 0.)),
        line(p(1., 1.), p(1., 0.)),
        closed.clone(),
        line(p(1., 1.), p(0., 1.)),
        line(p(0., 1.), p(-0.0005, 0.)),
    ];
    let result = fast(&input, 0.001);
    assert_eq!(
        result,
        vec![
            closed,
            polyline(vec![p(0., 0.), p(1., 0.), p(1., 1.), p(0., 1.)], true),
        ]
    );
    let [Value::Curve(first), _] = result.as_slice() else {
        panic!("expected two curves");
    };
    let Value::Curve(original) = &input[2] else {
        panic!("expected curve");
    };
    assert!(Arc::ptr_eq(first, original));
}

#[test]
fn grid_candidates_cross_cells_and_respect_euclidean_distance() {
    let mut input = vec![line(p(-1., 0.), p(-0.01, 0.))];
    // More than eight unrelated inputs force the lazy grid.
    input.extend((0..20).map(|i| {
        line(
            p(10. + 3. * f64::from(i), 0.),
            p(11. + 3. * f64::from(i), 0.),
        )
    }));
    // Same cell neighborhood but diagonal distance is too large.
    input.push(line(p(0.07, 0.08), p(1., 1.)));
    // True match across x=0, including exact-boundary tolerance.
    input.push(line(p(0.04, 0.), p(2., 0.)));
    let result = fast(&input, 0.05);
    assert_eq!(result, legacy_unbounded(&input, 0.05, &|| false).unwrap());
    assert_eq!(
        result[0],
        polyline(vec![p(-1., 0.), p(-0.01, 0.), p(2., 0.)], false)
    );
    assert_eq!(result.len(), input.len() - 1);
}

#[test]
fn differential_permutations_tiny_tolerances_and_dense_buckets() {
    let mut state = 137u64;
    for trial in 0..256 {
        let mut input = Vec::new();
        let mut next = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((state >> 32) % 13) as f64 - 6.
        };
        for _ in 0..40 {
            let a = p(next() * 0.25, next() * 0.25);
            let b = p(next() * 0.25, next() * 0.25);
            input.push(line(a, b));
        }
        let tolerance = f64::from(trial % 4) * 0.25;
        assert_eq!(
            fast(&input, tolerance),
            super::super::join_curves(&input, tolerance, &|| false).unwrap()
        );
    }
    for tolerance in [0., 1e-170, 1e-10, 1e10] {
        let mut input = fixture(0, 40);
        input.extend([
            line(p(-1e9, 0.), p(-1e-170, 0.)),
            line(p(1e-170, 0.), p(1e9, 0.)),
        ]);
        assert_eq!(
            fast(&input, tolerance),
            legacy_unbounded(&input, tolerance, &|| false).unwrap()
        );
    }
}

#[test]
fn ten_thousand_disconnected_and_shuffled_segments_use_real_node() {
    let disconnected = fixture(0, 10_000);
    assert_eq!(node(&disconnected, 0.001), disconnected);
    let shuffled = fixture(2, 10_000);
    let result = node(&shuffled, 0.001);
    let [Value::Curve(c)] = result.as_slice() else {
        panic!("expected one joined chain");
    };
    assert!(!c.closed);
    assert_eq!(c.points.len(), 10_001);
    for (i, &point) in c.points.iter().enumerate() {
        assert_eq!(point, p(i as f64, 0.));
    }
    let oversized = vec![shuffled[0].clone(); MAX_ITEMS + 1];
    assert!(try_join(&oversized, 0.001, &|| false).is_err());
}

#[test]
fn exact_degree_one_and_general_curve_fallback() {
    let a = p(0., 0.);
    let b = p(1., 0.);
    let exact_line = crate::engine::as_curve(vec![a, b], false).unwrap();
    assert_eq!(fast(&exact_line, 0.), exact_line);
    let g = crate::curve_geometry::CurveGeometry::arc(
        [0.; 3],
        [100., 0., 0.],
        [0., 100., 0.],
        0.,
        std::f64::consts::FRAC_PI_2,
    )
    .unwrap();
    let smooth = Value::Curve(Arc::new(Curve {
        points: vec![g.point(0.).unwrap(), g.point(1.).unwrap()],
        closed: false,
        geometry: Some(g),
    }));
    assert!(try_join(&[smooth], 0.001, &|| false).unwrap().is_none());
    assert!(
        try_join(&exact_line, f64::NAN, &|| false)
            .unwrap()
            .is_none()
    );
    let invalid = line(p(0., 0.), p(f64::NAN, 0.));
    assert!(try_join(&[invalid], 0.001, &|| false).unwrap().is_none());
    assert!(try_join(&[], 0.001, &|| false).unwrap().unwrap().is_empty());
}

#[test]
fn cancellation_during_index_build_or_validation() {
    let input = fixture(0, 10_000);
    for limit in [3, 20_050] {
        let calls = std::cell::Cell::new(0);
        let result = try_join(&input, 0.001, &|| {
            calls.set(calls.get() + 1);
            calls.get() >= limit
        });
        assert!(result.is_err());
    }
}

/// Opt-in native comparison. The reference is the pinned main algorithm with
/// only its input-count guard removed; main itself refuses >512 inputs.
#[test]
#[ignore = "quadratic reference over 10,000 inputs; run explicitly in release mode"]
fn polyline_join_native_benchmark() {
    for mode in 0..3 {
        let input = fixture(mode, 10_000);
        let before = Instant::now();
        let old = legacy_unbounded(&input, 0.001, &|| false).unwrap();
        let baseline = before.elapsed();
        let before = Instant::now();
        let new = node(&input, 0.001);
        let indexed = before.elapsed();
        assert_eq!(new, old);
        eprintln!("mode={mode} inputs=10000 legacy={baseline:?} indexed={indexed:?}");
    }
}

// Pinned-main reference; input-count guard alone removed for comparison.
#[allow(clippy::needless_range_loop)]
fn legacy_unbounded(
    list: &[Value],
    tolerance: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    let mut pieces = Vec::new();
    for v in list {
        let Value::Curve(c) = v else {
            return Err("曲線のリストを接続してください。".into());
        };
        if c.closed {
            out.push(v.clone());
        } else if c.points.len() >= 2 {
            pieces.push(c);
        }
    }
    let close = |p: [f64; 3], q: [f64; 3]| length(sub(p, q)) <= tolerance;
    let mut used = vec![false; pieces.len()];
    for start in 0..pieces.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let mut chain = pieces[start].points.clone();
        let mut joined = false;
        loop {
            cancelled(stop)?;
            let mut grown = false;
            for k in 0..pieces.len() {
                if used[k] {
                    continue;
                }
                let piece = &pieces[k].points;
                let (Some(&ps), Some(&pe)) = (piece.first(), piece.last()) else {
                    continue;
                };
                let (Some(&cs), Some(&ce)) = (chain.first(), chain.last()) else {
                    break;
                };
                if close(ce, ps) {
                    chain.extend(piece.iter().skip(1).copied());
                } else if close(ce, pe) {
                    chain.extend(piece.iter().rev().skip(1).copied());
                } else if close(cs, pe) {
                    let mut head: Vec<[f64; 3]> = piece.clone();
                    head.pop();
                    head.extend(chain.iter().copied());
                    chain = head;
                } else if close(cs, ps) {
                    let mut head: Vec<[f64; 3]> = piece.iter().rev().copied().collect();
                    head.pop();
                    head.extend(chain.iter().copied());
                    chain = head;
                } else {
                    continue;
                }
                used[k] = true;
                joined = true;
                grown = true;
            }
            if !grown {
                break;
            }
        }
        let closed = match (chain.first(), chain.last()) {
            (Some(&f), Some(&l)) => chain.len() >= 4 && close(f, l),
            _ => false,
        };
        if !joined && !closed && chain.iter().all(|&p| finite_point(p)) {
            // Do not replace a standalone exact curve with its display chords.
            // The untouched value also preserves the existing parameterization.
            out.push(Value::Curve(Arc::clone(pieces[start])));
        } else {
            if closed {
                chain.pop();
            }
            out.push(plain_curve(chain, closed)?);
        }
    }
    Ok(out)
}
