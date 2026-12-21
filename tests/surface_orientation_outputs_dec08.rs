//! Independent analytic fixtures for the typed S/U/V and S/R results.
use nodes::{
    surface_kernel::{NurbsSurface, PlaneSurface, Surface},
    surface_orientation_outputs::{SurfaceInterval, flip_surface, transpose_surface},
};

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() <= 1e-10, "{actual} != {expected}");
}

fn xyz(actual: [f64; 3], expected: [f64; 3]) {
    for (a, b) in actual.into_iter().zip(expected) {
        near(a, b);
    }
}

fn plane(origin: [f64; 3], u: [f64; 3], v: [f64; 3]) -> Surface {
    Surface::from_plane(PlaneSurface::new(origin, u, v).unwrap())
}

#[test]
fn transpose_reports_native_intervals_and_exact_rational_locus() {
    // Independent rational tensor formula: S(u,v)=(6u/(1+2u),5v,1).
    // U/V native intervals intentionally differ.
    let surface = Surface::nurbs(
        NurbsSurface::new(
            2,
            2,
            1,
            1,
            vec![2., 2., 8., 8.],
            vec![-3., -3., 5., 5.],
            vec![[0., 0., 1.], [0., 5., 1.], [2., 0., 1.], [2., 5., 1.]],
            vec![1., 1., 3., 3.],
        )
        .unwrap(),
    );
    let out = transpose_surface(&surface, &|| false).unwrap();
    assert_eq!(
        out.u,
        SurfaceInterval {
            start: -3.,
            end: 5.
        }
    );
    assert_eq!(out.v, SurfaceInterval { start: 2., end: 8. });
    for u in [0., 0.25, 0.75, 1.] {
        for v in [0., 0.125, 0.5, 1.] {
            let sample = out.surface.evaluate(u, v).unwrap();
            let original = surface.evaluate(v, u).unwrap();
            let denom = 1. + 2. * v;
            xyz(sample.point, [6. * v / denom, 5. * u, 1.]);
            xyz(sample.du, [0., 5., 0.]);
            xyz(sample.dv, [6. / (denom * denom), 0., 0.]);
            xyz(sample.point, original.point);
            xyz(sample.du, original.dv);
            xyz(sample.dv, original.du);
            xyz(out.surface.normal(u, v).unwrap(), [0., 0., -1.]);
            xyz(
                out.surface.normal(u, v).unwrap(),
                surface.normal(v, u).unwrap().map(|x| -x),
            );
        }
    }
    let twice = transpose_surface(&out.surface, &|| false).unwrap();
    assert_eq!(twice.surface, surface);
    assert_eq!(twice.u, out.v);
    assert_eq!(twice.v, out.u);
}

#[test]
fn flip_without_guide_changes_orientation_not_locus() {
    let surface = plane([2., 3., 5.], [4., 0., 0.], [1., 6., 0.]);
    let out = flip_surface(&surface, None, &|| false).unwrap();
    assert!(out.flipped);
    let transpose = transpose_surface(&surface, &|| false).unwrap();
    assert_eq!(out.surface, transpose.surface);
    assert_eq!(transpose.u, SurfaceInterval { start: 0., end: 1. });
    assert_eq!(transpose.v, transpose.u);
    for u in [0., 0.3, 1.] {
        for v in [0., 0.7, 1.] {
            xyz(
                out.surface.evaluate(u, v).unwrap().point,
                [2. + 4. * v + u, 3. + 6. * u, 5.],
            );
            xyz(out.surface.normal(u, v).unwrap(), [0., 0., -1.]);
        }
    }
    let twice = flip_surface(&out.surface, None, &|| false).unwrap();
    assert!(twice.flipped);
    assert_eq!(twice.surface, surface);
}

#[test]
fn guide_controls_boolean_and_does_not_move_surface() {
    let surface = plane([1., 2., 3.], [4., 0., 0.], [0., 2., 0.]);
    let same = plane([100., -20., 7.], [2., 0., 0.], [0., 3., 0.]);
    let opposite = plane([100., -20., 7.], [0., 3., 0.], [2., 0., 0.]);
    let perpendicular = plane([0.; 3], [0., 1., 0.], [0., 0., 1.]);
    let unchanged = flip_surface(&surface, Some(&same), &|| false).unwrap();
    assert!(!unchanged.flipped);
    assert_eq!(unchanged.surface, surface);
    let changed = flip_surface(&surface, Some(&opposite), &|| false).unwrap();
    assert!(changed.flipped);
    xyz(
        changed.surface.evaluate(0.25, 0.75).unwrap().point,
        [4., 2.5, 3.],
    );
    xyz(changed.surface.normal(0.5, 0.5).unwrap(), [0., 0., -1.]);
    xyz(
        changed.surface.normal(0.5, 0.5).unwrap(),
        opposite.normal(0.5, 0.5).unwrap(),
    );
    let idempotent = flip_surface(&changed.surface, Some(&opposite), &|| false).unwrap();
    assert!(!idempotent.flipped);
    assert_eq!(idempotent.surface, changed.surface);
    assert!(flip_surface(&surface, Some(&perpendicular), &|| false).is_err());
}

#[test]
fn flipped_saddle_preserves_gaussian_and_reverses_signed_mean() {
    // z=xy, with the original normal proportional to (-y,-x,1).
    let surface = Surface::nurbs(
        NurbsSurface::bilinear([0., 0., 0.], [0., 1., 0.], [1., 0., 0.], [1., 1., 1.]).unwrap(),
    );
    let flipped = flip_surface(&surface, None, &|| false).unwrap();
    for x in [0.1_f64, 0.3, 0.8] {
        for y in [0.2_f64, 0.6, 0.9] {
            let d = 1. + x * x + y * y;
            let h = -x * y / d.powf(1.5);
            let k = -1. / (d * d);
            let original = surface.evaluate(x, y).unwrap();
            let transposed = flipped.surface.evaluate(y, x).unwrap();
            xyz(transposed.point, original.point);
            xyz(transposed.du, original.dv);
            xyz(transposed.dv, original.du);
            xyz(
                flipped.surface.normal(y, x).unwrap(),
                surface.normal(x, y).unwrap().map(|component| -component),
            );
            let a = surface.curvature(x, y, &|| false).unwrap();
            let b = flipped.surface.curvature(y, x, &|| false).unwrap();
            near(a.gaussian, k);
            near(b.gaussian, k);
            near(a.mean, h);
            near(b.mean, -h);
        }
    }
}

#[test]
fn unsupported_representations_and_cancellation_are_errors() {
    let surface = Surface::sphere(3.).unwrap();
    assert!(transpose_surface(&surface, &|| false).is_err());
    assert!(flip_surface(&surface, None, &|| false).is_err());
    let guide = plane([0.; 3], [0., 0., 1.], [0., 1., 0.]);
    // Sphere center UV has normal -X, so no flip is needed.
    let unchanged = flip_surface(&surface, Some(&guide), &|| false).unwrap();
    assert!(!unchanged.flipped);
    assert_eq!(unchanged.surface, surface);
    let p = Surface::plane(2., 3.).unwrap();
    assert!(transpose_surface(&p, &|| true).is_err());
    assert!(flip_surface(&p, None, &|| true).is_err());
    assert!(flip_surface(&p, Some(&guide), &|| true).is_err());
}

#[test]
fn closed_u_nurbs_is_rejected_for_transpose_and_required_flip() {
    let surface = Surface::nurbs(NurbsSurface::vase(5., 7., 4., 15.).unwrap());
    assert!(transpose_surface(&surface, &|| false).is_err());
    assert!(flip_surface(&surface, None, &|| false).is_err());

    // A guide with the same orientation needs no parameter edit and remains exact.
    let unchanged = flip_surface(&surface, Some(&surface), &|| false).unwrap();
    assert!(!unchanged.flipped);
    assert_eq!(unchanged.surface, surface);
}
