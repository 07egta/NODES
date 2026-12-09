//! Native topology and node registration regression fixtures.
use nodes::kernel_bridge as kb;
use nodes::model::{NodeKind as K, Value};
use nodes::nurbs_nodes::run;
use solidcraft_kernel::nodes_topology as topo;
use std::sync::Arc;

fn go() -> bool {
    false
}

#[test]
fn native_box_topology_and_adjacency() {
    let b = kb::box_solid(10., 20., 30., &go).unwrap();
    let body = b.body();
    assert!(topo::topology_closed(body).unwrap());
    assert_eq!(topo::vertices(body, 8).unwrap().len(), 8);
    assert!(topo::vertices(body, 7).is_err());
    assert_eq!(b.face_count(), 6);
    assert_eq!(b.edge_count(), 12);
    for i in 0..6 {
        let edges = topo::face_edges(body, i).unwrap();
        assert_eq!(edges.len(), 4);
        assert!(edges.iter().all(|&e| e < 12));
        let neighbors = topo::face_neighbors(body, i).unwrap();
        assert_eq!(neighbors.len(), 4);
        assert!(!neighbors.contains(&i));
        for j in neighbors {
            assert!(topo::face_neighbors(body, j).unwrap().contains(&i));
        }
    }
}

#[test]
fn native_extraction_opening_and_reversal() {
    let b = Value::Brep(Arc::new(kb::box_solid(10., 20., 30., &go).unwrap()));
    let faces = run(K::ExactBrepFaces, &[&b, &Value::Number(-1.)], &go).unwrap();
    assert_eq!(faces.len(), 6);
    for value in &faces {
        let Value::Brep(face) = value else {
            panic!("expected B-rep")
        };
        assert_eq!(face.face_count(), 1);
        assert!(!face.body().is_mesh());
        assert!(!topo::topology_closed(face.body()).unwrap());
    }
    let open = run(K::ExactRemoveFace, &[&b, &Value::Number(0.)], &go).unwrap();
    let Value::Brep(sheet) = &open[0] else {
        panic!("expected B-rep")
    };
    assert_eq!(sheet.face_count(), 5);
    assert!(!topo::topology_closed(sheet.body()).unwrap());
    assert!(run(K::ExactReverseSheet, &[&open[0]], &go).is_ok());
    assert!(run(K::ExactReverseSheet, &[&b], &go).is_err());
    assert_eq!(
        run(K::ExactBrepTopologyClosed, &[&b], &go).unwrap(),
        vec![Value::Number(1.)]
    );
}

#[test]
fn curved_body_and_invalid_indices() {
    let b = kb::cylinder([0.; 3], [0., 0., 1.], 10., 20., &go).unwrap();
    let count = b.face_count();
    let value = Value::Brep(Arc::new(b));
    let faces = run(K::ExactBrepFaces, &[&value, &Value::Number(-1.)], &go).unwrap();
    assert_eq!(faces.len(), count);
    assert!(
        faces
            .iter()
            .all(|v| matches!(v, Value::Brep(b) if !b.body().is_mesh()))
    );
    for i in [f64::NAN, f64::INFINITY, -2., 0.5, 100_000.] {
        let args = [&value, &Value::Number(i)];
        assert!(run(K::ExactBrepFaces, &args, &go).is_err());
        assert!(run(K::ExactRemoveFace, &args, &go).is_err());
        assert!(run(K::ExactBrepFaceNeighbors, &args, &go).is_err());
    }
    assert!(run(K::ExactBrepFaces, &[&value, &Value::Number(0.)], &|| true).is_err());
}

#[test]
fn registration_and_serialization() {
    for kind in [
        K::ExactBrepFaces,
        K::ExactBrepVertices,
        K::ExactBrepFaceEdges,
        K::ExactBrepFaceNeighbors,
        K::ExactBrepTopologyClosed,
        K::ExactRemoveFace,
        K::ExactHealFace,
        K::ExactUntrimFace,
        K::ExactReverseSheet,
    ] {
        assert!(K::all().contains(&kind));
        assert!(nodes::nurbs_nodes::is_kind(kind));
        let encoded = serde_json::to_string(&kind).unwrap();
        assert_eq!(serde_json::from_str::<K>(&encoded).unwrap(), kind);
        assert_ne!(kind.spec().label, "不明なノード");
    }
}
