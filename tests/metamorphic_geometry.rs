//! Independent metamorphic contracts for #1388. No extra runtime/dev dependencies.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::engine::Evaluator;
use nodes::math_nodes;
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::multi_port::{DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluator, PortProject, PortRef};
use nodes::persistence::Project;
use nodes::surface_kernel::{ClosedSolid, NurbsSurface, Surface};
use solidcraft_geom::{Mesh, Vec3};
use solidcraft_kernel::{BoolOp, boolean, box_solid, measure_mass};
use std::collections::BTreeMap;
use std::f64::consts::PI;

type Point = [f64; 3];
const TOL: f64 = 2e-7;

fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn mul(a: Point, s: f64) -> Point {
    a.map(|x| x * s)
}

fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn norm(a: Point) -> f64 {
    dot(a, a).sqrt()
}

fn vec3([x, y, z]: Point) -> Vec3 {
    Vec3::new(x, y, z)
}

fn xyz(v: Vec3) -> Point {
    [v.x, v.y, v.z]
}

// Q = R_x(-pi/2) R_z(theta) diag(det,1,1) when tilt is set.
// The reference uses scalar formulas, not NODES' transformation helpers.
#[derive(Clone, Copy, Debug)]
struct Similarity {
    c: f64,
    s: f64,
    tilt: bool,
    det: f64,
    scale: f64,
    offset: Point,
}

impl Similarity {
    fn orthogonal(self, [x, y, z]: Point) -> Point {
        let x = x * self.det;
        let a = self.c * x - self.s * y;
        let b = self.s * x + self.c * y;
        if self.tilt { [a, z, -b] } else { [a, b, z] }
    }

    fn vector(self, p: Point) -> Point {
        mul(self.orthogonal(p), self.scale)
    }

    fn point(self, p: Point) -> Point {
        add(self.vector(p), self.offset)
    }
}

fn cases(seed: u64) -> [Similarity; 5] {
    // One reproducible integer mixer; no platform RNG or clock.
    let bits = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(23);
    let theta = 0.17 + (bits % 997) as f64 / 997. * 2.;
    let (s, c) = theta.sin_cos();
    let scale = [0.25, 0.5, 2., 4.][(seed % 4) as usize];
    let offset = [8. + (seed % 7) as f64, -11., 16.];
    let id = Similarity {
        c: 1.,
        s: 0.,
        tilt: false,
        det: 1.,
        scale: 1.,
        offset: [0.; 3],
    };
    [
        Similarity { offset, ..id },
        Similarity {
            c,
            s,
            tilt: true,
            ..id
        },
        Similarity { det: -1., ..id },
        Similarity { scale, ..id },
        Similarity {
            c,
            s,
            tilt: true,
            det: if seed.is_multiple_of(2) { -1. } else { 1. },
            scale,
            offset,
        },
    ]
}

fn residual(actual: f64, expected: f64, unit: f64) -> f64 {
    (actual - expected).abs() / unit
}

#[derive(Default)]
struct Audit {
    context: String,
    errors: BTreeMap<&'static str, Vec<f64>>,
}

impl Audit {
    fn scalar(&mut self, law: &'static str, actual: f64, expected: f64, unit: f64) {
        let err = residual(actual, expected, unit);
        assert!(
            unit.is_finite() && unit > 0. && err.is_finite() && err <= TOL,
            "{} {law}: actual={actual:.17e}, expected={expected:.17e}, unit={unit:e}, residual={err:e}",
            self.context
        );
        self.errors.entry(law).or_default().push(err);
    }

    fn point(&mut self, law: &'static str, actual: Point, expected: Point, unit: f64) {
        for (a, b) in actual.into_iter().zip(expected) {
            self.scalar(law, a, b, unit);
        }
    }

    fn report(self) {
        for (law, mut errors) in self.errors {
            errors.sort_by(f64::total_cmp);
            let n = errors.len();
            println!(
                "{law}: n={n} p50={:.3e} p95={:.3e} max={:.3e}",
                errors[(n - 1) / 2],
                errors[(n - 1) * 95 / 100],
                errors[n - 1]
            );
        }
    }
}

fn quarter_point(radius: f64, t: f64) -> Point {
    // Independent rational Bernstein formula, not de Boor or sampled arc length.
    let a = (1. - t).powi(2);
    let b = 2. * t * (1. - t) * 0.5_f64.sqrt();
    let c = t * t;
    let w = a + b + c;
    [radius * (a + b) / w, radius * (b + c) / w, 0.]
}

#[test]
fn seeded_curve_similarity_and_parameter_clock() {
    let mut audit = Audit::default();
    for seed in 0..16 {
        let radius = 1. + (seed % 7) as f64 / 2.;
        let curve = CurveGeometry::nurbs(
            NurbsCurve::new(
                2,
                vec![[radius, 0., 0.], [radius, radius, 0.], [0., radius, 0.]],
                vec![1., 0.5_f64.sqrt(), 1.],
                vec![2., 2., 2., 6., 6., 6.],
            )
            .unwrap(),
        );
        assert_eq!(curve.domain(), [2., 6.]);
        for (kind, tr) in cases(seed).into_iter().enumerate() {
            audit.context = format!("seed={seed} transform={kind} {tr:?}");
            let transformed = curve.affine(|p| tr.point(p)).unwrap();
            let normalized = transformed.unit_domain().unwrap();
            assert_eq!(normalized.domain(), [0., 1.]);
            let reversed = normalized.reversed();
            let r = radius * tr.scale;
            for t in [0., 0.125, 0.375, 0.5, 0.875, 1.] {
                audit.context = format!("seed={seed} transform={kind} t={t} {tr:?}");
                let p = quarter_point(radius, t);
                let tangent = [-p[1] / radius, p[0] / radius, 0.];
                let expected = tr.point(p);
                audit.point("curve base", curve.point(t).unwrap(), p, radius);
                for g in [&transformed, &normalized] {
                    audit.point("curve point", g.point(t).unwrap(), expected, r);
                    audit.point(
                        "curve tangent",
                        g.tangent(t).unwrap(),
                        tr.orthogonal(tangent),
                        1.,
                    );
                    audit.scalar("curve curvature", g.curvature(t).unwrap(), 1. / r, 1. / r);
                }
                audit.point(
                    "curve reverse",
                    reversed.point(1. - t).unwrap(),
                    expected,
                    r,
                );
                audit.point(
                    "curve reverse tangent",
                    reversed.tangent(1. - t).unwrap(),
                    mul(tr.orthogonal(tangent), -1.),
                    1.,
                );
                audit.scalar(
                    "curve reverse curvature",
                    reversed.curvature(1. - t).unwrap(),
                    1. / r,
                    1. / r,
                );
                audit.scalar(
                    "curve distance",
                    norm(sub(normalized.point(t).unwrap(), tr.offset)),
                    r,
                    r,
                );
            }
            for g in [&transformed, &normalized, &reversed] {
                audit.scalar(
                    "arc length",
                    g.length_value(&|| false).unwrap(),
                    PI * r / 2.,
                    r,
                );
            }
        }
    }
    audit.report();
}

fn bowl(tr: Similarity, a: f64, b: f64) -> Surface {
    // Tensor quadratic Bezier controls of z=a*u^2+b*v^2, not sampled geometry.
    let points = (0..3)
        .flat_map(|i| {
            (0..3).map(move |j| {
                tr.point([
                    i as f64 / 2.,
                    j as f64 / 2.,
                    a * f64::from(i == 2) + b * f64::from(j == 2),
                ])
            })
        })
        .collect();
    Surface::nurbs(
        NurbsSurface::new(
            3,
            3,
            2,
            2,
            vec![2., 2., 2., 6., 6., 6.],
            vec![-4., -4., -4., 4., 4., 4.],
            points,
            vec![1.; 9],
        )
        .unwrap(),
    )
}

#[test]
fn seeded_surface_orientation_and_curvature_laws() {
    let mut audit = Audit::default();
    for seed in 0..16 {
        let a = [0.5_f64, 1., 2., 3.][(seed % 4) as usize];
        let b = [-1.0_f64, 0.5, 1.5, 2.][(seed / 4) as usize];
        for (kind, tr) in cases(seed).into_iter().enumerate() {
            let surface = bowl(tr, a, b);
            let transpose = surface.transposed().unwrap();
            let s = tr.scale;
            for (u, v) in [(0.125_f64, 0.25_f64), (0.375, 0.75), (0.75, 0.5)] {
                audit.context = format!("seed={seed} transform={kind} uv={u},{v} {tr:?}");
                let p = [u, v, a * u * u + b * v * v];
                let e = 1. + (2. * a * u).powi(2);
                let g = 1. + (2. * b * v).powi(2);
                let d: f64 = e + g - 1.;
                let normal = mul([-2. * a * u, -2. * b * v, 1.], 1. / d.sqrt());
                let mean = (a * g + b * e) / d.powf(1.5);
                let gaussian = 4. * a * b / d.powi(2);
                for (g, a, b, orientation) in
                    [(&surface, u, v, tr.det), (&transpose, v, u, -tr.det)]
                {
                    audit.point(
                        "surface point",
                        g.evaluate(a, b).unwrap().point,
                        tr.point(p),
                        s,
                    );
                    let k = g.curvature(a, b, &|| false).unwrap();
                    audit.point(
                        "surface normal",
                        k.normal,
                        mul(tr.orthogonal(normal), orientation),
                        1.,
                    );
                    audit.scalar("gaussian", k.gaussian, gaussian / s.powi(2), 1. / s.powi(2));
                    audit.scalar("mean", k.mean, orientation * mean / s, 1. / s);
                    let disc = (mean * mean - gaussian).max(0.).sqrt();
                    let mut expected = [
                        orientation * (mean - disc) / s,
                        orientation * (mean + disc) / s,
                    ];
                    expected.sort_by(f64::total_cmp);
                    for (got, want) in k.principal.into_iter().zip(expected) {
                        audit.scalar("principal", got, want, 1. / s);
                    }
                }
            }
            let plane = Surface::nurbs(
                NurbsSurface::bilinear(
                    tr.point([0., 0., 0.]),
                    tr.point([0., 3., 0.]),
                    tr.point([2., 0., 0.]),
                    tr.point([2., 3., 0.]),
                )
                .unwrap(),
            );
            audit.scalar(
                "surface area",
                plane.area(16, &|| false).unwrap(),
                6. * s * s,
                6. * s * s,
            );
        }
    }
    audit.report();
}

fn crossing(p: Point, n: Point, q: Point, m: Point) -> Point {
    let args = [p, n, q, m].map(Value::Point);
    let values = math_nodes::run_item(
        NodeKind::PlaneIntersectionPoint,
        &[&args[0], &args[1], &args[2], &args[3]],
        &|| false,
    )
    .unwrap();
    let [Value::Point(point)] = values.as_slice() else {
        panic!("expected intersection point: {values:?}");
    };
    *point
}

#[test]
fn seeded_intersection_line_and_mesh_mass_laws() {
    let mut audit = Audit::default();
    for seed in 0..16 {
        for (kind, tr) in cases(seed).into_iter().enumerate() {
            audit.context = format!("seed={seed} transform={kind} {tr:?}");
            let s = tr.scale;
            let p = tr.point([1., 0., 0.]);
            let q = tr.point([0., 2., 0.]);
            let n = tr.orthogonal([1., 0., 0.]);
            let m = tr.orthogonal([0., 1., 0.]);
            let axis = tr.orthogonal([0., 0., 1.]);
            let on_line = tr.point([1., 2., 0.]);
            // The node returns the point nearest the WORLD origin, not an
            // arbitrary mapped point on the line. Translation along axis changes it.
            let expected = sub(on_line, mul(axis, dot(on_line, axis)));
            for x in [crossing(p, n, q, m), crossing(q, m, p, n)] {
                audit.point("intersection origin projection", x, expected, s);
                audit.scalar("plane A residual", dot(sub(x, p), n), 0., s);
                audit.scalar("plane B residual", dot(sub(x, q), m), 0., s);
                audit.scalar("intersection orthogonality", dot(x, axis), 0., s);
            }

            let points = [[0., 0., 0.], [2., 0., 0.], [0., 3., 0.], [0., 0., 4.]];
            let mut mesh = Mesh {
                positions: points.map(|p| vec3(tr.point(p))).to_vec(),
                triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
                ..Mesh::default()
            };
            let area = (13. + 244_f64.sqrt() / 2.) * s.powi(2);
            let volume = 4. * s.powi(3);
            let center = tr.point([0.5, 0.75, 1.]);
            for reordered in [false, true] {
                if reordered {
                    mesh.triangles.reverse();
                }
                let mass = mesh.mass_properties().unwrap();
                audit.scalar("mesh unsigned volume", mass.volume, volume, volume);
                audit.point("mesh centroid", xyz(mass.centroid), center, s);
                audit.scalar("mesh area", mesh.measure().area, area, area);
                audit.scalar(
                    "mesh signed volume",
                    mesh.measure().volume,
                    tr.det * volume,
                    volume,
                );
                let (distance, face) = mesh
                    .raycast(vec3(tr.point([0.4, 0.5, -2.])), vec3(axis))
                    .unwrap();
                audit.scalar("ray distance", distance, 2. * s, s);
                assert_eq!(mesh.triangles[face], [0, 2, 1], "{}", audit.context);
            }
            for face in &mut mesh.triangles {
                face.swap(1, 2);
            }
            audit.scalar(
                "mesh reversed volume",
                mesh.measure().volume,
                -tr.det * volume,
                volume,
            );
            audit.scalar(
                "mesh reversed mass",
                mesh.mass_properties().unwrap().volume,
                volume,
                volume,
            );
            mesh.triangles.pop();
            assert!(mesh.mass_properties().is_none(), "{}", audit.context);
        }
    }
    audit.report();
}

fn bounds(tr: Similarity, lo: Point, hi: Point) -> (Point, Point) {
    // This helper is ONLY for signed axis permutations (no rotated AABB inflation).
    let a = tr.point(lo);
    let b = tr.point(hi);
    (
        std::array::from_fn(|i| a[i].min(b[i])),
        std::array::from_fn(|i| a[i].max(b[i])),
    )
}

#[test]
fn box_boolean_order_and_scaling_on_supported_domain() {
    let mut audit = Audit::default();
    for seed in 0..4 {
        for (kind, mut tr) in cases(seed).into_iter().enumerate() {
            if tr.tilt {
                tr.c = 0.;
                tr.s = 1.;
            }
            audit.context = format!("seed={seed} axis permutation={kind} {tr:?}");
            let s = tr.scale;
            let make = |lo, hi| {
                let (a, b) = bounds(tr, lo, hi);
                ClosedSolid::box_bounds(a, b).unwrap()
            };
            let a = make([0., 0., 0.], [3., 4., 5.]);
            let b = make([1., 0., 0.], [5., 4., 5.]);
            let (lo, hi) = bounds(tr, [1., 0., 0.], [3., 4., 5.]);
            for (left, right) in [(&a, &b), (&b, &a)] {
                let i = left.intersection(right).unwrap();
                audit.scalar(
                    "box intersection volume",
                    i.volume(),
                    40. * s.powi(3),
                    40. * s.powi(3),
                );
                audit.scalar(
                    "box intersection area",
                    i.area(),
                    76. * s.powi(2),
                    76. * s.powi(2),
                );
                let brep = i.brep();
                assert_eq!(brep.vertices().len(), 8);
                assert_eq!(brep.edges().len(), 12);
                assert_eq!(brep.shell().faces().len(), 6);
                let mut corners = Vec::new();
                for v in brep.vertices() {
                    let mut index = 0;
                    for (axis, coord) in v.position.into_iter().enumerate() {
                        if residual(coord, hi[axis], s) <= TOL {
                            index |= 1 << axis;
                        } else {
                            audit.scalar("intersection vertex", coord, lo[axis], s);
                        }
                    }
                    corners.push(index);
                }
                corners.sort_unstable();
                assert_eq!(corners, (0..8).collect::<Vec<_>>());
                let union = left.union_box(right).unwrap();
                audit.scalar(
                    "box union",
                    union.volume(),
                    100. * s.powi(3),
                    100. * s.powi(3),
                );
            }
            audit.scalar(
                "cut A-B",
                a.difference_box(&b).unwrap().volume(),
                20. * s.powi(3),
                20. * s.powi(3),
            );
            audit.scalar(
                "cut B-A",
                b.difference_box(&a).unwrap().volume(),
                40. * s.powi(3),
                40. * s.powi(3),
            );
            let disjoint = make([6., 0., 0.], [7., 4., 5.]);
            assert!(a.intersection(&disjoint).is_err());
        }
    }
    audit.report();
}

fn tree(items: Vec<Value>) -> Tree {
    Tree {
        branches: BTreeMap::from([(vec![2, 3], items), (vec![5], vec![])]),
    }
}

#[test]
fn dispatch_pairs_geometry_by_port_path_and_input_order() {
    let points = [[0., 1., 2.], [3., 4., 5.], [6., 7., 8.], [9., 10., 11.]];
    for tr in cases(3) {
        for reverse in [false, true] {
            let mut graph = Graph::default();
            let list = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
            let mask = graph.add(NodeKind::Number, [0., 0.]).unwrap();
            let dispatch = graph.add(NodeKind::SetDispatch, [0., 0.]).unwrap();
            let mut input = points.map(|p| Value::Point(tr.point(p))).to_vec();
            let mut flags = vec![1., 0., 1., 0.];
            if reverse {
                input.reverse();
                flags.reverse();
            }
            graph.bake_node(list, &tree(input)).unwrap();
            graph
                .bake_node(mask, &tree(flags.into_iter().map(Value::Number).collect()))
                .unwrap();
            let a = PortRef {
                node: dispatch,
                port: DISPATCH_A_PORT,
            };
            let b = PortRef {
                node: dispatch,
                port: DISPATCH_B_PORT,
            };
            let mut doc =
                PortProject::from_legacy(Project::new("Metamorphic dispatch", graph)).unwrap();
            doc.connect(PortRef::primary(list), dispatch, "list")
                .unwrap();
            doc.connect(PortRef::primary(mask), dispatch, "pattern")
                .unwrap();
            let mut evaluator = PortEvaluator::default();
            for request in [[a, b], [b, a]] {
                let e = evaluator.evaluate_safe(&doc, &request, &|| false).unwrap();
                assert!(!e.cancelled);
                for (port, indices) in [(a, [0, 2]), (b, [1, 3])] {
                    let mut expected = indices.map(|i| Value::Point(tr.point(points[i]))).to_vec();
                    if reverse {
                        expected.reverse();
                    }
                    let out = e.outputs[&port].as_ref().unwrap();
                    assert_eq!(
                        out,
                        &tree(expected),
                        "{tr:?} reverse={reverse} port={port:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn radius_parameter_a_b_a_matches_fresh_evaluation() {
    let mut graph = Graph::default();
    let sphere = graph.add(NodeKind::SphereSurface, [0.; 2]).unwrap();
    let curvature = graph.add(NodeKind::SurfaceMeanCurvature, [0.; 2]).unwrap();
    graph.connect(sphere, curvature, "surface").unwrap();
    let mut evaluator = Evaluator::default();
    let mut audit = Audit::default();
    for radius in [2., 8., 0.5, 2.] {
        graph
            .node_mut(sphere)
            .unwrap()
            .params
            .insert("radius".into(), radius);
        audit.context = format!("radius={radius}");
        let warm = evaluator.evaluate(&graph, &|| false);
        let fresh = Evaluator::default().evaluate(&graph, &|| false);
        assert_eq!(warm.outputs, fresh.outputs);
        let tree = warm.outputs[&curvature].as_ref().unwrap();
        assert_eq!(tree.item_count(), 1);
        let got = tree
            .branches
            .values()
            .flatten()
            .next()
            .unwrap()
            .number()
            .unwrap();
        audit.scalar("parameter reset mean", got, -1. / radius, 1. / radius);
    }
    audit.report();
}

#[test]
fn minimal_degenerate_and_oracle_mutation_examples() {
    assert!(CurveGeometry::arc([0.; 3], [1., 0., 0.], [2., 0., 0.], 0., PI / 2.).is_err());
    let singular =
        Surface::nurbs(NurbsSurface::bilinear([0.; 3], [0.; 3], [0.; 3], [0.; 3]).unwrap());
    assert!(singular.curvature(0.5, 0.5, &|| false).is_err());

    // Negative controls: deliberately substitute the wrong scale power,
    // reflection sign, or translation. The same residual used by Audit rejects
    // each. These are oracle sensitivity checks, not a production mutation run.
    assert!(residual(4. * 2., 4. * 2_f64.powi(3), 32.) > TOL);
    assert!(residual(1., -1., 1.) > TOL);
    assert!(residual(0., 8., 1.) > TOL);
    assert!(!residual(f64::NAN, 1., 1.).is_finite());
}

#[test]
fn native_kernel_box_boolean_similarity() {
    // Independent kernel route, not just the legacy restricted ClosedSolid API.
    let mut audit = Audit::default();
    for (kind, mut tr) in cases(0).into_iter().enumerate() {
        if tr.tilt {
            tr.c = 0.;
            tr.s = 1.;
        }
        let s = tr.scale;
        audit.context = format!("native kernel transform={kind} {tr:?}");
        let make = |lo, hi| {
            let (lo, hi) = bounds(tr, lo, hi);
            box_solid(vec3(lo), vec3(hi)).unwrap()
        };
        let a = make([0., 0., 0.], [3., 4., 5.]);
        let b = make([1., 0., 0.], [5., 4., 5.]);
        for (left, right) in [(&a, &b), (&b, &a)] {
            let intersection = boolean(left, right, BoolOp::Intersect)
                .unwrap()
                .expect("positive-volume intersection");
            let mass = measure_mass(&intersection).unwrap();
            let volume = 40. * s.powi(3);
            audit.scalar("native Boolean volume", mass.volume, volume, volume);
            let area = 76. * s.powi(2);
            audit.scalar("native Boolean area", mass.area, area, area);
            audit.point(
                "native Boolean centroid",
                xyz(mass.centroid),
                tr.point([2., 2., 2.5]),
                s,
            );
        }
        let ab = boolean(&a, &b, BoolOp::Cut).unwrap().unwrap();
        let ba = boolean(&b, &a, BoolOp::Cut).unwrap().unwrap();
        for (body, expected) in [(&ab, 20.), (&ba, 40.)] {
            let volume = expected * s.powi(3);
            audit.scalar(
                "native cut volume",
                measure_mass(body).unwrap().volume,
                volume,
                volume,
            );
        }
    }
    audit.report();
}

#[test]
fn actual_geometry_evaluation_rejects_injected_transform_defects() {
    let tr = cases(0)[4];
    let radius = 2.;
    let curve =
        CurveGeometry::arc([0.; 3], [radius, 0., 0.], [0., radius, 0.], 0., PI / 2.).unwrap();
    let t = 0.375;
    let p = quarter_point(radius, t);
    let expected = tr.point(p);
    let correct = curve.affine(|p| tr.point(p)).unwrap();
    let missing_translation = curve.affine(|p| tr.vector(p)).unwrap();
    let missing_reflection = curve
        .affine(|p| Similarity { det: 1., ..tr }.point(p))
        .unwrap();
    let feature = radius * tr.scale;
    let error = |g: &CurveGeometry| norm(sub(g.point(t).unwrap(), expected)) / feature;
    assert!(error(&correct) <= TOL);
    assert!(error(&missing_translation) > TOL);
    assert!(error(&missing_reflection) > TOL);

    // Reflection with unchanged UV order must flip signed mean curvature.
    let reflected = bowl(tr, 1., 1.);
    let k = reflected.curvature(0.25, 0.5, &|| false).unwrap();
    let d: f64 = 2.25;
    let positive = (1. + d) / d.powf(1.5) / tr.scale;
    assert!(residual(k.mean, -positive, 1. / tr.scale) <= TOL);
    assert!(residual(k.mean, positive, 1. / tr.scale) > TOL);
}
