use nodes::cad_scene::{CadDiagnostic, CadMetadata, IDENTITY_TRANSFORM, SourceSlot};
use nodes::curve_geometry::CurveGeometry;
use nodes::engine::Evaluator;
use nodes::kernel_bridge;
use nodes::model::{Graph, Mesh, NodeKind, Tree, Value};
use nodes::persistence::{self, History, Project};
use nodes::subd::Cage;
use nodes::surface_kernel::{ExactSurface, Surface, SurfaceValue};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

fn project() -> Project {
    Project::new("CAD", Graph::default())
}

fn mesh(x: f64) -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices: vec![[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.]],
        triangles: vec![[0, 1, 2]],
    }))
}

fn slot(node: u64) -> SourceSlot {
    SourceSlot {
        node,
        path: vec![0],
        index: 0,
    }
}

#[test]
fn graph_free_objects_persist_metadata_transform_and_identity() {
    let mut p = project();
    let metadata = CadMetadata {
        name: "部品A".into(),
        layer: "製品/外装".into(),
        color: [10, 20, 30, 128],
        attributes: BTreeMap::from([("part".into(), "A-01".into())]),
    };
    let id = p
        .cad_insert(&mesh(0.), metadata.clone(), &|| false)
        .unwrap();
    let mut transform = IDENTITY_TRANSFORM;
    transform[0][3] = 12.;
    p.cad_set_transform(id, transform, &|| false).unwrap();
    assert!(p.graph.nodes.is_empty());
    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let mut restored = persistence::decode_project(&bytes).unwrap();
    assert_eq!(p, restored);
    let object = restored.cad_scene.get(id).unwrap();
    assert_eq!(object.metadata(), &metadata);
    assert_eq!(object.geometry_type(), Some(mesh(0.).kind()));
    assert_eq!(object.transform(), transform);
    assert_eq!(object.local_value(&|| false).unwrap(), mesh(0.));
    assert_eq!(object.world_value(&|| false).unwrap(), mesh(12.));
    restored.cad_remove(id).unwrap();
    let mut restored =
        persistence::decode_project(&persistence::encode_normal_copy(&restored).unwrap()).unwrap();
    let new = restored.cad_insert(&mesh(0.), metadata, &|| false).unwrap();
    assert!(new > id);
}

#[test]
fn old_v1_omits_scene_and_loads_without_migration() {
    let p = project();
    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(json.get("cad_scene").is_none());
    assert_eq!(persistence::decode_project(&bytes).unwrap(), p);
}

#[test]
fn exact_geometry_round_trips_without_mesh_fallback() {
    let mut p = project();
    let curve = kernel_bridge::curve_value(
        CurveGeometry::circle([0., 0., 0.], [0., 0., 1.], 3.).unwrap(),
        &|| false,
    )
    .unwrap();
    let surface = Surface::from_exact_form(ExactSurface::Nurbs {
        nu: 2,
        nv: 2,
        pu: 1,
        pv: 1,
        ku: vec![0., 0., 1., 1.],
        kv: vec![0., 0., 1., 1.],
        points: vec![[0., 0., 0.], [0., 2., 0.], [3., 0., 0.], [3., 2., 1.]],
        weights: vec![1.; 4],
    })
    .unwrap();
    let body = kernel_bridge::box_solid(2., 3., 4., &|| false).unwrap();
    let cage = Cage::box_cage(3., 4., 5., &|| false).unwrap();
    let values = [
        Value::Curve(Arc::new(curve)),
        Value::Surface(Arc::new(SurfaceValue::new(surface, &|| false).unwrap())),
        Value::Brep(Arc::new(body)),
        mesh(0.),
        Value::Cage(Arc::new(cage)),
    ];
    for value in &values {
        let source = p.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
        p.graph
            .bake_node(source, &Tree::single(value.clone()))
            .unwrap();
        let graph_before = p.graph.clone();
        p.cad_bake(slot(source), CadMetadata::default(), &|| false)
            .unwrap();
        assert_eq!(p.graph, graph_before);
    }
    let p = persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap();
    for (object, expected) in p.cad_scene.objects().iter().zip(&values) {
        let actual = object.local_value(&|| false).unwrap();
        assert_eq!(object.geometry_type(), Some(expected.kind()));
        assert_eq!(actual.kind(), expected.kind());
        match (actual, expected) {
            (Value::Curve(a), Value::Curve(b)) => {
                assert!(a.geometry.is_some());
                assert_eq!(a.geometry, b.geometry);
            }
            (Value::Surface(a), Value::Surface(b)) => {
                assert_eq!(
                    a.geometry().exact_form().unwrap(),
                    b.geometry().exact_form().unwrap()
                );
            }
            (Value::Brep(a), Value::Brep(b)) => {
                assert_eq!(a.face_count(), b.face_count());
                assert!((a.volume().unwrap() - b.volume().unwrap()).abs() < 1e-6);
            }
            (Value::Cage(a), Value::Cage(b)) => {
                assert_eq!(a.vertices(), b.vertices());
                assert_eq!(a.faces(), b.faces());
                assert_eq!(a.creases(), b.creases());
            }
            (a, b) => assert_eq!(&a, b),
        }
    }
}

#[test]
fn independent_bake_reference_refresh_and_detach() {
    let mut p = project();
    let source = p.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    p.graph.bake_node(source, &Tree::single(mesh(0.))).unwrap();
    let original_graph = p.graph.clone();
    let id = p
        .cad_bake(slot(source), CadMetadata::default(), &|| false)
        .unwrap();
    assert_eq!(p.graph, original_graph);
    let reference = p.cad_reference(id, [100., 0.], &|| false).unwrap();
    let sink = p.graph.add(NodeKind::Reroute, [200., 0.]).unwrap();
    p.cad_connect(reference, sink, "value").unwrap();
    p.cad_replace_geometry(id, &mesh(7.), &|| false).unwrap();
    assert!(
        p.cad_scene
            .diagnostics(&p.graph)
            .contains(&CadDiagnostic::StaleReference {
                object: id,
                node: reference,
            })
    );
    let eval = |p: &Project| Evaluator::default().evaluate(&p.graph, &|| false);
    assert_eq!(eval(&p).outputs[&sink], Ok(Tree::single(mesh(0.))));
    p.cad_refresh_reference(reference, &|| false).unwrap();
    let evaluation = eval(&p);
    assert_eq!(evaluation.outputs[&sink], Ok(Tree::single(mesh(7.))));
    assert_eq!(evaluation.outputs[&source], Ok(Tree::single(mesh(0.))));
    let mut p = persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap();
    assert_eq!(eval(&p).outputs[&sink], Ok(Tree::single(mesh(7.))));
    assert!(p.cad_remove(id).is_err());
    p.cad_detach_reference(reference).unwrap();
    p.cad_remove(id).unwrap();
    assert_eq!(eval(&p).outputs[&sink], Ok(Tree::single(mesh(7.))));
}

#[test]
fn refresh_cycles_rejected_and_missing_sources_preserved() {
    let mut p = project();
    let upstream = p.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    p.graph
        .bake_node(upstream, &Tree::single(mesh(0.)))
        .unwrap();
    let source = p.graph.add(NodeKind::Reroute, [50., 0.]).unwrap();
    p.graph.connect(upstream, source, "value").unwrap();
    let id = p
        .cad_bake(slot(source), CadMetadata::default(), &|| false)
        .unwrap();
    let reference = p.cad_reference(id, [100., 0.], &|| false).unwrap();
    let before = p.clone();
    assert!(p.cad_connect(reference, source, "value").is_err());
    assert_eq!(p, before);
    // A graph-only caller cannot persist a potential refresh cycle either.
    p.graph.connect(reference, source, "value").unwrap();
    assert!(persistence::encode_normal_copy(&p).is_err());
    p.graph.connect(upstream, source, "value").unwrap();
    p.graph.remove(source);
    assert!(
        p.cad_scene
            .diagnostics(&p.graph)
            .contains(&CadDiagnostic::MissingSource {
                object: id,
                node: source,
            })
    );
    let before = p.clone();
    assert!(p.cad_refresh_source(id, &|| false).is_err());
    assert_eq!(p, before);
    p.cad_detach_source(id).unwrap();
    assert_eq!(
        p.cad_scene.get(id).unwrap().local_value(&|| false).unwrap(),
        mesh(0.)
    );
    p.graph.remove(reference);
    assert!(
        p.cad_scene
            .diagnostics(&p.graph)
            .contains(&CadDiagnostic::MissingReferenceNode {
                object: id,
                node: reference,
            })
    );
    p.cad_detach_reference(reference).unwrap();
    p.cad_remove(id).unwrap();
}

#[test]
fn invalid_edits_cancel_atomically_and_history_uses_project_snapshots() {
    let mut p = project();
    let mut history = History::default();
    history.checkpoint(&p);
    let id = p
        .cad_insert(&mesh(1.), CadMetadata::default(), &|| false)
        .unwrap();
    let before = p.clone();
    let mut bad = IDENTITY_TRANSFORM;
    bad[0][0] = 0.;
    assert!(p.cad_set_transform(id, bad, &|| false).is_err());
    assert!(
        p.cad_replace_geometry(id, &Value::Number(2.), &|| false)
            .is_err()
    );
    assert!(p.cad_replace_geometry(id, &mesh(2.), &|| true).is_err());
    assert_eq!(p, before);
    assert!(history.undo(&mut p));
    assert!(p.cad_scene.objects().is_empty());
    assert!(history.redo(&mut p));
    assert_eq!(p, before);
}

#[test]
fn source_refresh_preserves_object_identity_placement_and_metadata() {
    let mut p = project();
    let source = p.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    p.graph.bake_node(source, &Tree::single(mesh(0.))).unwrap();
    let metadata = CadMetadata {
        name: "独立部品".into(),
        layer: "外装".into(),
        color: [20, 30, 40, 255],
        attributes: BTreeMap::from([("part".into(), "A-02".into())]),
    };
    let id = p
        .cad_bake(slot(source), metadata.clone(), &|| false)
        .unwrap();
    let mut transform = IDENTITY_TRANSFORM;
    transform[0][3] = 10.;
    p.cad_set_transform(id, transform, &|| false).unwrap();
    let reference = p.cad_reference(id, [100., 0.], &|| false).unwrap();
    p.graph.unbake_node(source).unwrap();
    p.graph.bake_node(source, &Tree::single(mesh(3.))).unwrap();
    assert_eq!(
        p.cad_scene.get(id).unwrap().local_value(&|| false).unwrap(),
        mesh(0.)
    );
    let before_refresh = p.graph.clone();
    p.cad_refresh_source(id, &|| false).unwrap();
    assert_eq!(p.graph, before_refresh);
    let object = p.cad_scene.get(id).unwrap();
    assert_eq!(object.id(), id);
    assert_eq!(object.metadata(), &metadata);
    assert_eq!(object.transform(), transform);
    assert_eq!(object.local_value(&|| false).unwrap(), mesh(3.));
    assert_eq!(object.world_value(&|| false).unwrap(), mesh(13.));
    let evaluation = Evaluator::default().evaluate(&p.graph, &|| false);
    assert_eq!(evaluation.outputs[&reference], Ok(Tree::single(mesh(10.))));
    p.cad_refresh_reference(reference, &|| false).unwrap();
    let evaluation = Evaluator::default().evaluate(&p.graph, &|| false);
    assert_eq!(evaluation.outputs[&reference], Ok(Tree::single(mesh(13.))));
    p.cad_detach_source(id).unwrap();
    let before = p.clone();
    assert!(p.cad_refresh_source(id, &|| false).is_err());
    assert_eq!(p, before);
}

#[test]
fn manually_rebaked_reference_is_diagnosed_and_never_overwritten() {
    let mut p = project();
    let id = p
        .cad_insert(&mesh(0.), CadMetadata::default(), &|| false)
        .unwrap();
    let reference = p.cad_reference(id, [100., 0.], &|| false).unwrap();
    p.graph.unbake_node(reference).unwrap();
    p.graph
        .bake_node(reference, &Tree::single(mesh(99.)))
        .unwrap();
    p.cad_replace_geometry(id, &mesh(8.), &|| false).unwrap();
    let mut p = persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap();
    assert!(
        p.cad_scene
            .diagnostics(&p.graph)
            .contains(&CadDiagnostic::ChangedReferenceNode {
                object: id,
                node: reference,
            })
    );
    let before = p.clone();
    assert!(p.cad_refresh_reference(reference, &|| false).is_err());
    assert_eq!(p, before);
    p.cad_detach_reference(reference).unwrap();
    let evaluation = Evaluator::default().evaluate(&p.graph, &|| false);
    assert_eq!(evaluation.outputs[&reference], Ok(Tree::single(mesh(99.))));
}

#[test]
fn undo_then_branch_does_not_recycle_cad_ids_even_after_reload() {
    let mut p = project();
    let mut history = History::default();
    history.checkpoint(&p);
    let retired = p
        .cad_insert(&mesh(0.), CadMetadata::default(), &|| false)
        .unwrap();
    assert!(history.undo(&mut p));
    assert!(p.cad_scene.get(retired).is_none());
    assert!(history.redo(&mut p));
    assert!(p.cad_scene.get(retired).is_some());
    assert!(history.undo(&mut p));
    history.checkpoint(&p);
    let mut p = persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap();
    let replacement = p
        .cad_insert(&mesh(4.), CadMetadata::default(), &|| false)
        .unwrap();
    assert!(replacement > retired);
    assert!(p.cad_scene.get(retired).is_none());
    assert!(!history.can_redo());
}

#[test]
fn subd_placement_and_reference_round_trip_keep_control_cage_and_sharpness() {
    let base = Cage::box_cage(3., 4., 5., &|| false).unwrap();
    let face = &base.faces()[0];
    let edge = (face[0].min(face[1]), face[0].max(face[1]));
    let hard = (face[1].min(face[2]), face[1].max(face[2]));
    let sharpness = BTreeMap::from([(edge, 1.5)]);
    let creases = BTreeSet::from([hard]);
    let cage = Cage::from_stored(
        base.vertices().to_vec(),
        base.faces().to_vec(),
        creases.clone(),
        sharpness.clone(),
        &|| false,
    )
    .unwrap();
    let mut p = project();
    let id = p
        .cad_insert(
            &Value::Cage(Arc::new(cage)),
            CadMetadata::default(),
            &|| false,
        )
        .unwrap();
    let mut transform = IDENTITY_TRANSFORM;
    transform[0][3] = 10.;
    transform[2][2] = 2.;
    p.cad_set_transform(id, transform, &|| false).unwrap();
    let node = p.cad_reference(id, [100., 0.], &|| false).unwrap();
    let p = persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap();
    let expected: Vec<_> = base
        .vertices()
        .iter()
        .map(|&[x, y, z]| [x + 10., y, 2. * z])
        .collect();
    let evaluation = Evaluator::default().evaluate(&p.graph, &|| false);
    let world = p.cad_scene.get(id).unwrap().world_value(&|| false).unwrap();
    let snapshot = &evaluation.outputs[&node].as_ref().unwrap().branches[&vec![0]][0];
    for value in [&world, snapshot] {
        let Value::Cage(actual) = value else {
            panic!("expected an exact polygon control cage, not a preview mesh");
        };
        assert_eq!(actual.vertices(), expected.as_slice());
        assert_eq!(actual.faces(), base.faces());
        assert_eq!(actual.creases(), &creases);
        assert_eq!(actual.semi_sharp_edges(), &sharpness);
    }
    let local = p.cad_scene.get(id).unwrap().local_value(&|| false).unwrap();
    let Value::Cage(local) = local else {
        panic!("expected local cage");
    };
    assert_eq!(local.vertices(), base.vertices());
}

#[test]
fn duplicate_retains_exact_shape_metadata_and_placement_without_links() {
    let mut p = project();
    let source = p.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    let form = ExactSurface::Nurbs {
        nu: 2,
        nv: 2,
        pu: 1,
        pv: 1,
        ku: vec![0., 0., 1., 1.],
        kv: vec![0., 0., 1., 1.],
        points: vec![[0., 0., 0.], [0., 2., 0.], [3., 0., 0.], [3., 2., 1.]],
        weights: vec![1.; 4],
    };
    let surface = Surface::from_exact_form(form.clone()).unwrap();
    let value = Value::Surface(Arc::new(SurfaceValue::new(surface, &|| false).unwrap()));
    p.graph.bake_node(source, &Tree::single(value)).unwrap();
    let metadata = CadMetadata {
        name: "曲面".into(),
        layer: "製品/外装".into(),
        color: [1, 2, 3, 128],
        attributes: BTreeMap::from([("part".into(), "001".into())]),
    };
    let id = p
        .cad_bake(slot(source), metadata.clone(), &|| false)
        .unwrap();
    let mut transform = IDENTITY_TRANSFORM;
    transform[0][3] = 12.;
    p.cad_set_transform(id, transform, &|| false).unwrap();
    let reference = p.cad_reference(id, [100., 0.], &|| false).unwrap();
    let before = p.clone();
    assert!(p.cad_duplicate(id, &|| true).is_err());
    assert_eq!(p, before);
    let copy = p.cad_duplicate(id, &|| false).unwrap();
    assert!(copy > id);
    assert_eq!(p.graph, before.graph);
    assert_eq!(p.cad_scene.references(), before.cad_scene.references());
    let original = p.cad_scene.get(id).unwrap();
    let duplicate = p.cad_scene.get(copy).unwrap();
    assert!(original.source().is_some());
    assert!(duplicate.source().is_none());
    assert_eq!(duplicate.revision(), 0);
    assert_eq!(duplicate.metadata(), &metadata);
    assert_eq!(duplicate.transform(), transform);
    p.cad_set_metadata(id, CadMetadata::default()).unwrap();
    p.cad_set_transform(id, IDENTITY_TRANSFORM, &|| false)
        .unwrap();
    p.graph.remove(source);
    p.cad_detach_reference(reference).unwrap();
    p.cad_remove(id).unwrap();
    let before = p.clone();
    assert!(p.cad_duplicate(id, &|| false).is_err());
    assert_eq!(p, before);
    let p = persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap();
    assert!(p.cad_scene.get(id).is_none());
    let duplicate = p.cad_scene.get(copy).unwrap();
    assert_eq!(duplicate.metadata(), &metadata);
    assert_eq!(duplicate.transform(), transform);
    assert!(duplicate.source().is_none());
    assert!(p.cad_scene.references().is_empty());
    let Value::Surface(local) = duplicate.local_value(&|| false).unwrap() else {
        panic!("expected exact local NURBS surface");
    };
    assert_eq!(local.geometry().exact_form().unwrap(), form);
    let Value::Surface(world) = duplicate.world_value(&|| false).unwrap() else {
        panic!("expected exact placed NURBS surface");
    };
    let ExactSurface::Nurbs { points, .. } = world.geometry().exact_form().unwrap() else {
        panic!("expected NURBS parameters, not a preview mesh");
    };
    assert_eq!(
        points,
        vec![[12., 0., 0.], [12., 2., 0.], [15., 0., 0.], [15., 2., 1.]]
    );
    let evaluation = Evaluator::default().evaluate(&p.graph, &|| false);
    let snapshot = &evaluation.outputs[&reference].as_ref().unwrap().branches[&vec![0]][0];
    let Value::Surface(snapshot) = snapshot else {
        panic!("detached reference lost its precise snapshot");
    };
    assert_eq!(
        snapshot.geometry().exact_form().unwrap(),
        world.geometry().exact_form().unwrap()
    );
}

#[test]
fn manually_changed_reference_has_no_impossible_refresh_dependency() {
    let mut p = project();
    let upstream = p.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    p.graph
        .bake_node(upstream, &Tree::single(mesh(0.)))
        .unwrap();
    let source = p.graph.add(NodeKind::Reroute, [50., 0.]).unwrap();
    p.graph.connect(upstream, source, "value").unwrap();
    let id = p
        .cad_bake(slot(source), CadMetadata::default(), &|| false)
        .unwrap();
    let reference = p.cad_reference(id, [100., 0.], &|| false).unwrap();
    let before = p.clone();
    assert!(p.cad_connect(reference, source, "value").is_err());
    assert_eq!(p, before);

    p.graph.unbake_node(reference).unwrap();
    p.graph
        .bake_node(reference, &Tree::single(mesh(9.)))
        .unwrap();
    // This node cannot refresh from the CAD object anymore. Its retained
    // diagnostic link must not be mistaken for an executable dependency.
    p.cad_connect(reference, source, "value").unwrap();
    p.cad_refresh_source(id, &|| false).unwrap();
    let mut p = persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap();
    assert!(
        p.cad_scene
            .diagnostics(&p.graph)
            .contains(&CadDiagnostic::ChangedReferenceNode {
                object: id,
                node: reference,
            })
    );
    let before = p.clone();
    assert!(p.cad_refresh_reference(reference, &|| false).is_err());
    assert_eq!(p, before);
    assert_eq!(
        p.cad_scene.get(id).unwrap().local_value(&|| false).unwrap(),
        mesh(9.)
    );
    p.cad_detach_reference(reference).unwrap();
    p.cad_remove(id).unwrap();
    let evaluation = Evaluator::default().evaluate(&p.graph, &|| false);
    assert_eq!(evaluation.outputs[&source], Ok(Tree::single(mesh(9.))));
}

fn legacy_reference_bytes(project: &Project) -> Vec<u8> {
    let bytes = persistence::encode_normal_copy(project).unwrap();
    let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let references = json["cad_scene"]["references"].as_array_mut().unwrap();
    assert!(!references.is_empty());
    for reference in references {
        reference
            .as_object_mut()
            .unwrap()
            .remove("snapshot_fingerprint");
    }
    serde_json::to_vec(&json).unwrap()
}

#[test]
fn legacy_reference_without_fingerprint_is_unverifiable_and_never_refreshes() {
    let mut p = project();
    let id = p
        .cad_insert(&mesh(0.), CadMetadata::default(), &|| false)
        .unwrap();
    let reference = p.cad_reference(id, [100., 0.], &|| false).unwrap();
    let legacy = legacy_reference_bytes(&p);

    let mut loaded = persistence::decode_project(&legacy).unwrap();
    let diagnostics = loaded.cad_scene.diagnostics(&loaded.graph);
    assert_eq!(
        diagnostics,
        vec![CadDiagnostic::ChangedReferenceNode {
            object: id,
            node: reference,
        }],
        "{diagnostics:?}"
    );

    assert_eq!(
        loaded
            .cad_scene
            .get(id)
            .unwrap()
            .local_value(&|| false)
            .unwrap(),
        mesh(0.)
    );
    let evaluation = Evaluator::default().evaluate(&loaded.graph, &|| false);
    assert_eq!(evaluation.outputs[&reference], Ok(Tree::single(mesh(0.))));

    // Object drift alone never attests the legacy snapshot or lets refresh
    // overwrite the frozen node.
    loaded
        .cad_replace_geometry(id, &mesh(7.), &|| false)
        .unwrap();
    let diagnostics = loaded.cad_scene.diagnostics(&loaded.graph);
    assert_eq!(
        diagnostics,
        vec![CadDiagnostic::ChangedReferenceNode {
            object: id,
            node: reference,
        }],
        "{diagnostics:?}"
    );
    let before = loaded.clone();
    let error = loaded
        .cad_refresh_reference(reference, &|| false)
        .unwrap_err();
    assert!(error.contains("確認できない"), "{error}");
    assert_eq!(loaded, before);
    assert_eq!(
        loaded
            .cad_scene
            .get(id)
            .unwrap()
            .local_value(&|| false)
            .unwrap(),
        mesh(7.)
    );
    let evaluation = Evaluator::default().evaluate(&loaded.graph, &|| false);
    assert_eq!(evaluation.outputs[&reference], Ok(Tree::single(mesh(0.))));

    // Saving preserves the omission instead of inventing a checksum.
    let saved = persistence::encode_normal_copy(&loaded).unwrap();
    let saved_json: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    assert!(
        saved_json["cad_scene"]["references"][0]
            .get("snapshot_fingerprint")
            .is_none()
    );
    let mut reloaded = persistence::decode_project(&saved).unwrap();
    assert!(reloaded.cad_scene.diagnostics(&reloaded.graph).contains(
        &CadDiagnostic::ChangedReferenceNode {
            object: id,
            node: reference,
        }
    ));
    assert!(
        reloaded
            .cad_refresh_reference(reference, &|| false)
            .is_err()
    );

    // Explicit detach/recreate is the supported path back to a verified link.
    reloaded.cad_detach_reference(reference).unwrap();
    let fresh = reloaded.cad_reference(id, [200., 0.], &|| false).unwrap();
    assert!(reloaded.cad_scene.diagnostics(&reloaded.graph).is_empty());
    reloaded.cad_refresh_reference(fresh, &|| false).unwrap();
}

#[test]
fn legacy_reference_drifted_node_is_not_attested_or_overwritten() {
    let mut p = project();
    let id = p
        .cad_insert(&mesh(0.), CadMetadata::default(), &|| false)
        .unwrap();
    let reference = p.cad_reference(id, [100., 0.], &|| false).unwrap();

    // Build a legacy file whose frozen node was already re-baked with unrelated
    // geometry while the CAD object still holds its old snapshot.
    let legacy = legacy_reference_bytes(&p);
    let mut drifted = persistence::decode_project(&legacy).unwrap();
    drifted.graph.unbake_node(reference).unwrap();
    drifted
        .graph
        .bake_node(reference, &Tree::single(mesh(99.)))
        .unwrap();
    let drifted_bytes = persistence::encode_normal_copy(&drifted).unwrap();
    let drifted_json: serde_json::Value = serde_json::from_slice(&drifted_bytes).unwrap();
    assert!(
        drifted_json["cad_scene"]["references"][0]
            .get("snapshot_fingerprint")
            .is_none()
    );

    let mut loaded = persistence::decode_project(&drifted_bytes).unwrap();
    assert_eq!(
        loaded.cad_scene.diagnostics(&loaded.graph),
        vec![CadDiagnostic::ChangedReferenceNode {
            object: id,
            node: reference,
        }]
    );
    let evaluation = Evaluator::default().evaluate(&loaded.graph, &|| false);
    assert_eq!(evaluation.outputs[&reference], Ok(Tree::single(mesh(99.))));
    let before = loaded.clone();
    assert!(loaded.cad_refresh_reference(reference, &|| false).is_err());
    assert_eq!(loaded, before);
    assert_eq!(
        loaded
            .cad_scene
            .get(id)
            .unwrap()
            .local_value(&|| false)
            .unwrap(),
        mesh(0.)
    );

    let saved = persistence::encode_normal_copy(&loaded).unwrap();
    let saved_json: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    assert!(
        saved_json["cad_scene"]["references"][0]
            .get("snapshot_fingerprint")
            .is_none()
    );
    let reloaded = persistence::decode_project(&saved).unwrap();
    assert_eq!(
        reloaded.cad_scene.diagnostics(&reloaded.graph),
        vec![CadDiagnostic::ChangedReferenceNode {
            object: id,
            node: reference,
        }]
    );
}

#[test]
fn legacy_reference_still_detects_repurposed_reference_node() {
    let mut p = project();
    let id = p
        .cad_insert(&mesh(0.), CadMetadata::default(), &|| false)
        .unwrap();
    let reference = p.cad_reference(id, [100., 0.], &|| false).unwrap();
    let bytes = persistence::encode_normal_copy(&p).unwrap();
    let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    json["cad_scene"]["references"][0]
        .as_object_mut()
        .unwrap()
        .remove("snapshot_fingerprint");
    let node = json["graph"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|node| node["id"].as_u64() == Some(reference))
        .unwrap();
    node.as_object_mut().unwrap().remove("baked");
    let legacy = serde_json::to_vec(&json).unwrap();

    let mut loaded = persistence::decode_project(&legacy).unwrap();
    assert!(loaded.cad_scene.diagnostics(&loaded.graph).contains(
        &CadDiagnostic::ChangedReferenceNode {
            object: id,
            node: reference,
        }
    ));
    let before = loaded.clone();
    assert!(loaded.cad_refresh_reference(reference, &|| false).is_err());
    assert_eq!(loaded, before);
}

#[test]
fn legacy_reference_reroute_after_load_stays_unverifiable_and_never_overwritten() {
    let mut p = project();
    let id = p
        .cad_insert(&mesh(0.), CadMetadata::default(), &|| false)
        .unwrap();
    let reference = p.cad_reference(id, [100., 0.], &|| false).unwrap();
    let legacy = legacy_reference_bytes(&p);

    let mut loaded = persistence::decode_project(&legacy).unwrap();
    // No checksum is recorded at load: an untouched legacy reference is
    // openable but unverifiable, never silently attested.
    assert_eq!(
        loaded.cad_scene.diagnostics(&loaded.graph),
        vec![CadDiagnostic::ChangedReferenceNode {
            object: id,
            node: reference,
        }]
    );

    // Unbake and re-bake the same reference node with a different value.
    loaded.graph.unbake_node(reference).unwrap();
    loaded
        .graph
        .bake_node(reference, &Tree::single(mesh(99.)))
        .unwrap();
    assert_eq!(
        loaded.cad_scene.diagnostics(&loaded.graph),
        vec![CadDiagnostic::ChangedReferenceNode {
            object: id,
            node: reference,
        }]
    );

    // Refresh must refuse instead of overwriting the pinned value.
    let before = loaded.clone();
    let error = loaded
        .cad_refresh_reference(reference, &|| false)
        .unwrap_err();
    assert!(error.contains("確認できない"), "{error}");
    assert_eq!(loaded, before);
    assert_eq!(
        loaded
            .cad_scene
            .get(id)
            .unwrap()
            .local_value(&|| false)
            .unwrap(),
        mesh(0.)
    );
    let evaluation = Evaluator::default().evaluate(&loaded.graph, &|| false);
    assert_eq!(evaluation.outputs[&reference], Ok(Tree::single(mesh(99.))));
}

#[test]
fn legacy_reference_cycle_topology_loads_and_saves_without_refresh_edge() {
    let mut p = project();
    let upstream = p.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    p.graph
        .bake_node(upstream, &Tree::single(mesh(0.)))
        .unwrap();
    let source = p.graph.add(NodeKind::Reroute, [50., 0.]).unwrap();
    p.graph.connect(upstream, source, "value").unwrap();
    let id = p
        .cad_bake(slot(source), CadMetadata::default(), &|| false)
        .unwrap();
    let reference = p.cad_reference(id, [100., 0.], &|| false).unwrap();
    let legacy = legacy_reference_bytes(&p);

    // A fingerprint-less legacy reference is unverifiable: graph-only wiring
    // reference -> source (a potential refresh cycle if the reference were
    // verified) must stay loadable and saveable, matching the base legacy state.
    let mut loaded = persistence::decode_project(&legacy).unwrap();
    assert_eq!(
        loaded.cad_scene.diagnostics(&loaded.graph),
        vec![CadDiagnostic::ChangedReferenceNode {
            object: id,
            node: reference,
        }]
    );
    loaded.graph.connect(reference, source, "value").unwrap();
    loaded.cad_scene.validate_cycles(&loaded.graph).unwrap();
    assert!(loaded.cad_refresh_reference(reference, &|| false).is_err());
    assert_eq!(
        loaded
            .cad_scene
            .get(id)
            .unwrap()
            .local_value(&|| false)
            .unwrap(),
        mesh(0.)
    );
    let saved = persistence::encode_normal_copy(&loaded).unwrap();
    let saved_json: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    assert!(
        saved_json["cad_scene"]["references"][0]
            .get("snapshot_fingerprint")
            .is_none()
    );
    let reopened = persistence::decode_project(&saved).unwrap();
    assert_eq!(
        reopened.cad_scene.diagnostics(&reopened.graph),
        vec![CadDiagnostic::ChangedReferenceNode {
            object: id,
            node: reference,
        }]
    );
    reopened.cad_scene.validate_cycles(&reopened.graph).unwrap();
}

fn points(value: &Value) -> Vec<[f64; 3]> {
    match value {
        Value::Mesh(mesh) => mesh.vertices.clone(),
        _ => panic!("expected a mesh"),
    }
}

#[test]
fn cad_affine_transforms_cover_array_polar_and_reject_degenerate_scale() {
    let mut p = project();
    let id = p
        .cad_insert(&mesh(0.), CadMetadata::default(), &|| false)
        .unwrap();

    // Array placement: one pitch along X.
    let mut array = IDENTITY_TRANSFORM;
    array[0][3] = 25.;
    p.cad_set_transform(id, array, &|| false).unwrap();
    let world = p.cad_scene.get(id).unwrap().world_value(&|| false).unwrap();
    assert_eq!(
        points(&world),
        vec![[25., 0., 0.], [26., 0., 0.], [25., 1., 0.]]
    );

    // Polar placement: 90 degrees about Z.
    let mut polar = IDENTITY_TRANSFORM;
    polar[0][0] = 0.;
    polar[0][1] = -1.;
    polar[1][0] = 1.;
    polar[1][1] = 0.;
    p.cad_set_transform(id, polar, &|| false).unwrap();
    let world = p.cad_scene.get(id).unwrap().world_value(&|| false).unwrap();
    assert_eq!(
        points(&world),
        vec![[0., 0., 0.], [0., 1., 0.], [-1., 0., 0.]]
    );

    // CAD affine: uniform scale followed by translation.
    let mut affine = IDENTITY_TRANSFORM;
    affine[0][0] = 2.;
    affine[1][1] = 2.;
    affine[2][2] = 2.;
    affine[0][3] = 5.;
    affine[1][3] = -3.;
    p.cad_set_transform(id, affine, &|| false).unwrap();
    let world = p.cad_scene.get(id).unwrap().world_value(&|| false).unwrap();
    assert_eq!(
        points(&world),
        vec![[5., -3., 0.], [7., -3., 0.], [5., -1., 0.]]
    );

    // Negative (mirrored) and degenerate scale are refused atomically.
    let before = p.clone();
    let mut mirrored = affine;
    mirrored[0][0] = -2.;
    assert!(p.cad_set_transform(id, mirrored, &|| false).is_err());
    assert_eq!(p, before);
    let mut flat = affine;
    flat[2][2] = 0.;
    assert!(p.cad_set_transform(id, flat, &|| false).is_err());
    assert_eq!(p, before);

    let restored =
        persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap();
    assert_eq!(restored, p);
    assert_eq!(restored.cad_scene.get(id).unwrap().transform(), affine);
}

#[test]
fn batch_duplicate_preserves_metadata_edit_isolation_and_single_step_undo() {
    let mut p = project();
    let original_meta = CadMetadata {
        name: "外装A".into(),
        layer: "製品/外装".into(),
        color: [12, 34, 56, 78],
        attributes: BTreeMap::from([("材質".into(), "樹脂".into())]),
    };
    let second_meta = CadMetadata {
        name: "内装B".into(),
        layer: "製品/内装".into(),
        color: [90, 80, 70, 255],
        attributes: BTreeMap::from([("part".into(), "B-02".into())]),
    };
    let a = p
        .cad_insert(&mesh(1.), original_meta.clone(), &|| false)
        .unwrap();
    let b = p
        .cad_insert(&mesh(20.), second_meta.clone(), &|| false)
        .unwrap();
    let mut placed = IDENTITY_TRANSFORM;
    placed[1][3] = 8.;
    p.cad_set_transform(b, placed, &|| false).unwrap();
    let original = p.clone();
    let mut history = History::default();
    history.checkpoint(&p);
    let copies = p.cad_duplicate_many(&[b, a], &|| false).unwrap();
    assert_eq!(copies.len(), 2);
    assert!(copies[0] > b && copies[1] > copies[0]);
    assert_eq!(p.cad_scene.objects().len(), 4);
    assert_eq!(p.graph, original.graph);
    assert_eq!(p.cad_scene.get(a), original.cad_scene.get(a));
    assert_eq!(p.cad_scene.get(b), original.cad_scene.get(b));
    for (copy, expected_meta, expected_transform, expected_value) in [
        (copies[0], &second_meta, placed, mesh(20.)),
        (copies[1], &original_meta, IDENTITY_TRANSFORM, mesh(1.)),
    ] {
        let object = p.cad_scene.get(copy).unwrap();
        assert_eq!(object.metadata(), expected_meta);
        assert_eq!(object.transform(), expected_transform);
        assert_eq!(object.local_value(&|| false).unwrap(), expected_value);
        assert_eq!(object.revision(), 0);
        assert!(object.source().is_none());
    }
    let after = p.clone();
    assert!(history.undo(&mut p));
    assert_eq!(p.cad_scene.objects(), original.cad_scene.objects());
    assert_eq!(p.graph, original.graph);
    assert!(history.redo(&mut p));
    assert_eq!(p, after);

    p.cad_replace_geometry(copies[1], &mesh(99.), &|| false)
        .unwrap();
    p.cad_set_metadata(copies[0], CadMetadata::default())
        .unwrap();
    p.cad_set_transform(copies[0], IDENTITY_TRANSFORM, &|| false)
        .unwrap();
    assert_eq!(p.cad_scene.get(a), original.cad_scene.get(a));
    assert_eq!(p.cad_scene.get(b), original.cad_scene.get(b));
    assert_eq!(
        p.cad_scene
            .get(copies[1])
            .unwrap()
            .local_value(&|| false)
            .unwrap(),
        mesh(99.)
    );
    assert_eq!(
        p.cad_scene
            .get(copies[0])
            .unwrap()
            .local_value(&|| false)
            .unwrap(),
        mesh(20.)
    );
    let restored =
        persistence::decode_project(&persistence::encode_normal_copy(&p).unwrap()).unwrap();
    assert_eq!(restored, p);
}

#[test]
fn batch_duplicate_rejects_invalid_selection_and_cancellation_atomically() {
    let mut p = project();
    let a = p
        .cad_insert(&mesh(1.), CadMetadata::default(), &|| false)
        .unwrap();
    let b = p
        .cad_insert(&mesh(2.), CadMetadata::default(), &|| false)
        .unwrap();
    let before = p.clone();
    assert!(p.cad_duplicate_many(&[a, a], &|| false).is_err());
    assert_eq!(p, before);
    assert!(
        p.cad_duplicate_many(&[a, nodes::cad_scene::ObjectId(u64::MAX)], &|| false)
            .is_err()
    );
    assert_eq!(p, before);
    assert!(p.cad_duplicate_many(&[a, b], &|| true).is_err());
    assert_eq!(p, before);
    let calls = std::cell::Cell::new(0);
    assert!(
        p.cad_duplicate_many(&[a, b], &|| {
            calls.set(calls.get() + 1);
            calls.get() >= 3
        })
        .is_err()
    );
    assert_eq!(p, before);
    assert!(p.cad_duplicate_many(&[], &|| false).unwrap().is_empty());
    assert_eq!(p, before);
    let next = p.cad_duplicate_many(&[a], &|| false).unwrap();
    assert_eq!(next.len(), 1);
    assert!(next[0] > b);
    assert_eq!(p.cad_scene.objects().len(), 3);
}
