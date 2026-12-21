//! Issue #1405: analytic checks through the current public intersection node APIs.
//! These are legacy output tests, not a claim of Grasshopper multi-output parity.
use nodes::gh_params_mesh;
use nodes::kernel_bridge as kb;
use nodes::model::{Graph, Mesh, NodeId, NodeKind as K, Value};
use nodes::multi_port::{
    PortEvaluation, PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT,
};
use nodes::nurbs_nodes;
use nodes::persistence::Project;
use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
use std::sync::Arc;

const TOL: f64 = 1e-6;

fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= TOL, "{a} != {b}");
}

fn points(values: &[Value]) -> Vec<[f64; 3]> {
    values
        .iter()
        .map(|v| match v {
            Value::Point(p) => *p,
            other => panic!("point expected: {other:?}"),
        })
        .collect()
}

fn expect_points(values: &[Value], expected: &[[f64; 3]]) {
    let actual = points(values);
    assert_eq!(actual.len(), expected.len(), "{actual:?}");
    for (a, b) in actual.iter().zip(expected) {
        for (&x, &y) in a.iter().zip(b) {
            near(x, y);
        }
    }
}

fn point(g: &mut Graph, p: [f64; 3]) -> NodeId {
    let id = g.add(K::Point, [0., 0.]).unwrap();
    set_point(g, id, p);
    id
}

fn set_point(g: &mut Graph, id: NodeId, p: [f64; 3]) {
    for (key, value) in ["x", "y", "z"].into_iter().zip(p) {
        g.node_mut(id).unwrap().params.insert(key.into(), value);
    }
}

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

fn assert_port_row(
    result: &PortEvaluation,
    intersection: NodeId,
    sinks: [NodeId; 3],
    expected: &[[f64; 3]],
) {
    let primary = result.outputs[&PortRef::primary(intersection)]
        .as_ref()
        .unwrap();
    assert_eq!(primary.item_count(), expected.len());
    // This graph has one item per input and hence one nonempty result branch.
    if !expected.is_empty() {
        assert_eq!(primary.branches.len(), 1);
        expect_points(primary.branches.values().next().unwrap(), expected);
    }
    for (axis, (port, sink)) in [X_PORT, Y_PORT, Z_PORT].into_iter().zip(sinks).enumerate() {
        let output = result.outputs[&endpoint(intersection, port)]
            .as_ref()
            .unwrap();
        let wired = result.outputs[&PortRef::primary(sink)].as_ref().unwrap();
        assert_eq!(output, wired);
        assert_eq!(
            output.branches.keys().collect::<Vec<_>>(),
            primary.branches.keys().collect::<Vec<_>>()
        );
        for (path, hits) in &primary.branches {
            let lane = &output.branches[path];
            assert_eq!(hits.len(), lane.len());
            for (hit, component) in hits.iter().zip(lane) {
                let Value::Point(p) = hit else {
                    panic!("intersection must return points");
                };
                near(component.number().unwrap(), p[axis]);
            }
        }
    }
}

#[test]
fn curve_brep_ports_keep_existing_xyz_alignment_after_reopen_and_reverse() {
    let mut graph = Graph::default();
    let a = point(&mut graph, [-2., 0.25, 0.75]);
    let b = point(&mut graph, [2., 0.25, 0.75]);
    let line = graph.add(K::CurveLine, [100., 0.]).unwrap();
    let solid = graph.add(K::ExactBox, [100., 200.]).unwrap();
    for key in ["width", "depth", "height"] {
        graph.node_mut(solid).unwrap().params.insert(key.into(), 2.);
    }
    let hit = graph.add(K::ExactCurveBrep, [300., 0.]).unwrap();
    for (src, dst, key) in [
        (a, line, "a"),
        (b, line, "b"),
        (line, hit, "curve"),
        (solid, hit, "brep"),
    ] {
        graph.connect(src, dst, key).unwrap();
    }
    let sinks = [
        graph.add(K::Reroute, [500., 0.]).unwrap(),
        graph.add(K::Reroute, [500., 100.]).unwrap(),
        graph.add(K::Reroute, [500., 200.]).unwrap(),
    ];
    let mut doc = PortProject::from_legacy(Project::new("BCX audit", graph)).unwrap();
    for (port, sink) in [X_PORT, Y_PORT, Z_PORT].into_iter().zip(sinks) {
        doc.connect(endpoint(hit, port), sink, "value").unwrap();
    }
    let encoded = doc.encode().unwrap();
    let mut doc = PortProject::decode(&encoded).unwrap();
    let mut evaluator = PortEvaluator::default();
    let forward = [[-1., 0.25, 0.75], [1., 0.25, 0.75]];
    let ports = [
        endpoint(hit, Z_PORT),
        endpoint(hit, X_PORT),
        endpoint(hit, Y_PORT),
        PortRef::primary(hit),
    ];
    let first = evaluator.evaluate(&doc, &ports, &|| false).unwrap();
    assert_port_row(&first, hit, sinks, &forward);
    let mut reversed_requests = ports;
    reversed_requests.reverse();
    let second = evaluator
        .evaluate(&doc, &reversed_requests, &|| false)
        .unwrap();
    assert_port_row(&second, hit, sinks, &forward);

    set_point(&mut doc.project.graph, a, [2., 0.25, 0.75]);
    set_point(&mut doc.project.graph, b, [-2., 0.25, 0.75]);
    let reverse = evaluator.evaluate(&doc, &ports, &|| false).unwrap();
    assert_port_row(&reverse, hit, sinks, &[forward[1], forward[0]]);

    // Move the line outside the box; do not retain stale intersections.
    set_point(&mut doc.project.graph, a, [2., 3., 0.75]);
    set_point(&mut doc.project.graph, b, [-2., 3., 0.75]);
    let miss = evaluator.evaluate(&doc, &ports, &|| false).unwrap();
    for port in ports.into_iter().chain(sinks.map(PortRef::primary)) {
        assert_eq!(miss.outputs[&port].as_ref().unwrap().item_count(), 0);
    }
}

fn sheet(plane: &Plane, u: [f64; 2], v: [f64; 2]) -> Value {
    let region = Region2 {
        outer: Loop2::polygon(&[
            Vec2::new(u[0], v[0]),
            Vec2::new(u[1], v[0]),
            Vec2::new(u[1], v[1]),
            Vec2::new(u[0], v[1]),
        ]),
        holes: vec![],
    };
    let body = solidcraft_kernel::patch_region(plane, &region).unwrap();
    let brep = kb::BrepValue::new(body, &|| false).unwrap();
    assert!(!brep.is_closed());
    Value::Brep(Arc::new(brep))
}

#[test]
fn open_brep_intersection_curves_have_analytic_support_and_extent() {
    let xy = Plane::new(Vec3::ZERO, Vec3::X, Vec3::Y).unwrap();
    let yz = Plane::new(Vec3::ZERO, Vec3::Y, Vec3::Z).unwrap();
    let a = sheet(&xy, [-3., 3.], [-2., 4.]);
    let b = sheet(&yz, [-1., 2.], [-2., 2.]);
    for args in [[&a, &b], [&b, &a]] {
        let out = nurbs_nodes::run(K::ExactBrepBrep, &args, &|| false).unwrap();
        assert!(!out.is_empty());
        // Do not impose arbitrary polyline orientation or tessellation count.
        // The union of segments must cover exactly x=z=0, -1 <= y <= 2.
        let mut intervals = Vec::new();
        for value in out {
            let Value::Curve(curve) = value else {
                panic!("intersection curve expected: {value:?}");
            };
            assert!(!curve.closed);
            assert!(curve.points.len() >= 2);
            for p in &curve.points {
                near(p[0], 0.);
                near(p[2], 0.);
                assert!((-1. - TOL..=2. + TOL).contains(&p[1]));
            }
            for pair in curve.points.windows(2) {
                let (y0, y1) = (pair[0][1], pair[1][1]);
                assert!((y0 - y1).abs() > TOL, "zero-length section");
                intervals.push((y0.min(y1), y0.max(y1)));
            }
        }
        intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut end = -1.;
        for (lo, hi) in intervals {
            near(lo, end);
            end = hi;
        }
        near(end, 2.);
    }
    let away = Plane::new(Vec3::new(10., 0., 0.), Vec3::Y, Vec3::Z).unwrap();
    let gap = sheet(&away, [-1., 2.], [-2., 2.]);
    assert!(
        nurbs_nodes::run(K::ExactBrepBrep, &[&a, &gap], &|| false)
            .unwrap()
            .is_empty()
    );
    assert!(nurbs_nodes::run(K::ExactBrepBrep, &[&a, &b], &|| true).is_err());
}

fn layered_mesh(reverse: bool) -> Value {
    // Face insertion order deliberately differs from ray distance.
    let mut mesh = Mesh {
        vertices: Vec::new(),
        triangles: Vec::new(),
    };
    for z in [5., -2., 1., 3.] {
        let i = mesh.vertices.len() as u32;
        mesh.vertices
            .extend([[-1., -1., z], [1., -1., z], [0., 1., z]]);
        mesh.triangles.push([i, i + 1, i + 2]);
    }
    if reverse {
        mesh.triangles.reverse();
        for face in &mut mesh.triangles {
            face.swap(1, 2);
        }
    }
    Value::Mesh(Arc::new(mesh))
}

#[test]
fn mesh_ray_order_is_independent_of_face_order_and_direction_magnitude() {
    for reverse in [false, true] {
        let mesh = layered_mesh(reverse);
        for scale in [0.25, 1., 100.] {
            for (origin, direction, expected) in [
                (
                    [0.; 3],
                    [0., 0., scale],
                    [[0., 0., 1.], [0., 0., 3.], [0., 0., 5.]],
                ),
                (
                    [0., 0., 5.],
                    [0., 0., -scale],
                    [[0., 0., 5.], [0., 0., 3.], [0., 0., 1.]],
                ),
            ] {
                let out = gh_params_mesh::run_item(
                    K::MeshRayHits,
                    &[&mesh, &Value::Point(origin), &Value::Point(direction)],
                    &|| false,
                )
                .unwrap();
                if direction[2] < 0. {
                    // The fourth hit is behind the forward ray, but ahead of this reverse ray.
                    let mut expected = expected.to_vec();
                    expected.push([0., 0., -2.]);
                    expect_points(&out, &expected);
                } else {
                    expect_points(&out, &expected);
                }
            }
        }
        let miss = gh_params_mesh::run_item(
            K::MeshRayHits,
            &[
                &mesh,
                &Value::Point([3., 0., 0.]),
                &Value::Point([0., 0., 1.]),
            ],
            &|| false,
        )
        .unwrap();
        assert!(miss.is_empty());
        let origin = Value::Point([0.; 3]);
        let zero = Value::Point([0.; 3]);
        let up = Value::Point([0., 0., 1.]);
        assert!(
            gh_params_mesh::run_item(K::MeshRayHits, &[&mesh, &origin, &zero], &|| false).is_err()
        );
        assert!(
            gh_params_mesh::run_item(K::MeshRayHits, &[&mesh, &origin, &up], &|| true).is_err()
        );
    }
}
