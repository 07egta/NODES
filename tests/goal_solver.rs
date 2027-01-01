use nodes::goal_solver::*;
use nodes::model::{Curve, Mesh, Plane};
use std::cell::Cell;
use std::time::Instant;
type P = [f64; 3];
const O: P = [0.; 3];
const X: P = [1., 0., 0.];
const Y: P = [0., 1., 0.];
const Z: P = [0., 0., 1.];

fn goal(rule: Rule, points: &[P]) -> Goal {
    Goal {
        rule,
        strength: 1.,
        points: points.to_vec(),
        paths: vec![],
        triangles: vec![],
    }
}
fn anchor(points: &[P]) -> Goal {
    goal(
        Rule::Anchor {
            hard: true,
            offset: O,
        },
        points,
    )
}
fn spring(points: &[P], rest: f64, k: f64) -> Goal {
    let mut g = goal(
        Rule::Length {
            min: rest,
            max: rest,
            elastic: true,
        },
        points,
    );
    g.strength = k;
    g
}
fn precise() -> Settings {
    Settings {
        iterations: 5000,
        tolerance: 1e-8,
        ..Default::default()
    }
}
fn solved(goals: &[Goal]) -> Solution {
    let s = solve(goals, precise(), &|| false).unwrap();
    assert!(s.converged, "{:?}", s.warning);
    s
}
fn distance(a: P, b: P) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

#[test]
fn catenary_from_independent_horizontal_and_vertical_tensions() {
    // A discretized unit-weight chain. Horizontal tension H is constant,
    // the vertical component increases by one at each loaded joint.
    let h: f64 = 3.;
    let k = 100.;
    let mut exact = vec![O];
    for j in 0..10 {
        let v = j as f64 - 4.5;
        let scale = 1. / h.hypot(v) + 1. / k;
        let p = exact[j];
        exact.push([p[0] + scale * h, 0., p[2] + scale * v]);
    }
    let mut start = exact.clone();
    for p in &mut start[1..10] {
        p[2] *= 0.7;
    }
    let goals = [
        spring(&start, 1., k),
        anchor(&[start[0], start[10]]),
        goal(Rule::Load([0., 0., -1.]), &start[1..10]),
    ];
    let s = solved(&goals);
    for (p, q) in s.points.iter().zip(exact) {
        assert!(distance(*p, q) < 1e-6, "{p:?} {q:?}");
    }
    assert!(s.imbalance < 1e-8);
}

#[test]
fn equal_length_rhombus_and_determinism() {
    let g = goal(
        Rule::EqualLength,
        &[O, [2., 0., 0.], [2.6, 1., 0.], [0.6, 1., 0.], O],
    );
    let s = solved(std::slice::from_ref(&g));
    assert_eq!(s, solved(&[g]));
    assert_eq!(s.points.len(), 4);
    let p = s.points;
    let side = distance(p[0], p[1]);
    assert!(side > 1.);
    for i in 1..4 {
        assert!((distance(p[i], p[(i + 1) % 4]) - side).abs() < 1e-7);
    }
    assert!((distance(p[0], p[2]) - distance(p[1], p[3])).abs() > 0.1);
}

#[test]
fn planar_quad_and_circle() {
    let quad = [O, [2., 0., 0.], [2., 1., 0.4], Y];
    let s = solved(&[goal(Rule::PlanarQuad, &quad)]);
    let errors = nodes::shape_up::planarity(&s.points, &[vec![0, 1, 2, 3]], &|| false).unwrap();
    assert!(errors[0] < 1e-8);
    let s = solved(&[goal(
        Rule::Cocircular,
        &[X, Y, [-1., 0., 0.], [0., -1.3, 0.]],
    )]);
    // Right and left samples share a perpendicular bisector.
    let [a, b, c, d] = s.points[..] else { panic!() };
    assert!(
        (distance(a, b) * distance(c, d) + distance(a, d) * distance(b, c)
            - distance(a, c) * distance(b, d))
        .abs()
            < 1e-7
    );
}

#[test]
fn sphere_nonoverlap_in_box() {
    let p = [O, [0.5, 0., 0.], [1., 0., 0.], [1.5, 0., 0.]];
    let s = solved(&[
        goal(Rule::Spheres(0.5), &p),
        goal(
            Rule::Box {
                min: O,
                max: [3.5, 1., 1.],
            },
            &p,
        ),
    ]);
    for (i, &a) in s.points.iter().enumerate() {
        assert!(a[0] >= -1e-8 && a[0] <= 3.5 + 1e-8);
        for &b in &s.points[..i] {
            assert!(distance(a, b) >= 1. - 1e-8);
        }
    }
}

#[test]
fn spring_load_equilibrium_range_and_pressure() {
    let mut length = spring(&[O, X], 1., 10.);
    length.rule = Rule::Length {
        min: 0.5,
        max: 1.2,
        elastic: true,
    };
    let s = solved(&[length, anchor(&[O]), goal(Rule::Load([2., 0., 0.]), &[X])]);
    assert!((s.points[1][0] - 1.4).abs() < 1e-8);
    assert!((s.residuals[0] - 0.2).abs() < 1e-8);
    assert!(s.residuals[2] < 1e-8);
    let mut pressure = goal(Rule::Pressure(6.), &[O, X, Y]);
    pressure.triangles.push([0, 1, 2]);
    let s = solved(&[pressure, goal(Rule::Load([0., 0., -1.]), &[O, X, Y])]);
    assert_eq!(s.iterations, 0);
    assert_eq!(s.meshes[0].triangles, [[0, 1, 2]]);
}

#[test]
fn geometry_targets_and_smoothing() {
    let target = Mesh {
        vertices: vec![O, X, Y],
        triangles: vec![[0, 1, 2]],
    };
    let curve = Curve {
        points: vec![O, X],
        ..Default::default()
    };
    for rule in [
        Rule::OnCurve(curve.into()),
        Rule::OnPlane(Plane::default()),
        Rule::OnMesh(target.into()),
    ] {
        let s = solved(&[goal(rule, &[[0.25, 0., 3.]])]);
        assert!(distance(s.points[0], [0.25, 0., 0.]) < 1e-8);
    }
    let s = solved(&[goal(Rule::Smooth, &[O, Z, X]), anchor(&[O, X])]);
    assert!(distance(s.points[1], [0.5, 0., 0.]) < 1e-8);
    let s = solved(&[goal(Rule::Floor(2.), &[O])]);
    assert!((s.points[0][2] - 2.).abs() < 1e-8);
}

#[test]
fn angles_fold_and_developable_fan() {
    let s = solved(&[goal(Rule::Angle(60.), &[X, O, Y])]);
    let p = s.points;
    let (a, b, c) = (
        distance(p[0], p[1]),
        distance(p[1], p[2]),
        distance(p[2], p[0]),
    );
    assert!((a * a + b * b - c * c - a * b).abs() < 1e-7);
    let s = solved(&[goal(Rule::Hinge(120.), &[O, X, Y, Z]), anchor(&[O, X, Y])]);
    let p = s.points[3];
    assert!((p[2].atan2(p[1]).to_degrees() - 120.).abs() < 1e-5);
    let fan = [[0., 0., 0.2], X, Y, [-1., 0., 0.], [0., -1., 0.]];
    let s = solved(&[goal(Rule::Developable, &fan), anchor(&fan[1..])]);
    assert!(s.points[0][2].abs() < 1e-4);
}

#[test]
fn invalid_cancelled_and_conflicting_goals() {
    let mut bad = anchor(&[O]);
    bad.strength = f64::NAN;
    for g in [
        bad,
        goal(
            Rule::Length {
                min: 2.,
                max: 1.,
                elastic: false,
            },
            &[X, Y],
        ),
        goal(Rule::Angle(45.), &[X]),
        goal(Rule::Spheres(1.), &[O, O]),
        anchor(&[[f64::INFINITY, 0., 0.]]),
    ] {
        assert!(solve(&[g], precise(), &|| false).is_err());
    }
    let count = Cell::new(0);
    assert!(
        solve(&grid(20, 20), precise(), &|| {
            count.set(count.get() + 1);
            count.get() > 25
        })
        .is_err()
    );
    assert!(count.get() > 25);
    let mut second = anchor(&[[1e-7, 0., 0.]]);
    second.rule = Rule::Anchor {
        hard: true,
        offset: X,
    };
    let s = solve(&[anchor(&[O]), second], precise(), &|| false).unwrap();
    assert_eq!(s.points, [O]);
    assert!(!s.converged && s.warning.unwrap().contains("2番 固定点"));
    let s = solve(
        &[goal(Rule::Load(Z), &[O])],
        Settings {
            iterations: 2,
            ..precise()
        },
        &|| false,
    )
    .unwrap();
    assert!(!s.converged && s.warning.unwrap().contains("荷重"));
}

fn grid(nx: usize, ny: usize) -> Vec<Goal> {
    let mut p = Vec::new();
    let mut rim = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            let q = [i as f64, j as f64, 0.];
            p.push(q);
            if i == 0 || i == nx - 1 || j == 0 || j == ny - 1 {
                rim.push(q);
            }
        }
    }
    let mut g = spring(&p, 0., 1.);
    for i in 0..nx {
        g.paths.push((0..ny).map(|j| j * nx + i).collect());
    }
    for j in 0..ny {
        g.paths.push((0..nx).map(|i| j * nx + i).collect());
    }
    vec![g, anchor(&rim), goal(Rule::Load([0., 0., 0.01]), &p)]
}

#[test]
#[ignore = "explicit wall-clock measurement"]
fn measured_grids() {
    for (nx, ny) in [(25, 40), (100, 100)] {
        let goals = grid(nx, ny);
        let start = Instant::now();
        let s = solve(&goals, Settings::default(), &|| false).unwrap();
        let elapsed = start.elapsed();
        println!(
            "points={} elapsed={elapsed:?} iterations={} imbalance={:.3e} converged={}",
            s.points.len(),
            s.iterations,
            s.imbalance,
            s.converged
        );
        assert!(s.converged && s.points.len() == nx * ny && s.points[nx * ny / 2 + nx / 2][2] > 0.);
    }
}
