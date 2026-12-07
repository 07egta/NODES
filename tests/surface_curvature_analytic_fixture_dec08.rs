//! Independent analytic fixture for the existing scalar and principal-line nodes.
//! No new ports, periodic-surface behavior, or derivative APIs are required.
use nodes::{
    model::{NodeKind as K, Value},
    surface_kernel::{NurbsSurface, Surface, SurfaceValue},
    surface_nodes,
};
use std::{f64::consts::TAU, sync::Arc};

type P = [f64; 3];

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 2e-9,
        "{actual} != {expected}"
    );
}

fn dot(a: P, b: P) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn value(surface: Surface) -> Value {
    Value::Surface(Arc::new(SurfaceValue::new(surface, &|| false).unwrap()))
}

fn call(k: K, surface: &Value, params: &[f64]) -> Result<Vec<Value>, String> {
    let numbers: Vec<_> = params.iter().copied().map(Value::Number).collect();
    let args: Vec<_> = std::iter::once(surface).chain(numbers.iter()).collect();
    surface_nodes::run(k, &args, &|| false)
}

fn curvatures(surface: &Value, u: f64, v: f64, scale: f64, k: [f64; 2]) {
    let h = call(K::SurfaceMeanCurvature, surface, &[u, v]).unwrap();
    let g = call(K::SurfaceGaussianCurvature, surface, &[u, v]).unwrap();
    let p = call(K::SurfacePrincipalCurvatures, surface, &[u, v]).unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!(g.len(), 1);
    assert_eq!(p.len(), 2);
    near(h[0].number().unwrap() * scale, (k[0] + k[1]) / 2.);
    near(g[0].number().unwrap() * scale * scale, k[0] * k[1]);
    for (actual, expected) in p.iter().zip(k) {
        near(actual.number().unwrap() * scale, expected);
    }
}

fn line_axes(surface: &Value, u: f64, v: f64, center: P, half: f64) -> [P; 2] {
    let lines = call(K::SurfacePrincipalLines, surface, &[u, v, half]).unwrap();
    assert_eq!(lines.len(), 2);
    let axes = std::array::from_fn(|i| {
        let Value::Curve(line) = &lines[i] else {
            panic!("expected a principal line");
        };
        let [a, b] = line.points.as_slice() else {
            panic!("expected two endpoints");
        };
        assert!(!line.closed && line.geometry.is_some());
        for (mid, expected) in std::array::from_fn::<_, 3, _>(|j| (a[j] + b[j]) / 2.)
            .into_iter()
            .zip(center)
        {
            near((mid - expected) / half, 0.);
        }
        let axis = std::array::from_fn(|j| (b[j] - a[j]) / (2. * half));
        near(dot(axis, axis), 1.);
        axis
    });
    near(dot(axes[0], axes[1]), 0.);
    axes
}

#[test]
fn umbilic_nodes_return_scalars_but_do_not_invent_principal_lines() {
    // An umbilic has well-defined equal curvatures but no distinguished axes.
    for scale in [0.25, 2., 32.] {
        let plane = value(Surface::plane(2. * scale, 3. * scale).unwrap());
        let sphere = value(Surface::sphere(scale).unwrap());
        for (u, v) in [(0.13, 0.19), (0.31, 0.53), (0.79, 0.81)] {
            for (surface, k) in [(&plane, [0., 0.]), (&sphere, [-1., -1.])] {
                curvatures(surface, u, v, scale, k);
                assert!(call(K::SurfacePrincipalLines, surface, &[u, v, scale]).is_err());
            }
        }
    }
}

#[test]
fn cylinder_lines_follow_circumferential_and_axial_directions() {
    for scale in [0.25, 2., 32.] {
        let surface = value(Surface::frustum(scale, scale, 3. * scale).unwrap());
        // Non-axis-aligned longitudes expose swapped or world-axis-fixed directions.
        for (u, v) in [(0.13, 0.2), (0.31, 0.5), (0.79, 0.8)] {
            let (sin, cos) = (TAU * u).sin_cos();
            curvatures(&surface, u, v, scale, [-1., 0.]);
            let axes = line_axes(
                &surface,
                u,
                v,
                [scale * cos, scale * sin, 3. * scale * v],
                scale * 0.4,
            );
            near(dot(axes[0], [-sin, cos, 0.]).abs(), 1.);
            near(dot(axes[1], [0., 0., 1.]).abs(), 1.);
        }
    }
}

#[test]
fn off_center_saddle_curvature_and_lines_match_closed_form_in_both_orientations() {
    // Exact bilinear patch: world point s*(x,y,xy), x=2u-1, y=2v-1.
    // Unlike the center, off-center stations have nonorthogonal UV tangents
    // and generally nonzero mean curvature. Swapping UV reverses the normal.
    for scale in [0.25, 2., 32.] {
        let p = |x: f64, y: f64| [scale * x, scale * y, scale * x * y];
        for reversed in [false, true] {
            let (p01, p10) = if reversed {
                (p(1., -1.), p(-1., 1.))
            } else {
                (p(-1., 1.), p(1., -1.))
            };
            let surface = value(Surface::nurbs(
                NurbsSurface::bilinear(p(-1., -1.), p01, p10, p(1., 1.)).unwrap(),
            ));
            let orientation = if reversed { -1. } else { 1. };
            for (x, y) in [
                (-1., -0.5),
                (-0.75, 0.25),
                (-0.4, -0.7),
                (0.3, 0.8),
                (0.6, 0.),
                (1., 1.),
            ] {
                let (u, v) = if reversed {
                    ((y + 1.) / 2., (x + 1.) / 2.)
                } else {
                    ((x + 1.) / 2., (y + 1.) / 2.)
                };
                let d: f64 = 1. + x * x + y * y;
                let h = -orientation * x * y / d.powf(1.5);
                let g = -1. / (d * d);
                let spread = (h * h - g).sqrt();
                let k = [h - spread, h + spread];
                curvatures(&surface, u, v, scale, k);
                let axes = line_axes(&surface, u, v, p(x, y), scale * 0.4);
                for (axis, expected) in axes.into_iter().zip(k) {
                    // The implicit graph z=xy gives an independent tangent
                    // test and normal curvature of any world-space unit tangent:
                    // s*k_n = orientation*2*dx*dy/sqrt(1+x*x+y*y).
                    let [dx, dy, dz] = axis;
                    near(dz - y * dx - x * dy, 0.);
                    near(orientation * 2. * dx * dy / d.sqrt(), expected);
                }
            }
        }
    }
}
