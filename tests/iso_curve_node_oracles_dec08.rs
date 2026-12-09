//! Independent node-level oracles for fixed-axis isocurves.
use nodes::{
    model::{Curve, NodeKind as K, Value},
    surface_kernel::{NurbsSurface, Surface, SurfaceValue},
    surface_nodes,
};
use std::{f64::consts::TAU, sync::Arc};

const POINTS: [[f64; 3]; 6] = [
    [1., -2., 3.],
    [2., 4., 5.],
    [5., -1., 4.],
    [6., 6., 8.],
    [12., 0., 2.],
    [10., 7., 9.],
];
const WEIGHTS: [f64; 6] = [1., 2., 3., 1., 2., 4.];
const TOL: f64 = 2e-11;

fn near(actual: [f64; 3], expected: [f64; 3]) {
    for (a, e) in actual.into_iter().zip(expected) {
        assert!((a - e).abs() <= TOL, "{actual:?} != {expected:?}");
    }
}

fn value(s: Surface) -> Value {
    Value::Surface(Arc::new(SurfaceValue::new(s, &|| false).unwrap()))
}

fn extract(s: &Value, axis: f64, fixed: f64, steps: f64) -> Arc<Curve> {
    let result = surface_nodes::run(
        K::SurfaceIsoCurve,
        &[
            s,
            &Value::Number(axis),
            &Value::Number(fixed),
            &Value::Number(steps),
        ],
        &|| false,
    )
    .unwrap();
    let [Value::Curve(curve)] = result.as_slice() else {
        panic!("expected exactly one curve");
    };
    assert!(curve.geometry.is_some());
    Arc::clone(curve)
}

fn rational_patch() -> Surface {
    Surface::nurbs(
        NurbsSurface::new(
            3,
            2,
            1,
            1,
            vec![2., 2., 3., 6., 6.],
            vec![-5., -5., -2., -2.],
            POINTS.to_vec(),
            WEIGHTS.to_vec(),
        )
        .unwrap(),
    )
}

// Independent piecewise rational bilinear interpolation. The native U knot
// at 3 corresponds to normalized 1/4. V has one span. No kernel basis calls.
fn oracle(u: f64, v: f64) -> [f64; 3] {
    let (i, q) = if u <= 0.25 {
        (0, 4. * u)
    } else {
        (2, (u - 0.25) / 0.75)
    };
    let basis = [(1. - q) * (1. - v), (1. - q) * v, q * (1. - v), q * v];
    let mut sum = [0.; 3];
    let mut weight = 0.;
    for (j, b) in basis.into_iter().enumerate() {
        let w = b * WEIGHTS[i + j];
        weight += w;
        for (out, coord) in sum.iter_mut().zip(POINTS[i + j]) {
            *out += w * coord;
        }
    }
    sum.map(|x| x / weight)
}

#[test]
fn weighted_nonunit_multispan_node_preserves_both_axes_and_direction() {
    let s = rational_patch();
    let input = value(s.clone());
    // Fixed U runs in increasing V, and fixed V in increasing U. Unequal
    // native ranges catch axis swaps, normalization loss and reversal.
    for (axis, domain) in [(0., [-5., -2.]), (1., [2., 6.])] {
        for fixed in [0., 0.125, 0.25, 0.625, 1.] {
            let coarse = extract(&input, axis, fixed, 4.);
            let fine = extract(&input, axis, fixed, 64.);
            assert!(!coarse.closed && !fine.closed);
            assert_ne!(coarse.points.len(), fine.points.len());
            assert_eq!(coarse.geometry, fine.geometry);
            let g = fine.geometry.as_ref().unwrap();
            assert_eq!(g.domain(), domain);
            for t in [0., 0.0625, 0.125, 0.25, 0.375, 0.625, 0.875, 1.] {
                let (u, v) = if axis == 0. { (fixed, t) } else { (t, fixed) };
                let expected = oracle(u, v);
                near(g.point(t).unwrap(), expected);
                near(s.evaluate(u, v).unwrap().point, expected);
                near(
                    coarse.geometry.as_ref().unwrap().point(t).unwrap(),
                    expected,
                );
            }
        }
    }
}

#[test]
fn frustum_generators_and_latitudes_keep_orientation_and_locus() {
    let s = Surface::frustum(3., 5., 8.).unwrap();
    let input = value(s.clone());
    for fixed in [0., 0.125, 0.375, 1.] {
        let generator = extract(&input, 0., fixed, 8.);
        assert!(!generator.closed);
        let g = generator.geometry.as_ref().unwrap();
        let (sin, cos) = (TAU * fixed).sin_cos();
        for t in [0., 0.2, 0.7, 1.] {
            let radius = 3. + 2. * t;
            let expected = [radius * cos, radius * sin, 8. * t];
            near(g.point(t).unwrap(), expected);
            near(s.evaluate(fixed, t).unwrap().point, expected);
        }

        let latitude = extract(&input, 1., fixed, 8.);
        assert!(latitude.closed);
        let g = latitude.geometry.as_ref().unwrap();
        let radius = 3. + 2. * fixed;
        near(g.point(0.).unwrap(), [radius, 0., 8. * fixed]);
        near(g.point(1.).unwrap(), [radius, 0., 8. * fixed]);
        near(g.point(0.25).unwrap(), [0., radius, 8. * fixed]);
        near(g.point(0.5).unwrap(), [-radius, 0., 8. * fixed]);
        near(g.point(0.75).unwrap(), [0., -radius, 8. * fixed]);
        for t in [0.03125, 0.125, 0.34375, 0.625, 0.875, 0.96875] {
            let [p, d, _] = g.derivatives(t).unwrap();
            assert!((p[0].hypot(p[1]) - radius).abs() <= TOL);
            assert!((p[2] - 8. * fixed).abs() <= TOL);
            assert!(p[0] * d[1] - p[1] * d[0] > 0.);
            // A rational conic's normalized t is not the surface angle.
            let u = p[1].atan2(p[0]).rem_euclid(TAU) / TAU;
            near(p, s.evaluate(u, fixed).unwrap().point);
        }
    }
}

#[test]
fn normalized_fixed_input_is_not_silently_interpreted_as_native_uv() {
    let input = value(rational_patch());
    for (axis, invalid) in [
        (0., 2.),
        (0., 6.),
        (1., -5.),
        (1., -2.),
        (0., f64::NAN),
        (1., f64::INFINITY),
        (0., -0.01),
        (1., 1.01),
    ] {
        let result = surface_nodes::run(
            K::SurfaceIsoCurve,
            &[
                &input,
                &Value::Number(axis),
                &Value::Number(invalid),
                &Value::Number(8.),
            ],
            &|| false,
        );
        assert!(result.is_err(), "axis={axis}, fixed={invalid}");
    }
}
