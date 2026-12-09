//! NODES Ω01: compare the adapted Monstertruck basis window with the unchanged
//! dense truck 0.5 evaluator, including repeated knots and rational geometry.
use truck_modeling as mt;
use truck_modeling::ParametricCurve;

fn parameters() -> [f64; 9] {
    [-0.1, 0.0, 0.1, 0.25, 0.5, 0.75, 0.99, 1.0, 1.1]
}

fn repeated_knots() -> mt::KnotVec {
    mt::KnotVec::from(vec![0.0, 0.0, 0.0, 0.0, 0.25, 0.5, 0.5, 0.75, 1.0, 1.0, 1.0, 1.0])
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() <= 1e-12 * expected.abs().max(1.0), "{actual} != {expected}");
}

#[test]
fn sparse_window_reconstructs_dense_basis() {
    for knots in [repeated_knots(), mt::KnotVec::uniform_knot(3, 200), mt::KnotVec::from(vec![0.0, 0.1, 0.1000001, 0.4, 0.8, 1.0])] {
        for degree in 0..=4 {
            for t in parameters() {
                let dense = knots.bspline_basis_functions(degree, t);
                let (start, window) = knots.try_bspline_basis_window(degree, t).unwrap();
                assert!(window.len() <= degree + 1);
                let mut rebuilt = vec![0.0; dense.len()];
                rebuilt[start..start + window.len()].copy_from_slice(&window);
                assert_eq!(rebuilt, dense, "degree={degree}, parameter={t}");
            }
        }
    }
}

#[test]
fn degree_three_large_window_has_four_values() {
    let knots = mt::KnotVec::uniform_knot(3, 10_000);
    let (start, window) = knots.try_bspline_basis_window(3, 0.63).unwrap();
    assert!(start > 6_000);
    assert_eq!(window.len(), 4);
    close(window.iter().sum(), 1.0);
}

#[test]
fn maximum_points_matches_dense_scan() {
    let knots = repeated_knots();
    let degree = 3;
    let count = knots.len() - degree - 1;
    let mut expected = vec![0.0; count];
    let mut maxima = vec![0.0; count];
    for sample in 1..100 {
        let t = f64::from(sample) / 100.0;
        for (i, value) in knots.bspline_basis_functions(degree, t).into_iter().enumerate() {
            if maxima[i] < value {
                maxima[i] = value;
                expected[i] = t;
            }
        }
    }
    assert_eq!(knots.maximum_points(degree), expected);
}

#[test]
fn bspline_curve_positions_match_dense_weighted_sum() {
    let knots = repeated_knots();
    let points: Vec<_> = (0..knots.len() - 4)
        .map(|i| {
            let x = i as f64;
            mt::Point3::new(x, x * x, -2.0 * x)
        })
        .collect();
    let curve = mt::BSplineCurve::new(knots.clone(), points.clone());
    for t in parameters() {
        let basis = knots.bspline_basis_functions(3, t);
        let expected = points.iter().zip(basis).fold([0.0; 3], |mut sum, (p, b)| {
            sum[0] += p.x * b;
            sum[1] += p.y * b;
            sum[2] += p.z * b;
            sum
        });
        let actual = curve.subs(t);
        for (actual, expected) in [actual.x, actual.y, actual.z].into_iter().zip(expected) {
            close(actual, expected);
        }
    }
}

#[test]
fn rational_surface_positions_match_dense_homogeneous_sum() {
    let ku = repeated_knots();
    let kv = mt::KnotVec::uniform_knot(2, 7);
    let rows: Vec<Vec<_>> = (0..ku.len() - 4)
        .map(|i| {
            (0..kv.len() - 3)
                .map(|j| {
                    let x = i as f64;
                    let y = j as f64;
                    let w = 1.0 + 0.125 * ((i + j) % 5) as f64;
                    mt::Vector4::new(x * w, y * w, x * y * w, w)
                })
                .collect()
        })
        .collect();
    let surface = mt::NurbsSurface::new(mt::BSplineSurface::new((ku.clone(), kv.clone()), rows.clone()));
    for u in parameters() {
        for v in parameters() {
            let bu = ku.bspline_basis_functions(3, u);
            let bv = kv.bspline_basis_functions(2, v);
            let mut sum = [0.0; 4];
            for (row, a) in rows.iter().zip(bu) {
                for (p, b) in row.iter().zip(&bv) {
                    let weight = a * b;
                    sum[0] += p.x * weight;
                    sum[1] += p.y * weight;
                    sum[2] += p.z * weight;
                    sum[3] += p.w * weight;
                }
            }
            if sum[3].abs() > 1e-10 {
                let actual = surface.subs(u, v);
                close(actual.x, sum[0] / sum[3]);
                close(actual.y, sum[1] / sum[3]);
                close(actual.z, sum[2] / sum[3]);
            }
        }
    }
}

#[test]
fn rational_quadratic_quarter_circle() {
    let w = 0.5_f64.sqrt();
    let c = mt::NurbsCurve::new(mt::BSplineCurve::new(
        mt::KnotVec::bezier_knot(2),
        vec![mt::Vector4::new(1.0, 0.0, 0.0, 1.0), mt::Vector4::new(w, w, 0.0, w), mt::Vector4::new(0.0, 1.0, 0.0, 1.0)],
    ));
    for i in 0..=100 {
        let p = c.subs(f64::from(i) / 100.0);
        close(p.x * p.x + p.y * p.y, 1.0);
        close(p.z, 0.0);
    }
}

// Regression: a click on a long straight edge picks that edge, not a nearby hole.
mod straight_edge_pick {
    use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
    use solidcraft_kernel::{Body, chain, measure, patch_edges, patch_region};
    use truck_modeling as mt;

    fn sheet() -> Body {
        let p = Vec2::new;
        let outer = Loop2::polygon(&[p(0., 0.), p(1024., 0.), p(1024., 64.), p(0., 64.)]);
        let hole = Loop2::polygon(&[p(16., 1.), p(16., 32.), p(1008., 32.), p(1008., 1.)]);
        patch_region(&Plane::XY, &Region2 { outer, holes: vec![hole] }).unwrap()
    }

    #[test]
    fn patches_the_picked_outer_loop_when_the_hole_has_a_closer_sample() {
        let sheet = sheet();
        for x in [16., 32., 1008.] {
            let picks = [Vec3::new(x, 0., 0.), Vec3::new(1024., 16., 0.), Vec3::new(512., 64., 0.), Vec3::new(0., 32., 0.)];
            let patch = patch_edges(&sheet, &picks).unwrap();
            assert_eq!(patch.face_count(), 1);
            let area = measure(&patch).unwrap().area;
            assert!((area - 1024. * 64.).abs() < 1e-8, "{area}");
        }
    }

    #[test]
    fn straight_picking_clamps_to_endpoints_and_leaves_arc_picking_available() {
        let sheet = sheet();
        assert!(chain(&sheet, &[Vec3::new(-70., 0., 0.)]).is_err());
        // A direct pick on the lower hole edge must still select it.
        let inn = chain(&sheet, &[Vec3::new(512., 1., 0.)]).unwrap();
        assert_eq!(inn.len(), 1);
        assert_eq!(inn[0].front().point().y, 1.);
        assert_eq!(inn[0].back().point().y, 1.);
        let circle = patch_region(&Plane::XY, &Region2 { outer: Loop2::circle(Vec2::ZERO, 10.), holes: vec![] }).unwrap();
        let arc = chain(&circle, &[Vec3::new(0., 10., 0.)]).unwrap();
        assert_eq!(arc.len(), 1);
        assert!(!matches!(arc[0].curve(), mt::Curve::Line(_)));
    }
}
