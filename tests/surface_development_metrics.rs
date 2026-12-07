use nodes::surface_development_metrics::audit_surface_metric;
use nodes::surface_kernel::{NurbsSurface, PlaneSurface, Surface};
use std::f64::consts::{PI, TAU};

const UV: [[f64; 2]; 4] = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
const TRIANGLES: [[usize; 3]; 2] = [[0, 1, 2], [0, 2, 3]];

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected} (tolerance {tolerance})"
    );
}

#[test]
fn skew_plane_exact_intrinsic_metric() {
    let surface = Surface::from_plane(
        PlaneSurface::new([100., -20., 40.], [3., 4., 0.], [3., 4., 12.]).unwrap(),
    );
    let flat = [[0., 0.], [5., 0.], [10., 12.], [5., 12.]];
    let audit = audit_surface_metric(&surface, &UV, &flat, &TRIANGLES, &|| false).unwrap();
    near(audit.source_area_estimate, 60., 1e-12);
    near(audit.flat_area, 60., 1e-12);
    near(audit.rms_edge_strain, 0., 1e-12);
    assert_eq!(audit.edges.len(), 5);
    assert_eq!(audit.edges.iter().filter(|e| e.boundary).count(), 4);
    near(audit.max_relative_area_quadrature_difference, 0., 1e-12);
}

#[test]
fn full_cylinder_seam_measures_arc_not_zero_chord() {
    let r = 10.;
    let h = 20.;
    let surface = Surface::frustum(r, r, h).unwrap();
    let w = TAU * r;
    let flat = [[0., 0.], [w, 0.], [w, h], [0., h]];
    let audit = audit_surface_metric(&surface, &UV, &flat, &TRIANGLES, &|| false).unwrap();
    near(audit.source_area_estimate, 400. * PI, 1e-9);
    near(audit.flat_area, 400. * PI, 1e-9);
    near(audit.max_edge_stretch, 0., 1e-12);
    near(audit.max_edge_compression, 0., 1e-12);
    let seam_arc = audit.edges.iter().find(|e| e.vertices == [0, 1]).unwrap();
    near(seam_arc.source_length_estimate, w, 1e-11);
    let diagonal = audit.edges.iter().find(|e| e.vertices == [0, 2]).unwrap();
    near(diagonal.source_length_estimate, w.hypot(h), 1e-11);
}

#[test]
fn cone_frustum_reference_area_and_rulings() {
    let surface = Surface::frustum(4., 7., 4.).unwrap();
    // Independent cone-sector construction: R = r * slant / delta_radius.
    // The source patch covers a quarter of the revolution.
    let uv = [[0., 0.], [0.25, 0.], [0.25, 1.], [0., 1.]];
    let phi = TAU * 0.25 * 3. / 5.;
    let (sin, cos) = phi.sin_cos();
    let r0 = 4. * 5. / 3.;
    let r1 = 7. * 5. / 3.;
    let flat = [
        [0., r0],
        [r0 * sin, r0 * cos],
        [r1 * sin, r1 * cos],
        [0., r1],
    ];
    let audit = audit_surface_metric(&surface, &uv, &flat, &TRIANGLES, &|| false).unwrap();
    near(audit.source_area_estimate, 55. * PI * 0.25, 1e-10);
    // The flat sampled polygon underestimates the continuous sector area.
    assert!(audit.relative_area_change < 0.);
    let ruling = audit.edges.iter().find(|e| e.vertices == [0, 3]).unwrap();
    near(ruling.source_length_estimate, 5., 1e-12);
    near(ruling.flat_length, 5., 1e-12);
    let arc = audit.edges.iter().find(|e| e.vertices == [0, 1]).unwrap();
    near(arc.source_length_estimate, 4. * TAU * 0.25, 1e-12);
    assert!(arc.relative_strain < 0.);
}

#[test]
fn sphere_band_area_and_local_signed_strain() {
    let surface = Surface::sphere(10.).unwrap();
    let n = 16;
    let uv: Vec<[f64; 2]> = (0..=n)
        .flat_map(|j| {
            (0..=n).map(move |i| [i as f64 / n as f64, 0.2 + 0.6 * j as f64 / n as f64])
        })
        .collect();
    let flat: Vec<[f64; 2]> = uv
        .iter()
        .map(|p| [TAU * 10. * p[0], PI * 10. * (p[1] - 0.2)])
        .collect();
    let mut triangles = Vec::new();
    for j in 0..n {
        for i in 0..n {
            let a = j * (n + 1) + i;
            let c = a + n + 2;
            triangles.extend([[a, a + 1, c], [a, c, a + n + 1]]);
        }
    }
    let audit = audit_surface_metric(&surface, &uv, &flat, &triangles, &|| false).unwrap();
    let expected = 400. * PI * (0.3 * PI).sin();
    near(audit.source_area_estimate, expected, expected * 1e-6);
    assert!(audit.relative_area_change > 0.);
    assert!(audit.max_edge_stretch > 0.1);
    assert!(audit.max_abs_triangle_area_strain > 0.1);
    assert!(audit.max_relative_area_quadrature_difference < 1e-4);
}

#[test]
fn compound_curvature_nurbs_area_and_stretch_are_not_chord_based() {
    let surface = Surface::nurbs(
        NurbsSurface::bilinear(
            [-10., -10., 5.],
            [-10., 10., -5.],
            [10., -10., -5.],
            [10., 10., 5.],
        )
        .unwrap(),
    );
    let flat = [[0., 0.], [20., 0.], [20., 20.], [0., 20.]];
    let audit = audit_surface_metric(&surface, &UV, &flat, &TRIANGLES, &|| false).unwrap();
    assert!(audit.source_area_estimate > 400.);
    assert!(audit.relative_area_change < 0.);
    assert!(audit.max_edge_compression > 0.);
}

#[test]
fn invalid_charts_and_cancellation_are_not_success() {
    let surface = Surface::plane(10., 10.).unwrap();
    let flat = [[0., 0.], [10., 0.], [10., 10.], [0., 10.]];
    assert!(audit_surface_metric(&surface, &UV, &flat, &TRIANGLES, &|| true).is_err());
    assert!(audit_surface_metric(&surface, &UV, &flat, &[[0, 1, 4]], &|| false).is_err());
    assert!(audit_surface_metric(&surface, &UV, &flat, &[[0, 2, 1]], &|| false).is_err());
    assert!(
        audit_surface_metric(&surface, &UV, &flat, &[[0, 1, 2], [0, 1, 2]], &|| false).is_err()
    );
    let invalid_flat = [[0., 0.], [10., 0.], [0., 10.], [10., 10.]];
    assert!(audit_surface_metric(&surface, &UV, &invalid_flat, &TRIANGLES, &|| false).is_err());
    let bad_uv = [[0., 0.], [1., 0.], [1., 1.], [f64::NAN, 1.]];
    assert!(audit_surface_metric(&surface, &bad_uv, &flat, &TRIANGLES, &|| false).is_err());
    let sphere = Surface::sphere(10.).unwrap();
    assert!(audit_surface_metric(&sphere, &UV, &flat, &TRIANGLES, &|| false).is_err());
}
