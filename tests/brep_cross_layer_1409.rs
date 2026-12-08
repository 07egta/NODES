//! Cross-layer B-rep regression on the ordinary graph and existing native API (#1409).
use nodes::engine::Evaluator;
use nodes::kernel_bridge as kb;
use nodes::model::{Graph, NodeKind as K, Tree, Value};
use nodes::nurbs_nodes::run;
use nodes::persistence::{Project, decode_project};
use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
use solidcraft_kernel::{self as sk, Body, nodes_topology as topo};
use std::sync::Arc;

const TOL: f64 = 1e-7;

fn go() -> bool {
    false
}

fn near(got: f64, expected: f64) {
    assert!(
        got.is_finite() && (got - expected).abs() <= TOL,
        "{got} != {expected}"
    );
}

fn point_near(got: [f64; 3], expected: [f64; 3]) {
    for (a, b) in got.into_iter().zip(expected) {
        near(a, b);
    }
}

fn number(value: &Value) -> f64 {
    let Value::Number(n) = value else {
        panic!("expected number")
    };
    *n
}

fn point(value: &Value) -> [f64; 3] {
    let Value::Point(p) = value else {
        panic!("expected point")
    };
    *p
}

fn brep(value: &Value) -> &kb::BrepValue {
    let Value::Brep(b) = value else {
        panic!("expected native B-rep")
    };
    assert!(!b.body().is_mesh());
    b
}

fn items(tree: &Tree) -> Vec<&Value> {
    tree.branches.values().flatten().collect()
}

fn rectangular_region() -> Region2 {
    Region2 {
        outer: Loop2::polygon(&[
            Vec2::ZERO,
            Vec2::new(12., 0.),
            Vec2::new(12., 8.),
            Vec2::new(0., 8.),
        ]),
        holes: vec![
            Loop2::polygon(&[
                Vec2::new(7., 1.),
                Vec2::new(10., 1.),
                Vec2::new(10., 3.),
                Vec2::new(7., 3.),
            ])
            .reversed(),
        ],
    }
}

fn roundtrip_native(body: &Body) -> Body {
    let snapshot = body.topology_snapshot().unwrap().to_portable();
    let bytes = sk::encode_native_body(body).unwrap();
    let restored = sk::decode_native_body(&bytes).unwrap();
    assert!(!restored.is_mesh());
    assert_eq!(
        restored.topology_snapshot().unwrap().to_portable(),
        snapshot,
        "ordered native face, edge, vertex and trim records must survive"
    );
    restored
}

// Compare a face's reported neighbors against the independent edge incidence
// relation. This catches a valid-looking list with mismatched face/edge IDs.
fn check_incidence(body: &Body, expected_faces: usize, expected_edges: usize) {
    assert_eq!(body.face_count(), expected_faces);
    assert_eq!(body.edge_count(), expected_edges);
    let boundaries: Vec<_> = (0..expected_faces)
        .map(|i| topo::face_edges(body, i).unwrap())
        .collect();
    let mut uses = vec![0; expected_edges];
    for (i, edges) in boundaries.iter().enumerate() {
        assert!(!edges.is_empty());
        let copied = topo::copy_face(body, i).unwrap();
        assert_eq!(copied.face_count(), 1);
        assert_eq!(copied.edge_count(), edges.len());
        for &edge in edges {
            uses[edge] += 1;
        }
        let expected: Vec<_> = boundaries
            .iter()
            .enumerate()
            .filter(|(j, other)| *j != i && other.iter().any(|e| edges.contains(e)))
            .map(|(j, _)| j)
            .collect();
        assert_eq!(topo::face_neighbors(body, i).unwrap(), expected);
    }
    assert!(uses.iter().all(|&count| count == 2));
}

#[test]
fn asymmetric_hole_keeps_incidence_and_analytic_measures_after_native_reopen() {
    let body = sk::extrude(&Plane::XY, &[rectangular_region()], 0., 5.)
        .unwrap()
        .remove(0);
    let restored = roundtrip_native(&body);
    let mut original_faces = Vec::new();
    for b in [&body, &restored] {
        assert!(topo::topology_closed(b).unwrap());
        check_incidence(b, 10, 24);
        assert_eq!(topo::vertices(b, 16).unwrap().len(), 16);

        let value = Value::Brep(Arc::new(kb::BrepValue::new(b.clone(), &go).unwrap()));
        let area = run(K::ExactArea, &[&value], &go).unwrap();
        near(number(&area[0]), 430.);
        let volume = run(K::ExactVolume, &[&value], &go).unwrap();
        near(number(&volume[0]), 450.);
        let center = run(K::ExactCentroid, &[&value], &go).unwrap();
        point_near(point(&center[0]), [525. / 90., 372. / 90., 2.5]);

        let faces = run(K::ExactBrepFaces, &[&value, &Value::Number(-1.)], &go).unwrap();
        assert_eq!(faces.len(), 10);
        let mut areas = Vec::new();
        let mut area_moment = [0.; 3];
        for face in &faces {
            assert!(!brep(face).native_is_closed());
            let a = number(&run(K::ExactArea, &[face], &go).unwrap()[0]);
            let p = point(&run(K::ExactCentroid, &[face], &go).unwrap()[0]);
            areas.push(a);
            for (m, c) in area_moment.iter_mut().zip(p) {
                *m += a * c;
            }
        }
        near(areas.iter().sum(), 430.);
        point_near(
            area_moment.map(|m| m / 430.),
            [2675. / 430., 1644. / 430., 2.5],
        );
        // Comparing ordered face areas across the two native snapshots also
        // guards against changing the face selection index during reopening.
        if original_faces.is_empty() {
            original_faces = areas;
        } else {
            for (a, b) in areas.into_iter().zip(original_faces.iter().copied()) {
                near(a, b);
            }
        }
    }
}

#[test]
fn open_trimmed_sheet_has_area_center_but_no_volume() {
    let body = sk::patch_region(&Plane::XY, &rectangular_region()).unwrap();
    let restored = roundtrip_native(&body);
    let value = Value::Brep(Arc::new(kb::BrepValue::new(restored, &go).unwrap()));
    let b = brep(&value);
    assert!(!topo::topology_closed(b.body()).unwrap());
    assert_eq!(b.face_count(), 1);
    assert_eq!(b.edge_count(), 8);
    let snapshot = b.body().topology_snapshot().unwrap().to_portable();
    let loops = &snapshot.shells[0].faces[0].loops;
    assert_eq!(loops.len(), 2);
    assert!(loops.iter().all(|wire| wire.len() == 4));
    near(
        number(&run(K::ExactArea, &[&value], &go).unwrap()[0]),
        90.,
    );
    point_near(
        point(&run(K::ExactCentroid, &[&value], &go).unwrap()[0]),
        [525. / 90., 372. / 90., 0.],
    );
    assert!(run(K::ExactVolume, &[&value], &go).is_err());
}

#[test]
fn ordinary_graph_analysis_and_baked_primary_values_survive_project_reload() {
    let mut graph = Graph::default();
    let source = graph.add(K::ExactBox, [0.; 2]).unwrap();
    for (key, n) in [("width", 10.), ("depth", 20.), ("height", 30.)] {
        graph.node_mut(source).unwrap().params.insert(key.into(), n);
    }
    let mut ids = Vec::new();
    for kind in [
        K::ExactBrepFaces,
        K::ExactBrepVertices,
        K::ExactBrepFaceEdges,
        K::ExactBrepFaceNeighbors,
        K::ExactArea,
        K::ExactVolume,
        K::ExactCentroid,
    ] {
        let id = graph.add(kind, [0.; 2]).unwrap();
        graph.connect(source, id, "brep").unwrap();
        ids.push(id);
    }
    let face_area = graph.add(K::ExactArea, [0.; 2]).unwrap();
    graph.connect(ids[0], face_area, "brep").unwrap();
    graph.validate().unwrap();

    let before = Evaluator::default().evaluate(&graph, &go);
    let faces = items(before.outputs[&ids[0]].as_ref().unwrap());
    assert_eq!(faces.len(), 6);
    let vertices = items(before.outputs[&ids[1]].as_ref().unwrap());
    assert_eq!(vertices.len(), 8);
    for p in vertices {
        let [x, y, z] = point(p);
        near(x.abs(), 5.);
        near(y.abs(), 10.);
        assert!(z.abs() <= TOL || (z - 30.).abs() <= TOL);
    }
    for id in &ids[2..4] {
        assert_eq!(before.outputs[id].as_ref().unwrap().item_count(), 4);
    }
    near(
        number(items(before.outputs[&ids[4]].as_ref().unwrap())[0]),
        2200.,
    );
    near(
        number(items(before.outputs[&ids[5]].as_ref().unwrap())[0]),
        6000.,
    );
    point_near(
        point(items(before.outputs[&ids[6]].as_ref().unwrap())[0]),
        [0., 0., 15.],
    );

    // B-rep fixing uses the existing STEP codec, not native persistent IDs.
    // Keep the downstream area node live to catch lost or reordered faces.
    for &id in &ids {
        graph
            .bake_node(id, before.outputs[&id].as_ref().unwrap())
            .unwrap();
    }
    let bytes = serde_json::to_vec(&Project::new("B-rep analysis", graph)).unwrap();
    let project = decode_project(&bytes).unwrap();
    let after = Evaluator::default().evaluate(&project.graph, &go);
    for id in &ids[1..] {
        assert_eq!(before.outputs[id], after.outputs[id]);
    }
    let reopened_faces = items(after.outputs[&ids[0]].as_ref().unwrap());
    assert_eq!(reopened_faces.len(), faces.len());
    for face in reopened_faces {
        let b = brep(face);
        assert_eq!(b.face_count(), 1);
        assert_eq!(b.edge_count(), 4);
        assert!(!b.native_is_closed());
    }
    let expected_areas = items(before.outputs[&face_area].as_ref().unwrap());
    let actual_areas = items(after.outputs[&face_area].as_ref().unwrap());
    assert_eq!(actual_areas.len(), 6);
    assert_eq!(actual_areas.len(), expected_areas.len());
    near(actual_areas.iter().map(|v| number(v)).sum(), 2200.);
    for (a, b) in actual_areas.into_iter().zip(expected_areas) {
        near(number(a), number(b));
    }
}

#[test]
fn degenerate_solid_and_mesh_proxy_do_not_fabricate_native_topology() {
    for width in [0., -1., f64::NAN, f64::INFINITY] {
        assert!(kb::box_solid(width, 20., 30., &go).is_err());
    }
    let body = sk::mesh_body(&[Vec3::ZERO, Vec3::X, Vec3::Y], &[[0, 1, 2]]).unwrap();
    assert!(body.topology_snapshot().is_err());
    assert!(topo::face_edges(&body, 0).is_err());
    assert!(topo::vertices(&body, 10).is_err());
    let value = Value::Brep(Arc::new(kb::BrepValue::new(body, &go).unwrap()));
    assert!(run(K::ExactBrepFaces, &[&value, &Value::Number(-1.)], &go).is_err());
    assert!(run(K::ExactBrepVertices, &[&value], &go).is_err());
    assert!(run(K::ExactVolume, &[&value], &go).is_err());
}
