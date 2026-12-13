//! Independent Patch / planar Boundary Surface contracts on the public main APIs.
//! No dependency on the unmerged BoundarySurfaces node or B-rep multi-sided adapter.
//! Run with --nocapture to record sampled residuals, not a global error certificate.

use nodes::model::{Curve, NodeKind, Value};
use nodes::nurbs_nodes;
use solidcraft_geom::Vec3;
use solidcraft_geom::bspline::NurbsSurface;
use solidcraft_geom::fill_general::{FillSpec, MAX_FILL_POINTS, Station, fill_general};
use std::sync::Arc;

const TOL: f64 = 1e-5;

fn curve(points: Vec<[f64; 3]>, closed: bool) -> Value {
    Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: None,
    }))
}

fn segment_gap(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let d = b - a;
    let length2 = d.dot(d);
    if length2 == 0.0 {
        return p.dist(a);
    }
    p.dist(a + d * ((p - a).dot(d) / length2).clamp(0.0, 1.0))
}

fn vec3(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0], p[1], p[2])
}

#[test]
fn tilted_boundary_sheet_preserves_area_and_rim_in_both_directions() {
    // Orthogonal sides (12,0,0) and (0,8,6); lengths 12 and 10.
    // Area = 120, perimeter = 44, normal proportional to (0,-3,4).
    let corners = [
        [3.0, -4.0, 2.0],
        [15.0, -4.0, 2.0],
        [15.0, 4.0, 8.0],
        [3.0, 4.0, 8.0],
    ];
    for reverse in [false, true] {
        let mut input = corners.to_vec();
        if reverse {
            input.reverse();
        }
        let input = curve(input, true);
        let out = nurbs_nodes::run(NodeKind::ExactPatch, &[&input], &|| false).unwrap();
        let [Value::Brep(sheet)] = out.as_slice() else {
            panic!("expected one native sheet");
        };
        assert_eq!(sheet.face_count(), 1);
        assert!(!sheet.is_closed());
        assert!(!sheet.native_is_closed());
        let area = solidcraft_kernel::measure(sheet.body()).unwrap().area;
        let edges = sheet.body().edges(0.001).unwrap();
        let length: f64 = edges.iter().map(|edge| edge.length).sum();
        let segments: Vec<_> = edges
            .iter()
            .flat_map(|edge| edge.points.windows(2).map(|p| (p[0], p[1])))
            .collect();
        assert!(!segments.is_empty());
        let mut rim_to_sheet = 0.0_f64;
        let mut sheet_to_rim = 0.0_f64;
        for k in 0..4 {
            let a = vec3(corners[k]);
            let b = vec3(corners[(k + 1) % 4]);
            for j in 0..=17 {
                let p = a + (b - a) * (f64::from(j) / 17.0);
                let gap = segments
                    .iter()
                    .map(|&(x, y)| segment_gap(p, x, y))
                    .fold(f64::INFINITY, f64::min);
                rim_to_sheet = rim_to_sheet.max(gap);
            }
        }
        for &(a, b) in &segments {
            for p in [a, (a + b) * 0.5, b] {
                let gap = (0..4)
                    .map(|k| segment_gap(p, vec3(corners[k]), vec3(corners[(k + 1) % 4])))
                    .fold(f64::INFINITY, f64::min);
                sheet_to_rim = sheet_to_rim.max(gap);
            }
        }
        let plane_gap = sheet
            .preview()
            .vertices
            .iter()
            .map(|p| (-3.0 * (p[1] + 4.0) + 4.0 * (p[2] - 2.0)).abs() / 5.0)
            .fold(0.0_f64, f64::max);
        eprintln!(
            "reversed={reverse}: area error={:e} perimeter error={:e} rim->sheet={rim_to_sheet:e} sheet->rim={sheet_to_rim:e} plane={plane_gap:e}",
            (area - 120.0).abs(),
            (length - 44.0).abs()
        );
        assert!((area - 120.0).abs() <= 1e-4);
        assert!((length - 44.0).abs() <= TOL);
        assert!(rim_to_sheet <= TOL && sheet_to_rim <= TOL && plane_gap <= TOL);
    }
}

#[test]
fn planar_node_refuses_open_and_nonplanar_boundaries() {
    let rectangle = vec![
        [0.0, 0.0, 0.0],
        [12.0, 0.0, 0.0],
        [12.0, 10.0, 0.0],
        [0.0, 10.0, 0.0],
    ];
    let open = curve(rectangle.clone(), false);
    assert!(nurbs_nodes::run(NodeKind::ExactPatch, &[&open], &|| false).is_err());
    let mut bent = rectangle;
    bent[2][2] = 2.0;
    let bent = curve(bent, true);
    assert!(nurbs_nodes::run(NodeKind::ExactPatch, &[&bent], &|| false).is_err());
}

const L: [[f64; 2]; 6] = [
    [0.0, 0.0],
    [20.0, 0.0],
    [20.0, 10.0],
    [10.0, 10.0],
    [10.0, 20.0],
    [0.0, 20.0],
];

fn rim(side: usize, t: f64) -> Vec3 {
    let a = L[side];
    let b = L[(side + 1) % L.len()];
    Vec3::new(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, 0.0)
}

fn stations(side: usize, ts: &[f64]) -> Result<Vec<Station>, String> {
    if side >= L.len() {
        return Err("invalid fixture side".into());
    }
    Ok(ts
        .iter()
        .map(|&t| Station {
            p: rim(side, t),
            up: Vec3::Z,
            across: None,
            corner: t == 0.0,
            clash: false,
        })
        .collect())
}

fn spec(points: &[Vec3]) -> FillSpec<'_> {
    FillSpec {
        tol: TOL,
        angle_tol: 0.001,
        crown: 0.0,
        points,
    }
}

// Independent bounded sampling and derivative-free local refinement of the returned surface.
// Each result is a witnessed distance (an upper bound on the true minimum), not a certificate
// of global nearest distance, and it does not call the fitter's internal locator.
fn sampled_gap(s: &NurbsSurface, target: Vec3) -> f64 {
    let [[u0, u1], [v0, v1]] = s.domain();
    let distance = |u: f64, v: f64| {
        let p = s
            .eval(
                (u0 + (u1 - u0) * u).clamp(u0, u1),
                (v0 + (v1 - v0) * v).clamp(v0, v1),
            )
            .unwrap();
        assert!(p.is_finite(), "nonfinite final surface");
        p.dist(target)
    };
    let mut best = (f64::INFINITY, 0.0, 0.0);
    for i in 0..=16 {
        for j in 0..=16 {
            let (u, v) = (f64::from(i) / 16.0, f64::from(j) / 16.0);
            let d = distance(u, v);
            if d < best.0 {
                best = (d, u, v);
            }
        }
    }
    let mut step = 1.0 / 16.0;
    for _ in 0..90 {
        let start = best;
        for i in -1..=1 {
            for j in -1..=1 {
                let u = (start.1 + f64::from(i) * step).clamp(0.0, 1.0);
                let v = (start.2 + f64::from(j) * step).clamp(0.0, 1.0);
                let d = distance(u, v);
                if d < best.0 {
                    best = (d, u, v);
                }
            }
        }
        if best.0 == start.0 {
            step *= 0.5;
        }
    }
    best.0
}

#[test]
fn general_fill_rereads_boundary_and_interior_samples_from_final_surface() {
    let planar = [
        Vec3::new(4.0, 5.0, 0.0),
        Vec3::new(15.0, 4.0, 0.0),
        Vec3::new(3.0, 16.0, 0.0),
    ];
    let lifted = [Vec3::new(5.0, 5.0, 3.0)];
    for points in [&planar[..], &lifted[..]] {
        let fit = fill_general(L.len(), &mut stations, &spec(points)).unwrap();
        let mut edge_max = 0.0_f64;
        for side in 0..L.len() {
            // Odd denominator avoids the fit's power-of-two station pattern.
            for j in 0..=13 {
                edge_max = edge_max.max(sampled_gap(&fit.surface, rim(side, f64::from(j) / 13.0)));
            }
        }
        let mut point_max = 0.0_f64;
        let mut squared_sum = 0.0_f64;
        for &p in points {
            let gap = sampled_gap(&fit.surface, p);
            point_max = point_max.max(gap);
            squared_sum += gap * gap;
        }
        let rms = (squared_sum / points.len() as f64).sqrt();
        eprintln!(
            "points={}: independent boundary max={edge_max:e} point max={point_max:e} RMS={rms:e}; reported boundary={:e} point={:e}",
            points.len(),
            fit.deviation,
            fit.point_deviation
        );
        assert!(fit.deviation <= TOL && fit.point_deviation <= TOL);
        // Independent off-station samples may be farther than the fitted stations.
        // This is an explicit regression threshold, not a new production tolerance.
        assert!(
            edge_max <= 5.0 * TOL,
            "off-station boundary gap {edge_max:e}"
        );
        assert!(
            point_max <= 2.0 * TOL,
            "independent point gap {point_max:e}"
        );
    }
}

#[test]
fn over_budget_constraints_are_refused_before_boundary_sampling() {
    // Distinct, finite points inside the L; no malformed coordinates to mask the limit.
    let points: Vec<_> = (0..=MAX_FILL_POINTS)
        .map(|i| Vec3::new(1.0 + 8.0 * i as f64 / MAX_FILL_POINTS as f64, 4.0, 0.0))
        .collect();
    let mut calls = 0;
    let result = fill_general(
        L.len(),
        &mut |side, ts| {
            calls += 1;
            stations(side, ts)
        },
        &spec(&points),
    );
    assert!(result.is_err());
    assert_eq!(calls, 0);
}
