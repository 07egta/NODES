use nodes::surface_development::{
    AnalyticDevelopment, DevelopmentMode, DevelopmentOptions, develop,
};
use nodes::surface_kernel::{NurbsSurface, PlaneSurface, Surface};
use std::f64::consts::{PI, TAU};

fn near(a: f64, b: f64, tolerance: f64) {
    assert!(
        (a - b).abs() <= tolerance,
        "actual={a}, expected={b}, tolerance={tolerance}"
    );
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[test]
fn arbitrary_skew_plane_preserves_metric_and_marks() {
    let s = Surface::from_plane(
        PlaneSurface::new([100., -20., 40.], [3., 4., 0.], [3., 4., 12.]).unwrap(),
    );
    let d = develop(&s, DevelopmentOptions::default(), &|| false).unwrap();
    assert_eq!(d.mode(), DevelopmentMode::Exact);
    near(d.continuous_area.unwrap(), 60., 1e-12);
    near(d.distortion.flat_triangle_area, 60., 1e-10);
    near(d.distortion.rms_edge_strain, 0., 1e-12);
    let p = d.map_uv([0.5, 0.25]).unwrap();
    near(p[0], 3.75, 1e-12);
    near(p[1], 3., 1e-12);
    let boundary = d.boundary();
    assert_eq!(boundary.first(), boundary.last());
    assert!(d.mesh().vertices.iter().all(|p| p[2] == 0.));
}

#[test]
fn cylinder_cut_keeps_both_seam_sides_and_true_circumference() {
    let s = Surface::frustum(10., 10., 20.).unwrap();
    let d = develop(&s, DevelopmentOptions::default(), &|| false).unwrap();
    near(d.continuous_area.unwrap(), 400. * PI, 1e-10);
    near(d.distortion.flat_triangle_area, 400. * PI, 1e-9);
    near(d.distortion.max_edge_compression, 0., 1e-11);
    near(d.distortion.max_edge_stretch, 0., 1e-11);
    let marks = d
        .map_uv_polyline(&[[0., 0.5], [0.25, 0.5], [1., 0.5]], &|| false)
        .unwrap();
    near(distance(marks[0], marks[2]), 10. * TAU, 1e-12);
    near(distance(marks[0], marks[1]), 5. * PI, 1e-12);
    near(marks[2][1], 10., 1e-12);
    assert_eq!(d.mesh().vertices.len(), 33 * 17);
    assert_eq!(d.mesh().triangles.len(), 32 * 16 * 2);
}

#[test]
fn frustum_analytic_area_and_sampled_chord_error_are_distinct() {
    for (r0, r1) in [(4., 7.), (7., 4.)] {
        let s = Surface::frustum(r0, r1, 4.).unwrap();
        let o = DevelopmentOptions {
            u_segments: 64,
            v_segments: 16,
            ..DevelopmentOptions::default()
        };
        let d = develop(&s, o, &|| false).unwrap();
        // Independent area formula: pi * (r0+r1) * slant height.
        near(d.continuous_area.unwrap(), 55. * PI, 1e-10);
        near(d.distortion.source_area_estimate, 55. * PI, 1e-9);
        assert!(d.distortion.relative_area_change < 0.);
        assert!(d.distortion.relative_area_change.abs() < 0.003);
        // A ruling is a straight segment in the source and the exact map.
        for u in [0., 0.25, 0.8, 1.] {
            let a = d.map_uv([u, 0.]).unwrap();
            let b = d.map_uv([u, 1.]).unwrap();
            near(distance(a, b), 5., 1e-11);
        }
    }
}

#[test]
fn ideal_cone_apex_and_sector_oracle() {
    let m = AnalyticDevelopment::frustum(3., 0., 4.).unwrap();
    near(m.area([0., 1.], [0., 1.]).unwrap(), 15. * PI, 1e-12);
    let apex = m.map([0., 1.]).unwrap();
    for u in [0., 0.17, 0.5, 1.] {
        near(distance(apex, m.map([u, 1.]).unwrap()), 0., 1e-12);
        near(distance(apex, m.map([u, 0.]).unwrap()), 5., 1e-12);
        near(distance(apex, m.map([u, 0.75]).unwrap()), 1.25, 1e-12);
    }
    let a = m.map([0., 0.]).unwrap();
    let b = m.map([1., 0.]).unwrap();
    near(distance(a, b), 10. * (3. * PI / 5.).sin(), 1e-12);
}

#[test]
fn near_cylinder_has_no_huge_sector_center_cancellation() {
    let m = AnalyticDevelopment::frustum(10_000., 10_000. + 1e-8, 25.).unwrap();
    let p = m.map([0.75, 0.5]).unwrap();
    near(p[0], TAU * 7500., 1e-6);
    near(p[1], 12.5, 1e-3);
}

#[test]
fn strict_mode_rejects_double_curvature_and_sphere_poles_need_a_cut() {
    let s = Surface::sphere(10.).unwrap();
    assert!(develop(&s, DevelopmentOptions::default(), &|| false).is_err());
    let o = DevelopmentOptions {
        mode: DevelopmentMode::Approximate,
        ..DevelopmentOptions::default()
    };
    assert!(develop(&s, o, &|| false).is_err());
}

#[test]
fn sphere_patch_reports_distortion_and_optimization_reduces_edge_strain() {
    let s = Surface::sphere(10.).unwrap();
    let o = DevelopmentOptions {
        mode: DevelopmentMode::Approximate,
        u: [0.1, 0.4],
        v: [0.2, 0.8],
        u_segments: 16,
        v_segments: 16,
        iterations: 1,
        ..DevelopmentOptions::default()
    };
    let initial = develop(&s, o, &|| false).unwrap();
    let d = develop(
        &s,
        DevelopmentOptions {
            iterations: 100,
            ..o
        },
        &|| false,
    )
    .unwrap();
    assert_eq!(d.mode(), DevelopmentMode::Approximate);
    assert!(d.continuous_area.is_none());
    let expected = TAU * 0.3 * 100. * 2. * (0.3 * PI).sin();
    near(d.distortion.source_area_estimate, expected, expected * 1e-4);
    assert!(d.distortion.rms_edge_strain > 1e-4);
    assert!(d.distortion.rms_edge_strain <= initial.distortion.rms_edge_strain + 1e-12);
    // Marks coincide with grid vertices, and off-domain marks are refused.
    let p = d.map_uv([0.1, 0.2]).unwrap();
    near(distance(p, [0., 0.]), 0., 1e-12);
    let p = d.map_uv([0.4, 0.8]).unwrap();
    let last = d.mesh().vertices[d.mesh().vertices.len() - 1];
    near(distance(p, [last[0], last[1]]), 0., 1e-12);
    assert!(d.map_uv([0.5, 0.5]).is_err());
    for &[a, b, c] in &d.mesh().triangles {
        let [a, b, c] = [a, b, c].map(|i| d.mesh().vertices[i as usize]);
        let signed = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        assert!(signed > 0.);
    }
}

#[test]
fn saddle_nurbs_uses_approximate_mode_and_barycentric_marks() {
    let s = Surface::nurbs(
        NurbsSurface::bilinear(
            [-10., -10., 5.],
            [-10., 10., -5.],
            [10., -10., -5.],
            [10., 10., 5.],
        )
        .unwrap(),
    );
    assert!(develop(&s, DevelopmentOptions::default(), &|| false).is_err());
    let o = DevelopmentOptions {
        mode: DevelopmentMode::Approximate,
        u_segments: 8,
        v_segments: 8,
        iterations: 80,
        ..DevelopmentOptions::default()
    };
    let d = develop(&s, o, &|| false).unwrap();
    assert!(d.distortion.source_area_estimate > 400.);
    assert!(d.distortion.rms_edge_strain > 0.);
    let p = d.map_uv([0.5 / 8., 0.25 / 8.]).unwrap();
    let expected: [f64; 2] = std::array::from_fn(|k| {
        d.mesh().vertices[0][k] * 0.5
            + d.mesh().vertices[1][k] * 0.25
            + d.mesh().vertices[10][k] * 0.25
    });
    near(distance(p, expected), 0., 1e-12);
}

#[test]
fn invalid_settings_and_cancel_are_not_success() {
    let s = Surface::plane(10., 10.).unwrap();
    let o = DevelopmentOptions::default();
    assert!(develop(&s, o, &|| true).is_err());
    assert!(
        develop(
            &s,
            DevelopmentOptions {
                u: [0.5, 0.5],
                ..o
            },
            &|| false
        )
        .is_err()
    );
    assert!(
        develop(
            &s,
            DevelopmentOptions {
                stretch_weight: f64::NAN,
                ..o
            },
            &|| false
        )
        .is_err()
    );
    let d = develop(&s, o, &|| false).unwrap();
    assert!(d.map_uv([f64::NAN, 0.]).is_err());
    assert!(d.map_uv_polyline(&[[0., 0.]], &|| true).is_err());
}
