//! Independent numerical regressions for exact planar geometry and NURBS area.
use nodes::surface_kernel::{NurbsSurface, PlaneSurface, Surface};
use std::cell::Cell;
use std::f64::consts::PI;

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "actual {actual:.17e}, expected {expected:.17e}, tolerance {tolerance:.3e}"
    );
}

fn point_near(actual: [f64; 3], expected: [f64; 3], tolerance: f64) {
    for (a, b) in actual.into_iter().zip(expected) {
        near(a, b, tolerance);
    }
}

fn rectangular_nurbs(xs: &[f64], ys: &[f64], ku: Vec<f64>, kv: Vec<f64>) -> Surface {
    let points = xs
        .iter()
        .flat_map(|&x| ys.iter().map(move |&y| [x, y, 0.]))
        .collect();
    Surface::nurbs(
        NurbsSurface::new(
            xs.len(),
            ys.len(),
            1,
            1,
            ku,
            kv,
            points,
            vec![1.; xs.len() * ys.len()],
        )
        .unwrap(),
    )
}

#[test]
fn area_does_not_skip_a_short_knot_span() {
    // The image is the 101-by-1 rectangle, independently of the speed of U.
    // Its first 100 units occupy only 0.001 of the parameter domain.
    let surface = rectangular_nurbs(
        &[0., 100., 101.],
        &[0., 1.],
        vec![0., 0., 0.001, 1., 1.],
        vec![0., 0., 1., 1.],
    );
    for steps in [4, 16, 128] {
        near(surface.area(steps, &|| false).unwrap(), 101., 1e-9);
    }
}

#[test]
fn area_respects_nonunit_domains_and_short_spans_in_both_directions() {
    // A 101-by-51 planar rectangle with unrelated U/V native domains.
    let surface = rectangular_nurbs(
        &[0., 100., 101.],
        &[0., 1., 51.],
        vec![2., 2., 2.000001, 1002., 1002.],
        vec![-30., -30., 9.99999, 10., 10.],
    );
    near(surface.area(32, &|| false).unwrap(), 101. * 51., 1e-6);
}

#[test]
fn area_of_a_rational_cylinder_agrees_with_its_analytic_surface() {
    // Rational quarter-circle pieces, extruded in Z: exact geometry is a
    // radius-5, height-7 cylinder without caps, hence area 2*pi*5*7.
    let surface = Surface::nurbs(NurbsSurface::vase(5., 5., 5., 7.).unwrap());
    let expected = 70. * PI;
    for steps in [4, 16, 64] {
        near(
            surface.area(steps, &|| false).unwrap(),
            expected,
            expected * 1e-6,
        );
    }
}

#[test]
fn area_retains_cancellation_and_input_limits() {
    let surface = Surface::nurbs(NurbsSurface::panel(4., 5., 3.).unwrap());
    for steps in [0, 3, 129, usize::MAX] {
        assert!(surface.area(steps, &|| false).is_err());
    }
    assert!(surface.area(32, &|| true).unwrap_err().contains("停止"));
    let calls = Cell::new(0usize);
    let result = surface.area(128, &|| {
        calls.set(calls.get() + 1);
        calls.get() >= 12
    });
    assert!(result.unwrap_err().contains("停止"));
    assert_eq!(calls.get(), 12);
}

#[test]
fn unresolved_rational_area_must_not_return_a_tiny_false_success() {
    // Every U still covers [0,1], but the extreme permitted weights concentrate
    // almost all area in a very thin parameter layer near U=0. The known image
    // is the unit square. An explicit bounded-convergence error is acceptable;
    // a finite-looking answer many orders below one is not.
    let surface = Surface::nurbs(
        NurbsSurface::new(
            2,
            2,
            1,
            1,
            vec![0., 0., 1., 1.],
            vec![0., 0., 1., 1.],
            vec![[0., 0., 0.], [0., 1., 0.], [1., 0., 0.], [1., 1., 0.]],
            vec![1e-6, 1e-6, 1e6, 1e6],
        )
        .unwrap(),
    );
    match surface.area(128, &|| false) {
        Ok(area) => near(area, 1., 1e-6),
        Err(message) => assert!(message.contains("収束") || message.contains("上限")),
    }
}

#[test]
fn translated_rational_area_must_not_silently_drop_a_whole_cell() {
    // The exact image is a translated 2-by-1 rectangle. The first knot cell
    // has an extreme rational parameterization; a large world offset used to
    // cancel all its sampled derivatives to zero and silently remove its area.
    let p = 16777216.; // 2^24: all coordinates and weights are exact binary values.
    let surface = Surface::nurbs(
        NurbsSurface::new(
            3,
            2,
            1,
            1,
            vec![0., 0., 0.5, 1., 1.],
            vec![0., 0., 1., 1.],
            vec![
                [p, 0., 0.],
                [p, 1., 0.],
                [p + 1., 0., 0.],
                [p + 1., 1., 0.],
                [p + 2., 0., 0.],
                [p + 2., 1., 0.],
            ],
            vec![
                524288.,
                524288.,
                1. / 524288.,
                1. / 524288.,
                1. / 524288.,
                1. / 524288.,
            ],
        )
        .unwrap(),
    );
    match surface.area(128, &|| false) {
        Ok(area) => near(area, 2., 2e-6),
        Err(message) => assert!(message.contains("収束") || message.contains("上限")),
    }
}

#[test]
fn rational_first_and_second_derivatives_are_translation_invariant() {
    // x=P+2u/(1+u), y=P+v, z=P. Analytic normalized derivatives at u=1/2
    // are dx/du=8/9 and d2x/du2=-32/27, independent of the world offset.
    let p = 16777216.;
    let n = NurbsSurface::new(
        2,
        2,
        1,
        1,
        vec![0., 0., 1., 1.],
        vec![0., 0., 1., 1.],
        vec![
            [p, p, p],
            [p, p + 1., p],
            [p + 1., p, p],
            [p + 1., p + 1., p],
        ],
        vec![1., 1., 2., 2.],
    )
    .unwrap();
    let sample = n.evaluate(0.5, 0.25).unwrap();
    let jet = n.derivatives2(0.5, 0.25, &|| false).unwrap();
    for first in [sample, jet.first] {
        point_near(first.point, [p + 2. / 3., p + 0.25, p], 4e-9);
        point_near(first.du, [8. / 9., 0., 0.], 2e-14);
        point_near(first.dv, [0., 1., 0.], 2e-14);
    }
    point_near(jet.duu, [-32. / 27., 0., 0.], 2e-14);
    point_near(jet.duv, [0.; 3], 2e-14);
    point_near(jet.dvv, [0.; 3], 2e-14);
}

#[test]
fn closest_point_keeps_an_interior_point_on_a_skew_plane() {
    let plane = PlaneSurface::new([0.; 3], [1e8, 0., 0.], [1e8, 1., 0.]).unwrap();
    point_near(plane.closest([1e8, 0.5, 0.]).unwrap(), [1e8, 0.5, 0.], 1e-8);
    point_near(plane.closest([1e8, 0.5, 7.]).unwrap(), [1e8, 0.5, 0.], 1e-8);
    // A large normal distance must not hide the smaller in-plane differences
    // between an interior projection and an edge in squared-distance rounding.
    point_near(
        plane.closest([1e8, 0.5, 1e8]).unwrap(),
        [1e8, 0.5, 0.],
        1e-8,
    );
}

#[test]
fn closest_point_keeps_the_four_constrained_edge_candidates() {
    let plane = PlaneSurface::new([0.; 3], [1e8, 0., 0.], [1e8, 1., 0.]).unwrap();
    for (query, expected) in [
        ([5e7, -0.25, 3.], [5e7, 0., 0.]),
        ([1.5e8, 1.25, -2.], [1.5e8, 1., 0.]),
        ([1.5e8, 1.25, 1e8], [1.5e8, 1., 0.]),
        ([-1., 0., 0.], [0., 0., 0.]),
        ([2e8 + 1., 1., 0.], [2e8, 1., 0.]),
    ] {
        point_near(plane.closest(query).unwrap(), expected, 1e-8);
    }
}

#[test]
fn closest_point_handles_opposite_axes_translation_and_rotated_frames() {
    let plane = PlaneSurface::new([100., 200., 300.], [1e8, 0., 0.], [-1e8, 1., 0.]).unwrap();
    point_near(
        plane.closest([100., 200.5, 305.]).unwrap(),
        [100., 200.5, 300.],
        1e-8,
    );
    let rotated = PlaneSurface::new([0.; 3], [6e7, 8e7, 0.], [6e7, 8e7, 1.]).unwrap();
    point_near(
        rotated.closest([6e7 + 4., 8e7 - 3., 0.75]).unwrap(),
        [6e7, 8e7, 0.75],
        3e-8,
    );
    assert!(rotated.closest([f64::NAN, 0., 0.]).is_err());
    assert!(rotated.closest([f64::INFINITY, 0., 0.]).is_err());
}

#[test]
fn closest_point_preserves_small_cross_products_of_large_skew_axes() {
    // All fixture values are exactly representable in f64. In exact rational
    // arithmetic u x v = [150000014.5, 50000009.5, -200000010]. The query is
    // target + (u x v)/2, so its independent orthogonal projection is target.
    let plane = PlaneSurface::new(
        [0.; 3],
        [100000003., 100000007., 100000011.],
        [100000004., 100000006., 100000011.5],
    )
    .unwrap();
    point_near(
        plane.closest([175000010.75, 125000011.25, 6.25]).unwrap(),
        [100000003.5, 100000006.5, 100000011.25],
        6e-8,
    );
    let cross: [f64; 3] = [150000014.5, 50000009.5, -200000010.];
    let area = cross.iter().map(|x| x * x).sum::<f64>().sqrt();
    near(plane.area(), area, area * 2e-15);
    point_near(
        plane.evaluate(0.5, 0.5).unwrap().normal().unwrap(),
        cross.map(|x| x / area),
        2e-15,
    );
}

/// Regression tests moved from fair_local_energy.rs.
mod fair_local_energy {
    use solidcraft_kernel::{FairOptions, fair_curve};

    #[test]
    fn cubic_fairing_is_invariant_to_a_large_cad_world_origin() {
        let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let opts = FairOptions {
            iterations: 3,
            ..FairOptions::default()
        };
        // C(t)=(30t,0,3ht(1-t)), so ∫|C''|²dt = 36h². All input positions
        // (including h) are exactly representable after applying these origins.
        let h = 0.03125;
        for origin in [
            [0.0, 0.0, 0.0],
            [1_048_576.0, -1_048_576.0, 1_048_576.0],
            [-16_777_216.0, 8_388_608.0, 16_777_216.0],
        ] {
            let ctrl = std::array::from_fn::<_, 4, _>(|i| {
                [
                    origin[0] + 10.0 * i as f64,
                    origin[1],
                    origin[2] + if i == 1 || i == 2 { h } else { 0.0 },
                ]
            });
            let out = fair_curve(3, &knots, &ctrl, &opts).unwrap();
            eprintln!("{origin:?}: {:?}", out.report);
            assert!(
                (out.report.energy_before - 36.0 * h * h).abs() < 1e-8,
                "input energy"
            );
            assert!(
                out.report.energy_after < 1e-8,
                "full step should straighten the curve"
            );
            assert!((out.report.movement - h).abs() < 1e-8);
            assert!(out.report.steps >= 1);
            assert_eq!([out.ctrl[0], out.ctrl[3]], [ctrl[0], ctrl[3]]);
            for i in [1, 2] {
                assert!((out.ctrl[i][0] - ctrl[i][0]).abs() <= 1e-8);
                assert!((out.ctrl[i][1] - origin[1]).abs() <= 1e-8);
                assert!((out.ctrl[i][2] - origin[2]).abs() <= 1e-8);
            }
        }
    }

    #[test]
    fn bicubic_fairing_is_invariant_to_a_large_cad_world_origin() {
        use solidcraft_geom::Grid;
        use solidcraft_kernel::fair_net;

        let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let opts = FairOptions {
            iterations: 3,
            ..FairOptions::default()
        };
        let h = 0.03125;
        // P(u,v)=(30u, 15v, 9hu(1-u)v(1-v)). Integrating the thin-plate energy
        // gives h²(2·18²/30 + 2·9²/9) = 39.6h².
        for origin in [
            [0.0, 0.0, 0.0],
            [1_048_576.0, -1_048_576.0, 1_048_576.0],
            [-16_777_216.0, 8_388_608.0, 16_777_216.0],
        ] {
            let ctrl = Grid::from_fn([4, 4], |i, j| {
                let interior = (1..=2).contains(&i) && (1..=2).contains(&j);
                [
                    origin[0] + 10.0 * i as f64,
                    origin[1] + 5.0 * j as f64,
                    origin[2] + if interior { h } else { 0.0 },
                ]
            })
            .unwrap();
            let out = fair_net([3, 3], [&knots, &knots], &ctrl, &opts).unwrap();
            eprintln!("{origin:?}: {:?}", out.report);
            assert!(
                (out.report.energy_before - 39.6 * h * h).abs() < 1e-8,
                "input energy"
            );
            assert!(
                out.report.energy_after < 1e-8,
                "full step should flatten the patch"
            );
            assert!((out.report.movement - h).abs() < 1e-8);
            assert!(out.report.steps >= 1);
            for (at, (old, new)) in ctrl.cells().iter().zip(out.ctrl.cells()).enumerate() {
                if (1..=2).contains(&(at / 4)) && (1..=2).contains(&(at % 4)) {
                    assert!((new[0] - old[0]).abs() < 1e-8);
                    assert!((new[1] - old[1]).abs() < 1e-8);
                    assert!((new[2] - origin[2]).abs() < 1e-8);
                } else {
                    assert_eq!(old, new);
                }
            }
        }
    }
}

/// Regression tests moved from offset_parameter_scale.rs.
mod offset_parameter_scale {
    // The same exact NURBS surface with a different UV unit has the same fold radius.
    use solidcraft_geom::{Vec3, bspline::NurbsSurface, tspline::TSpline};
    use solidcraft_kernel::{Body, KernelError, offset_surface, tspline_sheet};

    fn parabola_sheet(u_span: f64) -> Body {
        // Cubic degree elevation of z=x², x∈[-1,1], extruded 1 mm in Y.
        let mut pts = Vec::new();
        for y in [0.0, 1.0] {
            for (x, z) in [
                (-1.0, 1.0),
                (-1.0 / 3.0, -1.0 / 3.0),
                (1.0 / 3.0, -1.0 / 3.0),
                (1.0, 1.0),
            ] {
                pts.push(Vec3::new(x, y, z));
            }
        }
        let u = vec![0.0, 0.0, 0.0, 0.0, u_span, u_span, u_span, u_span];
        let v = vec![0.0, 0.0, 1.0, 1.0];
        let surface = NurbsSurface::new([3, 1], [u, v], &pts, &[1.0; 8]).unwrap();
        tspline_sheet(&TSpline::from_nurbs(&surface).unwrap()).unwrap()
    }

    #[test]
    fn a_fold_between_grid_lines_is_visible_on_a_trim_curve() {
        // S=(x,3v,x²), x=-2.75+6u. The signed radius is (1+4x²)^(3/2)/2.
        // The 12-interval grid misses x=0 at u=11/24: even its nearest
        // samples have R=.69877 mm. The trim at u=7/16 has R=.54760 mm.
        let lo = -2.75;
        let mut pts = Vec::new();
        for y in [0., 3.] {
            for i in 0..4 {
                let i = f64::from(i);
                pts.push(Vec3::new(
                    lo + 2. * i,
                    y,
                    lo * lo + 4. * lo * i + 6. * i * (i - 1.),
                ));
            }
        }
        for span in [1., 1e10] {
            let u = vec![0., 0., 0., 0., span, span, span, span];
            let v = vec![0., 0., 1., 1.];
            let surface = NurbsSurface::new([3, 1], [u, v], &pts, &[1.; 8]).unwrap();
            let sheet = tspline_sheet(&TSpline::from_nurbs(&surface).unwrap()).unwrap();
            let reversed = solidcraft_kernel::reverse_faces(&sheet, &[]).unwrap();
            for (body, sign) in [(&sheet, 1.), (&reversed, -1.)] {
                // .52 still folds, but it is below .95 * .54760. A rejection
                // based on only the nearest 1/16 sample would miss it.
                for distance in [0.6, 0.52] {
                    assert!(matches!(
                        offset_surface(body, &[0], sign * distance, 0.01),
                        Err(KernelError::Invalid(reason)) if reason.contains("fold")
                    ));
                }
                if span == 1.0 {
                    for distance in [0.47, -0.6] {
                        let out = offset_surface(body, &[0], sign * distance, 0.01).unwrap();
                        assert!(out.is_surface() && out.face_count() == 1);
                    }
                }
            }
        }
    }

    fn bowl(u_span: f64) -> Body {
        // S(u,v) = (x,y,x² + y²/2), x=-11/4+6u/u_span, y=-11/4+6v.
        // Bernstein elevation to bicubic, unit weights. At normalized u=v=11/24,
        // both first height derivatives vanish. k=(2,1), i.e. R=(.5,1) mm.
        let lo = -2.75;
        let square = |i: f64| lo * lo + 4. * lo * i + 6. * i * (i - 1.);
        let mut pts = Vec::new();
        for j in 0..4 {
            let j = f64::from(j);
            for i in 0..4 {
                let i = f64::from(i);
                pts.push(Vec3::new(
                    lo + 2. * i,
                    lo + 2. * j,
                    square(i) + 0.5 * square(j),
                ));
            }
        }
        let knots = |s| vec![0., 0., 0., 0., s, s, s, s];
        let s = NurbsSurface::new([3, 3], [knots(u_span), knots(1.)], &pts, &[1.; 16]).unwrap();
        let jet = s.eval_partials(u_span * 11. / 24., 11. / 24., 2).unwrap();
        assert!(jet[0][0].dist(Vec3::ZERO) < 1e-12);
        assert!((jet[2][0].z / jet[1][0].x.powi(2) - 2.).abs() < 1e-12);
        assert!((jet[0][2].z / jet[0][1].y.powi(2) - 1.).abs() < 1e-12);
        tspline_sheet(&TSpline::from_nurbs(&s).unwrap()).unwrap()
    }

    #[test]
    fn a_bowl_can_fold_away_from_all_four_trims() {
        // The closest of the 13 x 13 grid points has R=.69634 mm and
        // all trims R>=1.46 mm. Only the interior has a .5 mm focal radius.
        for span in [1., 1e10] {
            let sheet = bowl(span);
            let reversed = solidcraft_kernel::reverse_faces(&sheet, &[]).unwrap();
            for (body, sign) in [(&sheet, 1.), (&reversed, -1.)] {
                for distance in [0.52, 0.60] {
                    assert!(matches!(
                        offset_surface(body, &[0], sign * distance, 0.01),
                        Err(KernelError::Invalid(msg)) if msg.contains("0.5000 mm") && msg.contains("fold")
                    ));
                }
            }
            if span == 1. {
                for distance in [0.47, -0.60] {
                    let out = offset_surface(&sheet, &[0], distance, 0.01).unwrap();
                    assert!(out.is_surface() && out.face_count() == 1);
                }
            }
        }
    }

    #[test]
    fn an_excluded_bowl_center_is_not_an_interior_fold_witness() {
        use solidcraft_geom::Plane;
        use solidcraft_kernel::{SplitTool, trim};
        let sheet = bowl(1.);
        // Keep z=x²+y²/2 >= 1, so 4x²+y² >= 2, k_max <= 2/sqrt(3).
        // The old bounding box still includes the excluded .5 mm focus.
        let tool = SplitTool::Plane(Plane {
            origin: Vec3::Z,
            ..Plane::XY
        });
        let outer = trim(&sheet, &tool, Vec3::new(2., 0., 4.)).unwrap();
        for body in [&outer, &offset_surface(&outer, &[0], 0.60, 0.01).unwrap()] {
            assert!(body.is_surface() && body.face_count() == 1);
            let (topo, _) = body.inspection_topology().unwrap();
            assert_eq!(topo.shells[0].faces[0].loops.len(), 2);
        }
    }

    #[test]
    fn a_slow_u_parameter_does_not_hide_a_real_fold() {
        for span in [1.0, 1e10] {
            let b = parabola_sheet(span);
            assert!(b.is_surface() && b.face_count() == 1);
            // At x=0 the concave curvature is 2/mm, so +0.6 goes past its 0.5 mm centre.
            match offset_surface(&b, &[0], 0.6, 0.01) {
                Err(KernelError::Invalid(reason))
                    if reason.contains("0.5000 mm") && reason.contains("fold") => {}
                Ok(_) => panic!("accepted a folded surface with U span {span:e}"),
                Err(other) => panic!("wrong failure with U span {span:e}: {other}"),
            }
        }
    }

    #[test]
    fn an_offset_on_the_clear_side_or_within_the_radius_still_succeeds() {
        for span in [1.0, 1e10] {
            let b = parabola_sheet(span);
            for d in [0.2, -0.6] {
                let out = offset_surface(&b, &[0], d, 0.01).unwrap();
                assert!(out.is_surface() && out.face_count() == 1);
            }
        }
    }
}

/// The closed z=1 section x²+y²/2=1 lies strictly inside the same bowl for
/// both charts. For q=1, polynomial extension also maps -5-t to the point
/// at t: an excellent 3D residual alone cannot certify a boundary UV.
#[test]
fn closed_trim_survives_a_nonlinear_bowl_chart() {
    use solidcraft_geom::{Plane, Vec3, bspline::NurbsSurface, tspline::TSpline};
    use solidcraft_kernel::{SplitTool, reverse_faces, trim, tspline_sheet};
    // Degree-five Bernstein coefficients of x=-11/4+(6-q)t+qt² and x².
    let axis = |i: usize, q: f64| {
        let (lo, m) = (-2.75, 6. - q);
        let b = |j| (0..j).fold(1., |r, k| r * (i.saturating_sub(k) as f64 / (5 - k) as f64));
        (
            lo + m * b(1) + q * b(2),
            lo * lo
                + 2. * lo * m * b(1)
                + (m * m + 2. * lo * q) * b(2)
                + 2. * m * q * b(3)
                + q * q * b(4),
        )
    };
    let tool = SplitTool::Plane(Plane {
        origin: Vec3::Z,
        ..Plane::XY
    });
    for q in [0., 1.] {
        let mut pts = Vec::new();
        for j in 0..6 {
            let (y, y2) = axis(j, q);
            for i in 0..6 {
                let (x, x2) = axis(i, q);
                pts.push(Vec3::new(x, y, x2 + 0.5 * y2));
            }
        }
        let k = vec![0., 0., 0., 0., 0., 0., 1., 1., 1., 1., 1., 1.];
        let s = NurbsSurface::new([5, 5], [k.clone(), k], &pts, &[1.; 36]).unwrap();
        let t = if q == 0. { 11. / 24. } else { 0.5 };
        assert!(s.eval_partials(t, t, 0).unwrap()[0][0].dist(Vec3::ZERO) < 1e-12);
        let sheet = tspline_sheet(&TSpline::from_nurbs(&s).unwrap()).unwrap();
        let reversed = reverse_faces(&sheet, &[]).unwrap();
        for (body, keep, outer) in [
            (&sheet, Vec3::new(2., 0., 4.), true),
            (&reversed, Vec3::ZERO, false),
        ] {
            let cut = trim(body, &tool, keep).unwrap();
            assert!(cut.is_surface() && cut.face_count() == 1);
            let (topo, _) = cut.inspection_topology().unwrap();
            let sh = &topo.shells[0];
            let f = &sh.faces[0];
            assert_eq!(f.forward, outer);
            assert_eq!(f.loops.len(), if outer { 2 } else { 1 });
            let edge = sh
                .edges
                .iter()
                .find(|e| e.vertices[0] == e.vertices[1])
                .unwrap();
            let [x, y, z] = sh.vertices[edge.vertices[0] as usize];
            assert!((z - 1.).abs() < 1e-9 && (x * x + 0.5 * y * y - 1.).abs() < 1e-9);
        }
    }
}
