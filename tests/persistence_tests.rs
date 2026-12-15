use nodes::engine::Evaluator;
use nodes::gh_nodes;
use nodes::ghx::{convert, inspect};
use nodes::model::{Graph, Mesh, NodeId, NodeKind, Plane, Tree, Value};
use nodes::persistence::{
    self, HISTORY_LIMIT, History, MAX_CONTROLS, MAX_PROJECT_BYTES, MAX_PROJECT_NAME_BYTES, Project,
    decode_project,
};
use nodes::templates;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let number = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("morphlet-io-test-{}-{number}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tetrahedron() -> Mesh {
    Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    }
}
fn tree(mesh: Mesh) -> Tree {
    Tree::single(Value::Mesh(Arc::new(mesh)))
}

#[test]
fn project_roundtrip_preserves_geometry_inputs_and_view() {
    let temp = TempDir::new();
    let path = temp.file("作品.morphlet");
    let mut project = templates::create(0);
    project.name = "自分の花器：01".into();
    project.pan = [-152.25, 82.5];
    project.zoom = 0.65;
    persistence::save(&path, &project).unwrap();
    assert_eq!(persistence::load(&path).unwrap(), project);
    assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
}

#[test]
fn subd_finite_crease_project_roundtrip_and_reedit() {
    use nodes::subd::{EditOp, edits_text};
    let temp = TempDir::new();
    let path = temp.file("subd-crease.morph");
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::SubdBoxCage, [0., 0.]).unwrap();
    let edit = graph.add(NodeKind::SubdCageEdit, [200., 0.]).unwrap();
    let mesh = graph.add(NodeKind::SubdToMesh, [400., 0.]).unwrap();
    graph.connect(source, edit, "cage").unwrap();
    graph.connect(edit, mesh, "cage").unwrap();
    let history = [
        EditOp::SemiSharp {
            edges: vec![0],
            weight: 1.5,
        },
        EditOp::Subdivide,
    ];
    graph.node_mut(edit).unwrap().script = edits_text(&history);
    let before = evaluate_one(&graph, edit).unwrap();
    let project = Project::new("有限折り目", graph);
    persistence::save(&path, &project).unwrap();
    let mut loaded = persistence::load(&path).unwrap();
    assert_eq!(loaded, project);
    let after = evaluate_one(&loaded.graph, edit).unwrap();
    assert_eq!(after, before);
    let Some(Value::Cage(cage)) = after.branches.values().flatten().next() else {
        panic!("expected cage");
    };
    assert_eq!(cage.semi_sharp_edges().get(&(0, 8)), Some(&0.5));
    assert!(evaluate_one(&loaded.graph, mesh).is_ok());
    let mut edits = history.to_vec();
    edits.push(EditOp::Subdivide);
    loaded.graph.node_mut(edit).unwrap().script = edits_text(&edits);
    let updated = evaluate_one(&loaded.graph, edit).unwrap();
    let Some(Value::Cage(cage)) = updated.branches.values().flatten().next() else {
        panic!("expected cage");
    };
    assert!(cage.semi_sharp_edges().is_empty());
    assert!(evaluate_one(&loaded.graph, mesh).is_ok());
    persistence::save(&path, &loaded).unwrap();
    assert_eq!(persistence::load(&path).unwrap(), loaded);
}

#[test]
fn plane_value_fills_missing_fields_from_older_data_and_new_kinds_roundtrip() {
    // Older files have no plane fields: they read as the world XY plane at the origin.
    assert_eq!(
        serde_json::from_str::<Plane>("{}").unwrap(),
        Plane::default()
    );
    let partial: Plane = serde_json::from_str(r#"{"origin":[1.0,2.0,3.0]}"#).unwrap();
    assert_eq!(partial.origin, [1., 2., 3.]);
    assert_eq!(partial.x_axis, [1., 0., 0.]);
    assert_eq!(partial.y_axis, [0., 1., 0.]);

    // Existing kind names keep their meaning; the two appended kinds have stable names.
    assert_eq!(
        serde_json::from_str::<NodeKind>("\"exact_heal_report\"").unwrap(),
        NodeKind::ExactHealReport
    );
    for kind in [NodeKind::ConstructPlane, NodeKind::DeconstructPlane] {
        let id = serde_json::to_string(&kind).unwrap();
        assert_eq!(serde_json::from_str::<NodeKind>(&id).unwrap(), kind);
    }
}

#[test]
fn replacing_an_existing_save_keeps_only_the_complete_new_document() {
    let temp = TempDir::new();
    let path = temp.file("作品.morphlet");
    persistence::save(&path, &templates::create(0)).unwrap();
    let project = templates::create(1);
    persistence::save(&path, &project).unwrap();
    assert_eq!(persistence::load(&path).unwrap(), project);
    assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
}

#[test]
fn invalid_save_leaves_last_good_file_untouched() {
    let temp = TempDir::new();
    let path = temp.file("作品.morphlet");
    let mut project = templates::create(0);
    persistence::save(&path, &project).unwrap();
    let previous = fs::read(&path).unwrap();
    project.zoom = f32::NAN;
    assert!(persistence::save(&path, &project).is_err());
    assert_eq!(fs::read(&path).unwrap(), previous);
    assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
}

#[test]
fn invalid_files_do_not_replace_the_current_project() {
    let temp = TempDir::new();
    let path = temp.file("broken.morphlet");
    let mut current = templates::create(0);
    let before = current.clone();
    for bytes in [b"{".to_vec(), b"null".to_vec(), b"[]".to_vec()] {
        fs::write(&path, bytes).unwrap();
        if let Ok(opened) = persistence::load(&path) {
            current = opened;
        }
        assert_eq!(current, before);
    }
    let mut future = serde_json::to_value(&before).unwrap();
    future["schema_version"] = 42.into();
    fs::write(&path, serde_json::to_vec(&future).unwrap()).unwrap();
    assert!(persistence::load(&path).unwrap_err().contains("v42"));
    assert_eq!(current, before);
}

#[test]
fn non_file_sources_are_rejected_without_replacing_destinations() {
    let temp = TempDir::new();
    let source = temp.file("directory.ghx");
    fs::create_dir(&source).unwrap();
    let destination = temp.file("preserved.json");
    fs::write(&destination, b"last good document").unwrap();

    assert!(
        persistence::load(&source)
            .unwrap_err()
            .contains("通常のファイル")
    );
    assert!(
        nodes::graph_api::load_safe(&source)
            .unwrap_err()
            .contains("regular file")
    );
    assert!(
        nodes::graph_api::build_file(&source, &destination)
            .unwrap_err()
            .contains("regular file")
    );
    assert!(
        nodes::ghx::inspect_file(&source, &destination)
            .unwrap_err()
            .contains("regular file")
    );
    assert_eq!(fs::read(&destination).unwrap(), b"last good document");
}

#[test]
fn oversized_and_cyclic_projects_are_rejected() {
    let temp = TempDir::new();
    let path = temp.file("oversized.morphlet");
    fs::write(&path, vec![b' '; MAX_PROJECT_BYTES + 1]).unwrap();
    assert!(persistence::load(&path).unwrap_err().contains("8 MB"));
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Add, [200., 0.]).unwrap();
    graph.node_mut(a).unwrap().inputs.insert("a".into(), b);
    graph.node_mut(b).unwrap().inputs.insert("a".into(), a);
    let project = Project::new("cycle", graph);
    fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
    assert!(persistence::load(&path).is_err());
}

#[test]
fn undo_redo_restores_parameters_wires_and_deleted_nodes() {
    let mut project = templates::create(0);
    let initial = project.clone();
    let mut history = History::default();
    history.checkpoint(&project);
    project.graph.nodes[0].params.insert("radius".into(), 41.0);
    let resized = project.clone();
    history.checkpoint(&project);
    let removed = project.graph.nodes[0].id;
    project.graph.remove(removed);
    let deleted = project.clone();
    assert!(history.undo(&mut project));
    assert_eq!(project, resized);
    assert!(history.undo(&mut project));
    assert_eq!(project, initial);
    assert!(!history.undo(&mut project));
    assert!(history.redo(&mut project));
    assert_eq!(project, resized);
    assert!(history.redo(&mut project));
    assert_eq!(project, deleted);
    assert!(!history.redo(&mut project));
}

#[test]
fn history_is_bounded_and_new_edits_clear_redo() {
    let mut project = templates::create(0);
    let mut history = History::default();
    for i in 0..HISTORY_LIMIT + 10 {
        history.checkpoint(&project);
        project.name = format!("Edit {i}");
    }
    let mut restored = 0;
    while history.undo(&mut project) {
        restored += 1;
    }
    assert_eq!(restored, HISTORY_LIMIT);
    assert!(history.can_redo());
    history.checkpoint(&project);
    project.name = "New direction".into();
    assert!(!history.can_redo());
}

#[test]
fn topology_detects_open_inconsistent_and_nonmanifold_edges() {
    let closed = persistence::mesh_stats(&[tree(tetrahedron())]).unwrap();
    assert!(closed.is_closed());
    assert!((closed.signed_volume_mm3 - 1. / 6.).abs() < 1e-12);
    let mut open = tetrahedron();
    open.triangles.remove(0);
    let report = persistence::mesh_stats(&[tree(open)]).unwrap();
    assert_eq!(report.open_edges, 3);
    let mut flipped = tetrahedron();
    flipped.triangles[0].swap(0, 1);
    let report = persistence::mesh_stats(&[tree(flipped)]).unwrap();
    assert_eq!(report.open_edges, 0);
    assert_eq!(report.inconsistent_edges, 3);
    let mut duplicate = tetrahedron();
    duplicate.triangles.push(duplicate.triangles[0]);
    let report = persistence::mesh_stats(&[tree(duplicate)]).unwrap();
    assert_eq!(report.non_manifold_edges, 3);
}

#[test]
fn topology_welds_separate_vertices_at_the_same_position() {
    let original = tetrahedron();
    let mut soup = Mesh::default();
    for triangle in original.triangles {
        let base = soup.vertices.len() as u32;
        for index in triangle {
            soup.vertices.push(original.vertices[index as usize]);
        }
        soup.triangles.push([base, base + 1, base + 2]);
    }
    let report = persistence::mesh_stats(&[tree(soup)]).unwrap();
    assert_eq!(report.vertices, 12);
    assert!(report.is_closed());
}

#[test]
fn invalid_meshes_and_degenerate_faces_are_not_silently_exported() {
    let temp = TempDir::new();
    let path = temp.file("shape.stl");
    fs::write(&path, b"last good file").unwrap();
    let mut invalid_index = tetrahedron();
    invalid_index.triangles[0][0] = 400;
    assert!(persistence::export_stl(&path, &[tree(invalid_index)]).is_err());
    let mut nan = tetrahedron();
    nan.vertices[0][2] = f64::NAN;
    assert!(persistence::export_stl(&path, &[tree(nan)]).is_err());
    let mut degenerate = tetrahedron();
    degenerate.triangles.push([0, 0, 1]);
    assert!(persistence::export_stl(&path, &[tree(degenerate)]).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"last good file");
}

#[test]
fn binary_stl_has_valid_triangle_count_length_and_unit_normals() {
    let temp = TempDir::new();
    let path = temp.file("tetra.stl");
    let report = persistence::export_stl(&path, &[tree(tetrahedron())]).unwrap();
    let bytes = fs::read(path).unwrap();
    assert_eq!(report.triangles, 4);
    assert_eq!(bytes.len(), 84 + 50 * 4);
    assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 4);
    for t in 0..4 {
        let start = 84 + 50 * t;
        let mut length = 0.0f32;
        for c in 0..3 {
            let offset = start + c * 4;
            let component = f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
            assert!(component.is_finite());
            length += component * component;
        }
        assert!((length - 1.).abs() < 1e-6);
    }
}

#[test]
fn stl_rejects_faces_that_collapse_at_float32_precision() {
    let temp = TempDir::new();
    let mut mesh = tetrahedron();
    for v in &mut mesh.vertices {
        v[0] += 1e8;
    }
    let error = persistence::export_stl(&temp.file("collapsed.stl"), &[tree(mesh)]).unwrap_err();
    assert!(error.contains("STL") || error.contains("大きすぎる"));
}

#[test]
fn obj_offsets_indices_between_multiple_objects() {
    let temp = TempDir::new();
    let path = temp.file("two.obj");
    let one = tree(tetrahedron());
    let mut shifted = tetrahedron();
    for v in &mut shifted.vertices {
        v[0] += 4.;
    }
    let report = persistence::export_obj(&path, &[one, tree(shifted)]).unwrap();
    let text = fs::read_to_string(path).unwrap();
    let faces: Vec<_> = text.lines().filter(|line| line.starts_with("f ")).collect();
    assert_eq!(report.vertices, 8);
    assert_eq!(faces.len(), 8);
    assert_eq!(faces[0], "f 1 3 2");
    assert_eq!(faces[4], "f 5 7 6");
    assert!(report.is_closed());
}

#[test]
fn every_template_is_valid_and_names_and_defaults_are_preserved() {
    for (index, spec) in templates::TEMPLATES.iter().enumerate() {
        let project = templates::create(index);
        project.validate().unwrap();
        assert_eq!(project.name, spec.name);
        assert!(!project.graph.nodes.is_empty());
        let outputs: Vec<_> = project
            .graph
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Output)
            .collect();
        // The three Loom examples show vertical and horizontal ribbons side by side.
        let expected_outputs = if index >= 20 { 2 } else { 1 };
        assert_eq!(outputs.len(), expected_outputs);
        // The G-code examples show the toolpath (パスプレビュー) instead of the model.
        let gcode = |n: &&nodes::model::Node| nodes::gcode_nodes::is_kind(n.kind);
        let has_gcode = project.graph.nodes.iter().any(|n| gcode(&n));
        assert!(outputs.iter().all(|output| output.preview == !has_gcode));
        assert!(
            project
                .graph
                .nodes
                .iter()
                .filter(|n| n.kind != NodeKind::Output && !gcode(n))
                .all(|n| !n.preview)
        );
    }
}

#[test]
fn templates_evaluate_and_solid_presets_are_closed() {
    let mut evaluator = nodes::engine::Evaluator::default();
    for index in 0..templates::TEMPLATES.len() {
        let project = templates::create(index);
        let result = evaluator.evaluate(&project.graph, &|| false);
        for (id, output) in &result.outputs {
            assert!(output.is_ok(), "template {index}, node {id}: {output:?}");
        }
        if index == 3 || index == 18 || index == 19 {
            continue;
        } // The helix and the Voronoi lines are intentionally curves; the Miura sheet is an open surface.
        let trees: Vec<_> = project
            .graph
            .nodes
            .iter()
            .filter(|node| node.kind == NodeKind::Output)
            .map(|node| {
                result
                    .outputs
                    .get(&node.id)
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .clone()
            })
            .collect();
        let report = persistence::mesh_stats(&trees).unwrap();
        assert!(report.is_closed(), "template {index}: {report:?}");
        assert!(
            report.signed_volume_mm3 > 0.,
            "template {index}: {report:?}"
        );
    }
}

// ---- Nodes added in the "more nodes" update ----

const NEW_KINDS: [(NodeKind, &str); 14] = [
    (NodeKind::Subtract, "subtract"),
    (NodeKind::Power, "power"),
    (NodeKind::Abs, "abs"),
    (NodeKind::Min, "min"),
    (NodeKind::Max, "max"),
    (NodeKind::Modulo, "modulo"),
    (NodeKind::Sine, "sine"),
    (NodeKind::Range, "range"),
    (NodeKind::Cylinder, "cylinder"),
    (NodeKind::Cone, "cone"),
    (NodeKind::Torus, "torus"),
    (NodeKind::Plane, "plane"),
    (NodeKind::Mirror, "mirror"),
    (NodeKind::ScaleXyz, "scale_xyz"),
];

const OLD_KIND_NAMES: [(NodeKind, &str); 28] = [
    (NodeKind::Number, "number"),
    (NodeKind::Add, "add"),
    (NodeKind::Multiply, "multiply"),
    (NodeKind::Divide, "divide"),
    (NodeKind::Series, "series"),
    (NodeKind::Point, "point"),
    (NodeKind::Circle, "circle"),
    (NodeKind::Polygon, "polygon"),
    (NodeKind::Star, "star"),
    (NodeKind::Rectangle, "rectangle"),
    (NodeKind::Helix, "helix"),
    (NodeKind::Extrude, "extrude"),
    (NodeKind::Loft, "loft"),
    (NodeKind::Revolve, "revolve"),
    (NodeKind::Vase, "vase"),
    (NodeKind::Sphere, "sphere"),
    (NodeKind::Box, "box"),
    (NodeKind::Move, "move"),
    (NodeKind::Rotate, "rotate"),
    (NodeKind::Scale, "scale"),
    (NodeKind::Twist, "twist"),
    (NodeKind::Wave, "wave"),
    (NodeKind::LinearArray, "linear_array"),
    (NodeKind::RadialArray, "radial_array"),
    (NodeKind::Merge, "merge"),
    (NodeKind::Flatten, "flatten"),
    (NodeKind::Graft, "graft"),
    (NodeKind::Output, "output"),
];

fn evaluate_one(graph: &Graph, id: NodeId) -> Result<Tree, String> {
    let result = Evaluator::default().evaluate(graph, &|| false);
    result.outputs.get(&id).unwrap().clone()
}

/// Evaluates a single number node (inputs left unconnected) and returns its numbers.
fn eval_numbers(kind: NodeKind, params: &[(&str, f64)]) -> Result<Vec<f64>, String> {
    let mut graph = Graph::default();
    let id = graph.add(kind, [0., 0.]).unwrap();
    for (key, value) in params {
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert((*key).to_string(), *value);
    }
    let tree = evaluate_one(&graph, id)?;
    Ok(tree
        .branches
        .values()
        .flatten()
        .map(|v| match v {
            Value::Number(n) => *n,
            other => panic!("number expected, got {other:?}"),
        })
        .collect())
}

fn first_mesh_stats(graph: &Graph, id: NodeId) -> nodes::persistence::ExportReport {
    let tree = evaluate_one(graph, id).unwrap();
    persistence::mesh_stats(&[tree]).unwrap()
}

#[test]
fn new_node_kinds_keep_stable_serde_names_and_old_names_are_unchanged() {
    for (kind, name) in NEW_KINDS.iter().chain(OLD_KIND_NAMES.iter()) {
        assert_eq!(serde_json::to_string(kind).unwrap(), format!("\"{name}\""));
        let back: NodeKind = serde_json::from_str(&format!("\"{name}\"")).unwrap();
        assert_eq!(back, *kind);
        assert!(NodeKind::all().contains(kind), "{name} missing from all()");
    }
    // 42 geometry/data nodes, the Script node, the 20 list/pattern/print nodes and the
    // All baseline and Data Tree registrations remain present; subsequent kernels append.
    assert!(NodeKind::all().len() >= 87);
    let mut seen = std::collections::BTreeSet::new();
    assert!(NodeKind::all().iter().all(|k| seen.insert(*k)));
}

#[test]
fn new_nodes_evaluate_to_finite_non_empty_results() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Box, [0., 0.]).unwrap();
    let mut ids = Vec::new();
    for (kind, _) in NEW_KINDS {
        let id = graph.add(kind, [0., 0.]).unwrap();
        if kind.spec().inputs.iter().any(|s| s.key == "geometry") {
            graph.connect(source, id, "geometry").unwrap();
        }
        ids.push((kind, id));
    }
    graph.validate().unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for (kind, id) in ids {
        let tree = result
            .outputs
            .get(&id)
            .unwrap()
            .as_ref()
            .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
        let values: Vec<_> = tree.branches.values().flatten().collect();
        assert!(!values.is_empty(), "{kind:?} produced nothing");
        for value in values {
            match value {
                Value::Number(n) => assert!(n.is_finite(), "{kind:?}: {n}"),
                Value::Mesh(m) => {
                    assert!(
                        !m.vertices.is_empty() && !m.triangles.is_empty(),
                        "{kind:?}"
                    );
                    assert!(m.vertices.iter().flatten().all(|c| c.is_finite()));
                    assert!(
                        m.triangles
                            .iter()
                            .flatten()
                            .all(|i| (*i as usize) < m.vertices.len())
                    );
                }
                other => panic!("{kind:?}: unexpected {other:?}"),
            }
        }
    }
}

#[test]
fn simple_number_nodes_compute_expected_values() {
    let one = |kind, params: &[(&str, f64)]| eval_numbers(kind, params).unwrap();
    assert_eq!(one(NodeKind::Subtract, &[("a", 10.), ("b", 3.)]), [7.]);
    assert_eq!(one(NodeKind::Abs, &[("value", -3.5)]), [3.5]);
    assert_eq!(one(NodeKind::Min, &[("a", 2.), ("b", 5.)]), [2.]);
    assert_eq!(one(NodeKind::Max, &[("a", 2.), ("b", 5.)]), [5.]);
    assert_eq!(
        one(NodeKind::Power, &[("base", 2.), ("exponent", 10.)]),
        [1024.]
    );
    assert_eq!(one(NodeKind::Modulo, &[("a", 10.), ("b", 3.)]), [1.]);
    assert_eq!(one(NodeKind::Modulo, &[("a", -7.), ("b", 3.)]), [2.]);
    assert_eq!(one(NodeKind::Modulo, &[("a", 7.), ("b", -3.)]), [1.]);
    let sine = one(
        NodeKind::Sine,
        &[("x", 0.25), ("amp", 2.), ("frequency", 1.), ("phase", 0.)],
    );
    assert!((sine[0] - 2.).abs() < 1e-12);
    let shifted = one(
        NodeKind::Sine,
        &[("x", 0.), ("amp", 1.), ("frequency", 1.), ("phase", 90.)],
    );
    assert!((shifted[0] - 1.).abs() < 1e-12);
    assert_eq!(
        one(
            NodeKind::Range,
            &[("start", 0.), ("end", 10.), ("count", 3.)]
        ),
        [0., 5., 10.]
    );
    assert_eq!(
        one(
            NodeKind::Range,
            &[("start", 4.), ("end", 9.), ("count", 1.)]
        ),
        [4.]
    );
}

#[test]
fn range_count_is_capped_by_the_input_limit() {
    let spec = NodeKind::Range
        .spec()
        .inputs
        .iter()
        .find(|s| s.key == "count")
        .unwrap();
    assert!(spec.max <= 512.);
    let too_many = eval_numbers(NodeKind::Range, &[("count", spec.max + 1.)]);
    assert!(too_many.is_err());
    let at_cap = eval_numbers(NodeKind::Range, &[("count", spec.max)]).unwrap();
    assert_eq!(at_cap.len(), spec.max as usize);
    assert!(at_cap.iter().all(|v| v.is_finite()));
}

#[test]
fn divide_modulo_and_power_never_produce_nan_or_infinity() {
    let samples = [
        -1e6, -1000., -2.5, -1., -0.5, -1e-9, 0., 1e-9, 0.5, 1., 2., 3.5, 1000., 1e6,
    ];
    for kind in [NodeKind::Divide, NodeKind::Modulo, NodeKind::Subtract] {
        for a in samples {
            for b in samples {
                if let Ok(values) = eval_numbers(kind, &[("a", a), ("b", b)]) {
                    assert!(
                        !values.is_empty() && values.iter().all(|v| v.is_finite()),
                        "{kind:?}({a}, {b}) = {values:?}"
                    );
                }
            }
        }
    }
    let exponents = [-64., -3., -0.5, 0., 0.5, 1., 2., 10., 64.];
    for base in samples {
        for exponent in exponents {
            if let Ok(values) =
                eval_numbers(NodeKind::Power, &[("base", base), ("exponent", exponent)])
            {
                assert!(
                    !values.is_empty() && values.iter().all(|v| v.is_finite()),
                    "power({base}, {exponent}) = {values:?}"
                );
            }
        }
    }
    // The dangerous cases must be reported, not silently turned into NaN/inf.
    assert!(eval_numbers(NodeKind::Divide, &[("a", 1.), ("b", 0.)]).is_err());
    assert!(eval_numbers(NodeKind::Modulo, &[("a", 1.), ("b", 0.)]).is_err());
    assert!(eval_numbers(NodeKind::Power, &[("base", 0.), ("exponent", -1.)]).is_err());
    assert!(eval_numbers(NodeKind::Power, &[("base", -8.), ("exponent", 0.5)]).is_err());
    assert!(eval_numbers(NodeKind::Power, &[("base", 1e6), ("exponent", 64.)]).is_err());
    // Out-of-range or non-finite parameters are rejected before any maths runs.
    assert!(eval_numbers(NodeKind::Power, &[("exponent", 65.)]).is_err());
    assert!(eval_numbers(NodeKind::Sine, &[("amp", f64::NAN)]).is_err());
    assert!(eval_numbers(NodeKind::Sine, &[("frequency", f64::INFINITY)]).is_err());
}

#[test]
fn sine_over_a_range_gives_a_finite_list_even_at_extreme_settings() {
    let mut graph = Graph::default();
    let range = graph.add(NodeKind::Range, [0., 0.]).unwrap();
    let sine = graph.add(NodeKind::Sine, [0., 0.]).unwrap();
    graph.connect(range, sine, "x").unwrap();
    {
        let node = graph.node_mut(range).unwrap();
        node.params.insert("start".into(), -1e5);
        node.params.insert("end".into(), 1e5);
        node.params.insert("count".into(), 512.);
    }
    {
        let node = graph.node_mut(sine).unwrap();
        node.params.insert("amp".into(), 1e6);
        node.params.insert("frequency".into(), 1000.);
    }
    let tree = evaluate_one(&graph, sine).unwrap();
    assert_eq!(tree.item_count(), 512);
    assert!(tree.branches.values().flatten().all(|v| match v {
        Value::Number(n) => n.is_finite() && n.abs() <= 1e6 + 1e-6,
        _ => false,
    }));
}

#[test]
fn cylinder_cone_and_torus_are_closed_with_correct_volume() {
    let single = |kind: NodeKind, params: &[(&str, f64)]| {
        let mut graph = Graph::default();
        let id = graph.add(kind, [0., 0.]).unwrap();
        for (key, value) in params {
            graph
                .node_mut(id)
                .unwrap()
                .params
                .insert((*key).to_string(), *value);
        }
        first_mesh_stats(&graph, id)
    };
    let (r, h, n) = (12.0f64, 30.0f64, 36.0f64);
    let polygon = n / 2. * r * r * (std::f64::consts::TAU / n).sin();
    let cylinder = single(
        NodeKind::Cylinder,
        &[("radius", r), ("height", h), ("segments", n)],
    );
    assert!(cylinder.is_closed(), "{cylinder:?}");
    assert!((cylinder.signed_volume_mm3 - polygon * h).abs() < polygon * h * 1e-9);
    let cone = single(
        NodeKind::Cone,
        &[("radius", r), ("height", h), ("segments", n)],
    );
    assert!(cone.is_closed(), "{cone:?}");
    assert!((cone.signed_volume_mm3 - polygon * h / 3.).abs() < polygon * h * 1e-9);
    // Segments 3 and 4 give a tetrahedron and a square pyramid.
    for sides in [3., 4.] {
        let pyramid = single(
            NodeKind::Cone,
            &[("radius", 10.), ("height", 20.), ("segments", sides)],
        );
        assert!(
            pyramid.is_closed() && pyramid.signed_volume_mm3 > 0.,
            "{pyramid:?}"
        );
    }
    let torus = single(NodeKind::Torus, &[]);
    assert!(torus.is_closed(), "{torus:?}");
    // Pappus: 2*pi^2*R*r^2 for the smooth torus; the faceted one differs by a few percent.
    let smooth = 2. * std::f64::consts::PI.powi(2) * 30. * 8. * 8.;
    assert!(torus.signed_volume_mm3 > 0.9 * smooth && torus.signed_volume_mm3 < 1.01 * smooth);
    // A minor radius that would make the ring self-overlap is an error, not a bad mesh.
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Torus, [0., 0.]).unwrap();
    for (key, value) in [("major", 5.), ("minor", 6.)] {
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    assert!(evaluate_one(&graph, id).is_err());
}

#[test]
fn plane_is_an_upward_facing_open_grid() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Plane, [0., 0.]).unwrap();
    {
        let node = graph.node_mut(id).unwrap();
        node.params.insert("width".into(), 20.);
        node.params.insert("depth".into(), 10.);
        node.params.insert("divisions".into(), 4.);
    }
    let report = first_mesh_stats(&graph, id);
    assert_eq!(report.vertices, 25);
    assert_eq!(report.triangles, 32);
    assert_eq!(report.open_edges, 16);
    assert_eq!(report.inconsistent_edges, 0);
    assert_eq!(report.non_manifold_edges, 0);
    let bounds = report.bounds.unwrap();
    assert_eq!(bounds[0], [-10., -5., 0.]);
    assert_eq!(bounds[1], [10., 5., 0.]);
    let tree = evaluate_one(&graph, id).unwrap();
    let Some(Value::Mesh(mesh)) = tree.branches.values().flatten().next() else {
        panic!("mesh expected");
    };
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|i| mesh.vertices[i as usize]);
        let nz = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        assert!(nz > 0., "triangle faces down");
    }
}

#[test]
fn mirror_and_non_uniform_scale_keep_solids_closed_and_outward() {
    let mut graph = Graph::default();
    let cube = graph.add(NodeKind::Box, [0., 0.]).unwrap();
    // Box is 40 mm and spans x -20..20; move it off the mirror plane first.
    let moved = graph.add(NodeKind::Move, [0., 0.]).unwrap();
    graph
        .node_mut(moved)
        .unwrap()
        .params
        .insert("x".into(), 50.);
    graph.connect(cube, moved, "geometry").unwrap();
    let kept = graph.add(NodeKind::Mirror, [0., 0.]).unwrap();
    graph.connect(moved, kept, "geometry").unwrap();
    let only = graph.add(NodeKind::Mirror, [0., 0.]).unwrap();
    graph.connect(moved, only, "geometry").unwrap();
    graph
        .node_mut(only)
        .unwrap()
        .params
        .insert("keep".into(), 0.);
    let stretched = graph.add(NodeKind::ScaleXyz, [0., 0.]).unwrap();
    graph.connect(cube, stretched, "geometry").unwrap();
    for (key, value) in [("sx", 2.), ("sy", 3.), ("sz", 0.5)] {
        graph
            .node_mut(stretched)
            .unwrap()
            .params
            .insert(key.into(), value);
    }
    let both = first_mesh_stats(&graph, kept);
    assert!(both.is_closed(), "{both:?}");
    assert_eq!(both.vertices, 16);
    assert_eq!(both.triangles, 24);
    assert!((both.signed_volume_mm3 - 2. * 64_000.).abs() < 1e-6);
    let bounds = both.bounds.unwrap();
    assert!((bounds[0][0] + 70.).abs() < 1e-9 && (bounds[1][0] - 70.).abs() < 1e-9);
    let half = first_mesh_stats(&graph, only);
    assert!(half.is_closed(), "{half:?}");
    assert!((half.signed_volume_mm3 - 64_000.).abs() < 1e-6);
    let half_bounds = half.bounds.unwrap();
    assert!(
        half_bounds[1][0] < 0.,
        "mirrored copy must be on the negative side"
    );
    let scaled = first_mesh_stats(&graph, stretched);
    assert!(scaled.is_closed(), "{scaled:?}");
    assert!((scaled.signed_volume_mm3 - 64_000. * 3.).abs() < 1e-6);
}

#[test]
fn mirror_handles_curves_and_rejects_numbers() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    graph.node_mut(point).unwrap().params.insert("x".into(), 5.);
    let mirror = graph.add(NodeKind::Mirror, [0., 0.]).unwrap();
    graph.connect(point, mirror, "geometry").unwrap();
    let tree = evaluate_one(&graph, mirror).unwrap();
    let points: Vec<_> = tree.branches.values().flatten().collect();
    assert_eq!(points.len(), 2);
    assert_eq!(points[0], &Value::Point([5., 0., 0.]));
    assert_eq!(points[1], &Value::Point([-5., 0., 0.]));
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let bad = graph.add(NodeKind::Mirror, [0., 0.]).unwrap();
    // Number -> Geometry is rejected at connection time, and a hand-edited file that
    // forces it is rejected at validation time.
    assert!(graph.connect(number, bad, "geometry").is_err());
    graph
        .node_mut(bad)
        .unwrap()
        .inputs
        .insert("geometry".into(), number);
    assert!(graph.validate().is_err());
}

#[test]
fn old_files_without_the_new_nodes_still_load_and_evaluate() {
    let temp = TempDir::new();
    let path = temp.file("old.morph");
    let old = r##"{
  "schema_version": 1,
  "name": "旧作",
  "graph": {
    "nodes": [
      {"id": 0, "kind": "number", "name": "数値", "position": [0.0, 0.0],
       "params": {"value": 5.0}, "inputs": {}, "preview": false},
      {"id": 1, "kind": "divide", "name": "割り算", "position": [200.0, 0.0],
       "params": {"a": 1.0, "b": 2.0}, "inputs": {"a": 0}, "preview": false},
      {"id": 2, "kind": "box", "name": "箱", "position": [0.0, 200.0],
       "params": {"depth": 40.0, "height": 40.0, "width": 40.0}, "inputs": {}, "preview": false},
      {"id": 3, "kind": "scale", "name": "拡大縮小", "position": [200.0, 200.0],
       "params": {"factor": 1.2}, "inputs": {"geometry": 2}, "preview": false},
      {"id": 4, "kind": "output", "name": "出力", "position": [400.0, 200.0],
       "params": {}, "inputs": {"geometry": 3}, "preview": true}
    ],
    "next_id": 5
  },
  "pan": [0.0, 0.0],
  "zoom": 1.0
}"##;
    fs::write(&path, old).unwrap();
    let project = persistence::load(&path).unwrap();
    assert_eq!(project.graph.nodes.len(), 5);
    assert_eq!(project.graph.nodes[1].kind, NodeKind::Divide);
    let result = Evaluator::default().evaluate(&project.graph, &|| false);
    assert!(result.outputs.values().all(|r| r.is_ok()));
    // A file written by this version round-trips with the new kinds inside it.
    let mut graph = Graph::default();
    let range = graph.add(NodeKind::Range, [0., 0.]).unwrap();
    let sine = graph.add(NodeKind::Sine, [200., 0.]).unwrap();
    graph.connect(range, sine, "x").unwrap();
    let new_project = Project::new("新", graph);
    let new_path = temp.file("new.morph");
    persistence::save(&new_path, &new_project).unwrap();
    assert_eq!(persistence::load(&new_path).unwrap(), new_project);
    assert!(
        fs::read_to_string(&new_path)
            .unwrap()
            .contains("\"kind\": \"range\"")
    );
}

#[test]
fn shipped_example_files_load_and_evaluate() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
    for number in 1..=templates::TEMPLATES.len().min(14) {
        let path = dir.join(format!("{number:02}.morph"));
        let project = persistence::load(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        let result = Evaluator::default().evaluate(&project.graph, &|| false);
        for (id, output) in &result.outputs {
            assert!(output.is_ok(), "{path:?} node {id}: {output:?}");
        }
    }
    // The newest example files are written to match their templates exactly.
    // If this fails after a template edit, regenerate with `NODES --export-demos examples`.
    for index in [6, 7, 8, 9, 10, 11, 12, 13] {
        let path = dir.join(format!("{:02}.morph", index + 1));
        assert_eq!(persistence::load(&path).unwrap(), templates::create(index));
    }
}

#[test]
fn new_templates_use_the_new_nodes_and_old_ones_are_unchanged() {
    let old_names = [
        "ねじれの花器",
        "光のリング",
        "星のトーテム",
        "螺旋のスケッチ",
        "波打つブロック",
        "輪郭からロフト",
    ];
    for (index, name) in old_names.iter().enumerate() {
        assert_eq!(templates::TEMPLATES[index].name, *name);
    }
    assert_eq!(templates::TEMPLATES[12].name, "シンプル花瓶→らせんGコード");
    assert_eq!(templates::TEMPLATES[13].name, "波模様の粘土の器");
    for index in [6, 7] {
        let project = templates::create(index);
        assert_eq!(project.name, templates::TEMPLATES[index].name);
        let used: Vec<_> = project.graph.nodes.iter().map(|n| n.kind).collect();
        assert!(
            NEW_KINDS.iter().filter(|(k, _)| used.contains(k)).count() >= 4,
            "template {index} should exercise several new nodes"
        );
    }
}

// ---- List, formula, pattern and print-checking nodes (gh_nodes.rs, expr.rs) ----

const GH_KINDS: [(NodeKind, &str); 20] = [
    (NodeKind::ListItem, "list_item"),
    (NodeKind::ListLength, "list_length"),
    (NodeKind::ReverseList, "reverse_list"),
    (NodeKind::SortList, "sort_list"),
    (NodeKind::CullPattern, "cull_pattern"),
    (NodeKind::ShiftList, "shift_list"),
    (NodeKind::ConcatList, "concat_list"),
    (NodeKind::SubList, "sub_list"),
    (NodeKind::Bounds, "bounds"),
    (NodeKind::Remap, "remap"),
    (NodeKind::Expression, "expression"),
    (NodeKind::Random, "random"),
    (NodeKind::Populate, "populate"),
    (NodeKind::Noise, "noise"),
    (NodeKind::NoiseDeform, "noise_deform"),
    (NodeKind::GraphProfile, "graph_profile"),
    (NodeKind::Shell, "shell"),
    (NodeKind::OverhangCheck, "overhang_check"),
    (NodeKind::Distance, "distance"),
    (NodeKind::PointComponent, "point_component"),
];

fn set(graph: &mut Graph, id: NodeId, params: &[(&str, f64)]) {
    for (key, value) in params {
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert((*key).to_string(), *value);
    }
}
fn numbers_of(tree: &Tree) -> Vec<f64> {
    tree.branches
        .values()
        .flatten()
        .map(|v| match v {
            Value::Number(n) => *n,
            other => panic!("number expected, got {other:?}"),
        })
        .collect()
}
/// A list node fed by 数列 (start, step, count) on its first input.
fn list_result(
    kind: NodeKind,
    series: (f64, f64, f64),
    params: &[(&str, f64)],
) -> Result<Vec<f64>, String> {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    set(
        &mut graph,
        source,
        &[("start", series.0), ("step", series.1), ("count", series.2)],
    );
    let id = graph.add(kind, [0., 0.]).unwrap();
    let first = kind.spec().inputs[0].key;
    graph.connect(source, id, first).unwrap();
    set(&mut graph, id, params);
    evaluate_one(&graph, id).map(|t| numbers_of(&t))
}

#[test]
fn gh_node_kinds_keep_stable_serde_names_and_have_japanese_specs() {
    for (kind, name) in GH_KINDS {
        assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{name}\""));
        let back: NodeKind = serde_json::from_str(&format!("\"{name}\"")).unwrap();
        assert_eq!(back, kind);
        assert!(NodeKind::all().contains(&kind), "{name} missing from all()");
        let spec = kind.spec();
        assert_ne!(spec.label, "不明なノード", "{name} has no spec");
        assert!(!spec.description.is_empty() && !spec.keywords.is_empty());
    }
}

#[test]
fn gh_nodes_evaluate_to_finite_non_empty_results_with_defaults() {
    let mut graph = Graph::default();
    let series = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    let cube = graph.add(NodeKind::Box, [0., 0.]).unwrap();
    let points = graph.add(NodeKind::Populate, [0., 0.]).unwrap();
    let mut ids = Vec::new();
    for (kind, _) in GH_KINDS {
        let id = graph.add(kind, [0., 0.]).unwrap();
        for spec in kind.spec().inputs.iter().filter(|s| s.default.is_none()) {
            let from = match spec.kind {
                nodes::model::DataType::Point => points,
                nodes::model::DataType::Mesh | nodes::model::DataType::Geometry => cube,
                _ => series,
            };
            graph.connect(from, id, spec.key).unwrap();
        }
        ids.push((kind, id));
    }
    graph.validate().unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for (kind, id) in ids {
        let tree = result.outputs[&id]
            .as_ref()
            .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
        let values: Vec<_> = tree.branches.values().flatten().collect();
        assert!(!values.is_empty(), "{kind:?} produced nothing");
        for value in values {
            match value {
                Value::Number(n) => assert!(n.is_finite(), "{kind:?}: {n}"),
                Value::Point(p) => assert!(p.iter().all(|c| c.is_finite()), "{kind:?}"),
                Value::Mesh(m) => {
                    assert!(!m.triangles.is_empty(), "{kind:?}");
                    assert!(m.vertices.iter().flatten().all(|c| c.is_finite()));
                }
                Value::Curve(c) => assert!(c.points.iter().flatten().all(|v| v.is_finite())),
                other => panic!("unexpected precise geometry in legacy node: {other:?}"),
            }
        }
    }
}

#[test]
fn list_nodes_compute_expected_values() {
    let s = (0., 1., 5.); // 0 1 2 3 4
    let item = |params: &[(&str, f64)]| list_result(NodeKind::ListItem, s, params);
    assert_eq!(item(&[("index", 2.)]).unwrap(), [2.]);
    assert_eq!(item(&[("index", -1.)]).unwrap(), [4.]);
    assert_eq!(item(&[("index", 7.)]).unwrap(), [2.]);
    assert!(item(&[("index", 7.), ("wrap", 0.)]).is_err());
    assert!(item(&[("index", -1.), ("wrap", 0.)]).is_err());
    assert_eq!(list_result(NodeKind::ListLength, s, &[]).unwrap(), [5.]);
    assert_eq!(
        list_result(NodeKind::ListLength, (0., 1., 0.), &[]).unwrap(),
        [0.]
    );
    assert_eq!(
        list_result(NodeKind::ReverseList, s, &[]).unwrap(),
        [4., 3., 2., 1., 0.]
    );
    assert_eq!(
        list_result(NodeKind::SortList, (4., -1.5, 4.), &[]).unwrap(),
        [-0.5, 1., 2.5, 4.]
    );
    let shift = |params: &[(&str, f64)]| list_result(NodeKind::ShiftList, s, params).unwrap();
    assert_eq!(shift(&[("offset", 1.)]), [1., 2., 3., 4., 0.]);
    assert_eq!(shift(&[("offset", -1.)]), [4., 0., 1., 2., 3.]);
    assert_eq!(shift(&[("offset", 1.), ("wrap", 0.)]), [1., 2., 3., 4.]);
    assert_eq!(shift(&[("offset", -2.), ("wrap", 0.)]), [0., 1., 2.]);
    assert!(shift(&[("offset", 9.), ("wrap", 0.)]).is_empty());
    let sub = |params: &[(&str, f64)]| list_result(NodeKind::SubList, s, params).unwrap();
    assert_eq!(sub(&[("start", 1.), ("count", 2.)]), [1., 2.]);
    assert_eq!(sub(&[("start", 4.), ("count", 10.)]), [4.]);
    assert!(sub(&[("start", 8.), ("count", 2.)]).is_empty());
    assert_eq!(
        list_result(NodeKind::Bounds, (3., -2., 4.), &[]).unwrap(),
        [-3., 3.]
    );
    assert_eq!(
        list_result(
            NodeKind::Remap,
            s,
            &[("target_min", 0.), ("target_max", 100.)]
        )
        .unwrap(),
        [0., 25., 50., 75., 100.]
    );
    assert_eq!(
        list_result(
            NodeKind::Remap,
            s,
            &[
                ("target_min", 0.),
                ("target_max", 1.),
                ("use_source", 1.),
                ("source_min", 0.),
                ("source_max", 2.),
                ("clamp", 1.),
            ]
        )
        .unwrap(),
        [0., 0.5, 1., 1., 1.]
    );
    // A list of equal values has no width: every value goes to the middle.
    assert_eq!(
        list_result(NodeKind::Remap, (7., 0., 3.), &[("target_max", 10.)]).unwrap(),
        [5., 5., 5.]
    );

    // 間引きパターン with a 0/1 pattern made by 剰余, and 連結 of two lists.
    let mut graph = Graph::default();
    let series = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    set(
        &mut graph,
        series,
        &[("start", 0.), ("step", 1.), ("count", 5.)],
    );
    let pattern = graph.add(NodeKind::Modulo, [0., 0.]).unwrap();
    set(&mut graph, pattern, &[("b", 2.)]);
    graph.connect(series, pattern, "a").unwrap();
    let cull = graph.add(NodeKind::CullPattern, [0., 0.]).unwrap();
    graph.connect(series, cull, "list").unwrap();
    graph.connect(pattern, cull, "pattern").unwrap();
    let concat = graph.add(NodeKind::ConcatList, [0., 0.]).unwrap();
    graph.connect(series, concat, "a").unwrap();
    graph.connect(cull, concat, "b").unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(
        numbers_of(result.outputs[&cull].as_ref().unwrap()),
        [1., 3.]
    );
    assert_eq!(
        numbers_of(result.outputs[&concat].as_ref().unwrap()),
        [0., 1., 2., 3., 4., 1., 3.]
    );
}

#[test]
fn list_nodes_keep_branches_separate() {
    let mut graph = Graph::default();
    let series = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    set(&mut graph, series, &[("count", 3.)]);
    let grafted = graph.add(NodeKind::Graft, [0., 0.]).unwrap();
    graph.connect(series, grafted, "geometry").unwrap();
    let length = graph.add(NodeKind::ListLength, [0., 0.]).unwrap();
    graph.connect(grafted, length, "list").unwrap();
    let tree = evaluate_one(&graph, length).unwrap();
    assert_eq!(tree.branches.len(), 3);
    assert_eq!(numbers_of(&tree), [1., 1., 1.]);
}

#[test]
fn expression_parses_evaluates_and_rejects_garbage() {
    use nodes::expr::{MAX_EXPR_LEN, parse};
    let eval = |src: &str, vars: [f64; 4]| parse(src).and_then(|e| e.eval(vars));
    assert_eq!(eval("x * 2 + y", [3., 1., 0., 0.]).unwrap(), 7.);
    assert_eq!(eval("x + y + z + w", [1., 2., 3., 4.]).unwrap(), 10.);
    assert_eq!(eval("2 ^ 3 ^ 2", [0.; 4]).unwrap(), 512.);
    assert_eq!(eval("-2 ^ 2", [0.; 4]).unwrap(), -4.);
    assert_eq!(eval("(1 + 2) * 3 % 4", [0.; 4]).unwrap(), 1.);
    assert_eq!(eval("max(x, 3) - min(2, 5)", [1., 0., 0., 0.]).unwrap(), 1.);
    assert!((eval("sin(pi / 2)", [0.; 4]).unwrap() - 1.).abs() < 1e-12);
    // Full-width characters typed through a Japanese IME are accepted.
    assert_eq!(eval("ｘ＊２＋１", [4., 0., 0., 0.]).unwrap(), 9.);
    assert!(parse(nodes::expr::DEFAULT_EXPRESSION).is_ok());
    // Bad text is a Japanese error, never a panic.
    for bad in [
        "",
        "   ",
        "x +",
        "* x",
        "(x",
        "x)",
        "foo(1)",
        "min(1)",
        "sin(1, 2)",
        "1.2.3",
        "1e400",
        "x; drop",
        "日本語",
        "a + b",
        "\u{0}",
    ] {
        let error = parse(bad).unwrap_err();
        assert!(!error.is_empty(), "{bad:?}");
    }
    // Domain errors at evaluation time are errors, never NaN or infinity.
    for bad in [
        "x / 0",
        "x % 0",
        "sqrt(-1)",
        "ln(0)",
        "0 ^ -1",
        "(-8) ^ 0.5",
        "exp(1000)",
    ] {
        assert!(eval(bad, [1., 0., 0., 0.]).is_err(), "{bad}");
    }
    // Length, nesting and size are capped; deep input does not overflow the stack.
    assert!(parse(&"1+".repeat(MAX_EXPR_LEN)).is_err());
    assert!(parse(&format!("{}x{}", "(".repeat(100), ")".repeat(100))).is_err());
    assert!(parse(&format!("{}x", "-".repeat(200))).is_err());
    assert!(parse(&format!("{}x", "2^".repeat(100))).is_err());
    assert!(parse(&"x".repeat(100_000)).is_err());
    assert!(parse(&format!("{}x{}", "sin(".repeat(60), ")".repeat(60))).is_err());
    assert!(parse(&format!("{}x{}", "(".repeat(10), ")".repeat(10))).is_ok());
}

#[test]
fn expression_node_maps_lists_and_keeps_its_text_in_files() {
    let temp = TempDir::new();
    let mut graph = Graph::default();
    let range = graph.add(NodeKind::Range, [0., 0.]).unwrap();
    set(
        &mut graph,
        range,
        &[("start", 0.), ("end", 4.), ("count", 5.)],
    );
    let formula = graph.add(NodeKind::Expression, [0., 0.]).unwrap();
    assert_eq!(
        graph.node(formula).unwrap().script,
        nodes::expr::DEFAULT_EXPRESSION
    );
    graph.node_mut(formula).unwrap().script = "x * x + y".into();
    set(&mut graph, formula, &[("y", 1.)]);
    graph.connect(range, formula, "x").unwrap();
    assert_eq!(
        numbers_of(&evaluate_one(&graph, formula).unwrap()),
        [1., 2., 5., 10., 17.]
    );
    let path = temp.file("expr.morph");
    let project = Project::new("式", graph.clone());
    persistence::save(&path, &project).unwrap();
    assert_eq!(persistence::load(&path).unwrap(), project);
    // A broken formula marks only its own node, and editing the text recomputes it.
    let cube = graph.add(NodeKind::Box, [0., 0.]).unwrap();
    graph.node_mut(formula).unwrap().script = "x +* 2".into();
    let mut engine = Evaluator::default();
    let result = engine.evaluate(&graph, &|| false);
    assert!(result.outputs[&formula].is_err());
    assert!(result.outputs[&cube].is_ok());
    graph.node_mut(formula).unwrap().script = "x".into();
    let result = engine.evaluate(&graph, &|| false);
    assert_eq!(
        numbers_of(result.outputs[&formula].as_ref().unwrap()),
        [0., 1., 2., 3., 4.]
    );
}

#[test]
fn random_and_populate_are_deterministic_and_bounded() {
    let random = |seed: f64| {
        eval_numbers(
            NodeKind::Random,
            &[("count", 200.), ("min", -5.), ("max", 5.), ("seed", seed)],
        )
        .unwrap()
    };
    let a = random(1.);
    assert_eq!(a.len(), 200);
    assert_eq!(a, random(1.));
    assert_ne!(a, random(2.));
    assert!(a.iter().all(|v| (-5. ..5.).contains(v)));
    assert!(eval_numbers(NodeKind::Random, &[("count", 513.)]).is_err());
    assert!(eval_numbers(NodeKind::Random, &[("min", f64::NAN)]).is_err());

    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Populate, [0., 0.]).unwrap();
    set(
        &mut graph,
        id,
        &[
            ("count", 100.),
            ("width", 40.),
            ("depth", 20.),
            ("height", 10.),
        ],
    );
    let tree = evaluate_one(&graph, id).unwrap();
    let points: Vec<_> = tree.branches.values().flatten().collect();
    assert_eq!(points.len(), 100);
    for p in points {
        let Value::Point(p) = p else {
            panic!("point expected")
        };
        assert!(p[0].abs() <= 20. && p[1].abs() <= 10. && (0. ..=10.).contains(&p[2]));
    }
    assert_eq!(evaluate_one(&graph, id).unwrap(), tree);
    set(&mut graph, id, &[("width", -1.)]);
    assert!(evaluate_one(&graph, id).is_err());
}

#[test]
fn noise_is_smooth_deterministic_and_finite_at_extremes() {
    let noise = |params: &[(&str, f64)]| eval_numbers(NodeKind::Noise, params).unwrap()[0];
    let a = noise(&[("x", 3.3), ("y", -1.2), ("z", 7.), ("amp", 5.)]);
    assert_eq!(a, noise(&[("x", 3.3), ("y", -1.2), ("z", 7.), ("amp", 5.)]));
    assert!(a.abs() <= 5.);
    let b = noise(&[("x", 3.31), ("y", -1.2), ("z", 7.), ("amp", 5.)]);
    assert!((a - b).abs() < 0.1, "noise should change smoothly");
    for x in [-1e5, -0.5, 0., 1e-9, 99_999.9, 1e5] {
        let v = noise(&[("x", x), ("y", x), ("z", -x), ("size", 0.1), ("amp", 1e4)]);
        assert!(v.is_finite() && v.abs() <= 1e4);
    }
    assert!(eval_numbers(NodeKind::Noise, &[("size", 0.)]).is_err());
    assert!(eval_numbers(NodeKind::Noise, &[("x", f64::INFINITY)]).is_err());
    for (x, y) in [(0., 0.), (1., 1.), (2., -3.)] {
        // On the integer lattice gradient noise is exactly zero.
        let v = noise(&[("x", x * 20.), ("y", y * 20.), ("z", 0.), ("amp", 1.)]);
        assert!(v.abs() < 1e-12);
    }
}

#[test]
fn noise_deform_keeps_a_vase_closed() {
    let mut graph = Graph::default();
    let vase = graph.add(NodeKind::Vase, [0., 0.]).unwrap();
    for mode in [0., 1., 2.] {
        let id = graph.add(NodeKind::NoiseDeform, [0., 0.]).unwrap();
        set(&mut graph, id, &[("mode", mode), ("amp", 1.)]);
        graph.connect(vase, id, "geometry").unwrap();
        let report = first_mesh_stats(&graph, id);
        assert!(report.is_closed(), "mode {mode}: {report:?}");
        assert!(report.signed_volume_mm3 > 0.);
    }
}

#[test]
fn graph_profile_shell_makes_a_closed_outward_printable_wall() {
    let mut graph = Graph::default();
    let radii = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    set(
        &mut graph,
        radii,
        &[("start", 20.), ("step", 4.), ("count", 5.)],
    );
    let body = graph.add(NodeKind::GraphProfile, [0., 0.]).unwrap();
    graph.connect(radii, body, "radii").unwrap();
    let open = first_mesh_stats(&graph, body);
    assert_eq!(open.open_edges, 64, "only the top rim is open: {open:?}");
    assert_eq!(open.inconsistent_edges + open.non_manifold_edges, 0);
    let shell = graph.add(NodeKind::Shell, [0., 0.]).unwrap();
    graph.connect(body, shell, "geometry").unwrap();
    let solid = first_mesh_stats(&graph, shell);
    assert!(solid.is_closed(), "{solid:?}");
    assert!(solid.signed_volume_mm3 > 0., "{solid:?}");
    // The wall is thin compared with the filled cup.
    set(&mut graph, body, &[("top", 1.)]);
    let cup = first_mesh_stats(&graph, body);
    assert!(cup.is_closed(), "{cup:?}");
    set(&mut graph, body, &[("top", 0.)]);
    assert!(solid.signed_volume_mm3 < cup.signed_volume_mm3 * 0.4);
    // Twisting and noise first, as in the example, still gives a closed wall.
    let noise = graph.add(NodeKind::NoiseDeform, [0., 0.]).unwrap();
    graph.connect(body, noise, "geometry").unwrap();
    let twist = graph.add(NodeKind::Twist, [0., 0.]).unwrap();
    graph.connect(noise, twist, "geometry").unwrap();
    let wall = graph.add(NodeKind::Shell, [0., 0.]).unwrap();
    graph.connect(twist, wall, "geometry").unwrap();
    let report = first_mesh_stats(&graph, wall);
    assert!(
        report.is_closed() && report.signed_volume_mm3 > 0.,
        "{report:?}"
    );
    // Too thick for the shape is an error, not a folded mesh.
    set(&mut graph, shell, &[("thickness", 50.)]);
    assert!(evaluate_one(&graph, shell).is_err());
    // A radius list that dips below 0.5 mm is refused.
    set(
        &mut graph,
        radii,
        &[("start", 40.), ("step", -10.), ("count", 5.)],
    );
    assert!(evaluate_one(&graph, body).is_err());
}

#[test]
fn shell_of_a_box_has_the_exact_hollow_volume() {
    let mut graph = Graph::default();
    let cube = graph.add(NodeKind::Box, [0., 0.]).unwrap();
    let shell = graph.add(NodeKind::Shell, [0., 0.]).unwrap();
    graph.connect(cube, shell, "geometry").unwrap();
    let report = first_mesh_stats(&graph, shell);
    assert!(report.is_closed(), "{report:?}");
    let expected = 40f64.powi(3) - 36f64.powi(3);
    assert!(
        (report.signed_volume_mm3 - expected).abs() < 1e-6,
        "{report:?}"
    );
    // An open plane becomes a closed slab.
    let plane = graph.add(NodeKind::Plane, [0., 0.]).unwrap();
    let slab = graph.add(NodeKind::Shell, [0., 0.]).unwrap();
    graph.connect(plane, slab, "geometry").unwrap();
    let report = first_mesh_stats(&graph, slab);
    assert!(report.is_closed(), "{report:?}");
    assert!((report.signed_volume_mm3 - 100. * 100. * 2.).abs() < 1e-6);
}

#[test]
fn overhang_check_reports_flat_downward_faces() {
    let check = |kind: NodeKind, angle: f64| {
        let mut graph = Graph::default();
        let shape = graph.add(kind, [0., 0.]).unwrap();
        let id = graph.add(NodeKind::OverhangCheck, [0., 0.]).unwrap();
        set(&mut graph, id, &[("angle", angle)]);
        graph.connect(shape, id, "geometry").unwrap();
        numbers_of(&evaluate_one(&graph, id).unwrap())
    };
    // A box only has vertical walls and a bottom on the plate.
    assert_eq!(check(NodeKind::Box, 45.), [0., 0., 0.]);
    // The lower half of a sphere overhangs.
    let sphere = check(NodeKind::Sphere, 45.);
    assert_eq!(sphere.len(), 3);
    assert!(sphere[0] > 5. && sphere[0] < 50., "{sphere:?}");
    assert!(sphere[1] > 0.);
    assert!(sphere[2] > 45. && sphere[2] <= 90.);
    let lenient = check(NodeKind::Sphere, 80.);
    assert!(lenient[0] < sphere[0]);
}

#[test]
fn distance_and_point_component() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    set(&mut graph, a, &[("x", 3.), ("y", 4.), ("z", 0.)]);
    let b = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let d = graph.add(NodeKind::Distance, [0., 0.]).unwrap();
    graph.connect(a, d, "a").unwrap();
    graph.connect(b, d, "b").unwrap();
    let c = graph.add(NodeKind::PointComponent, [0., 0.]).unwrap();
    set(&mut graph, c, &[("axis", 1.)]);
    graph.connect(a, c, "point").unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(numbers_of(result.outputs[&d].as_ref().unwrap()), [5.]);
    assert_eq!(numbers_of(result.outputs[&c].as_ref().unwrap()), [4.]);
    // A number cannot be wired into a point input.
    let n = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    assert!(graph.connect(n, d, "a").is_err());
}

#[test]
fn new_example_works_are_closed_and_use_the_new_nodes() {
    for (index, needed) in [
        (
            8,
            &[
                NodeKind::GraphProfile,
                NodeKind::NoiseDeform,
                NodeKind::Twist,
                NodeKind::Shell,
                NodeKind::Expression,
            ][..],
        ),
        (
            9,
            &[
                NodeKind::Populate,
                NodeKind::Distance,
                NodeKind::Remap,
                NodeKind::Cylinder,
            ][..],
        ),
    ] {
        let project = templates::create(index);
        assert_eq!(project.name, templates::TEMPLATES[index].name);
        let used: Vec<_> = project.graph.nodes.iter().map(|n| n.kind).collect();
        for kind in needed {
            assert!(used.contains(kind), "template {index} lacks {kind:?}");
        }
        let output = project
            .graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::Output)
            .unwrap()
            .id;
        let report = first_mesh_stats(&project.graph, output);
        assert!(report.is_closed(), "template {index}: {report:?}");
        assert!(report.signed_volume_mm3 > 0.);
    }
    // The attractor example makes one column per random point.
    let project = templates::create(9);
    let output = project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Output)
        .unwrap()
        .id;
    assert_eq!(
        evaluate_one(&project.graph, output).unwrap().item_count(),
        60
    );
}

#[test]
fn hostile_settings_on_new_nodes_are_errors_not_panics() {
    let samples = [
        f64::NAN,
        f64::INFINITY,
        -f64::INFINITY,
        -1e300,
        1e300,
        -1.,
        0.,
        0.5,
    ];
    let mut graph = Graph::default();
    let series = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    let cube = graph.add(NodeKind::Box, [0., 0.]).unwrap();
    let points = graph.add(NodeKind::Populate, [0., 0.]).unwrap();
    for (kind, _) in GH_KINDS {
        for spec in kind.spec().inputs.iter().filter(|s| s.default.is_some()) {
            for value in samples {
                let mut g = graph.clone();
                let id = g.add(kind, [0., 0.]).unwrap();
                for input in kind.spec().inputs.iter().filter(|s| s.default.is_none()) {
                    let from = match input.kind {
                        nodes::model::DataType::Point => points,
                        nodes::model::DataType::Mesh | nodes::model::DataType::Geometry => cube,
                        _ => series,
                    };
                    g.connect(from, id, input.key).unwrap();
                }
                set(&mut g, id, &[(spec.key, value)]);
                let result = Evaluator::default().evaluate(&g, &|| false);
                if let Some(Ok(tree)) = result.outputs.get(&id) {
                    for v in tree.branches.values().flatten() {
                        if let Value::Number(n) = v {
                            assert!(n.is_finite(), "{kind:?} {} = {value}", spec.key);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn bed_fit_reports_overflow_per_axis() {
    let check = |dims: [f64; 3], params: &[(&str, f64)]| {
        let mut graph = Graph::default();
        let shape = graph.add(NodeKind::Box, [0., 0.]).unwrap();
        set(
            &mut graph,
            shape,
            &[("width", dims[0]), ("depth", dims[1]), ("height", dims[2])],
        );
        let id = graph.add(NodeKind::MeshBedFit, [0., 0.]).unwrap();
        set(&mut graph, id, params);
        graph.connect(shape, id, "mesh").unwrap();
        numbers_of(&evaluate_one(&graph, id).unwrap())
    };
    // Preset 0 is 180 x 180 x 180 mm.
    assert_eq!(check([40., 40., 40.], &[]), [0., 0., 0., 1.]);
    assert_eq!(check([250., 40., 200.], &[]), [70., 0., 20., 0.]);
    // A custom bed replaces the preset value on that axis only.
    assert_eq!(
        check([250., 40., 200.], &[("bed_x", 300.)]),
        [0., 0., 20., 0.]
    );
}

#[test]
fn creator_5_build_volume_is_shared_and_custom_axes_override_it() {
    let mut graph = Graph::default();
    let printer = graph.add(NodeKind::GcodePrinter, [0., 0.]).unwrap();
    let fit = graph.add(NodeKind::MeshBedFit, [0., 0.]).unwrap();
    let shape = graph.add(NodeKind::Box, [0., 0.]).unwrap();
    graph.connect(shape, fit, "mesh").unwrap();
    set(
        &mut graph,
        shape,
        &[("width", 256.), ("depth", 257.), ("height", 250.)],
    );

    for id in [printer, fit] {
        set(&mut graph, id, &[("preset", 2.)]);
    }
    let printer_bed = |graph: &Graph| {
        let output = evaluate_one(graph, printer).unwrap();
        let Some(Value::Gcode(job)) = output.branches.values().flatten().next() else {
            panic!("expected the printer's G-code job");
        };
        job.printer.bed
    };
    assert_eq!(printer_bed(&graph), [256., 256., 256.]);
    assert_eq!(
        numbers_of(&evaluate_one(&graph, fit).unwrap()),
        [0., 1., 0., 0.]
    );

    for id in [printer, fit] {
        // The printed preset's rated Y limit is 256 mm, so a valid override
        // must stay at or below it while still differing from the preset.
        set(&mut graph, id, &[("bed_y", 250.)]);
    }
    assert_eq!(printer_bed(&graph), [256., 250., 256.]);
    assert_eq!(
        numbers_of(&evaluate_one(&graph, fit).unwrap()),
        [0., 7., 0., 0.]
    );
}

#[test]
fn precise_project_roundtrip_preserves_parameter_bits_and_wires() {
    let temp = TempDir::new();
    let path = temp.file("精度と接続.morph");
    let mut graph = Graph::default();
    let values = [
        -0.0,
        0.0,
        f64::from_bits(1),
        f64::MIN_POSITIVE,
        -f64::MIN_POSITIVE,
        0.010000000000000002,
        1.0000000000000002,
        -12345.678901234567,
        999999.9999999999,
    ];
    for value in values
        .into_iter()
        .chain((0..64).map(|i| f64::from_bits(0x3ff0_0000_0000_0000 + i * 7919)))
    {
        let source = graph.add(NodeKind::Number, [0.125, -0.25]).unwrap();
        graph
            .node_mut(source)
            .unwrap()
            .params
            .insert("value".into(), value);
        let target = graph.add(NodeKind::Add, [200.0, 100.0]).unwrap();
        graph.connect(source, target, "a").unwrap();
    }
    let mut project = Project::new("精度保存", graph);
    project.pan = [-123.4567, 0.12345678];
    project.zoom = 0.73123455;
    persistence::save(&path, &project).unwrap();
    let reopened = persistence::load(&path).unwrap();
    assert_eq!(reopened, project);
    assert!(persistence::same_parameter_bits(
        &reopened.graph,
        &project.graph
    ));
    assert_eq!(
        reopened.pan.map(f32::to_bits),
        project.pan.map(f32::to_bits)
    );
    assert_eq!(reopened.zoom.to_bits(), project.zoom.to_bits());
}

#[test]
fn manual_save_retains_last_good_bytes_and_rejects_corrupt_destination() {
    let temp = TempDir::new();
    let path = temp.file("日本語.morph");
    let backup = temp.file(".nodes-backups/日本語.morph/previous.morph");
    let first = templates::create(0);
    let second = templates::create(1);
    persistence::save_with_backup(&path, &first).unwrap();
    let first_bytes = fs::read(&path).unwrap();
    persistence::save_with_backup(&path, &second).unwrap();
    assert_eq!(fs::read(&backup).unwrap(), first_bytes);
    assert_eq!(persistence::load(&backup).unwrap(), first);
    assert_eq!(persistence::load(&path).unwrap(), second);

    fs::write(&path, b"{broken").unwrap();
    assert!(persistence::save_with_backup(&path, &first).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"{broken");
    assert_eq!(fs::read(&backup).unwrap(), first_bytes);
}

#[test]
fn manual_save_does_not_replace_original_when_backup_cannot_be_created() {
    let temp = TempDir::new();
    let path = temp.file("original.morph");
    let first = templates::create(0);
    persistence::save_with_backup(&path, &first).unwrap();
    let original = fs::read(&path).unwrap();
    fs::write(temp.file(".nodes-backups"), b"unrelated file").unwrap();
    assert!(persistence::save_with_backup(&path, &templates::create(1)).is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(
        fs::read(temp.file(".nodes-backups")).unwrap(),
        b"unrelated file"
    );
}

#[test]
fn read_only_project_is_not_replaced_even_with_writable_parent() {
    let temp = TempDir::new();
    let path = temp.file("readonly.morph");
    persistence::save(&path, &templates::create(0)).unwrap();
    let original = fs::read(&path).unwrap();
    let permissions = fs::metadata(&path).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();
    let result = persistence::save(&path, &templates::create(1));
    let manual_result = persistence::save_with_backup(&path, &templates::create(1));
    fs::set_permissions(&path, permissions).unwrap();
    assert!(result.is_err());
    assert!(manual_result.is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn project_save_does_not_replace_a_symbolic_link_or_its_target() {
    let temp = TempDir::new();
    let path = temp.file("target.morph");
    let link = temp.file("link.morph");
    persistence::save(&path, &templates::create(0)).unwrap();
    let original = fs::read(&path).unwrap();
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(persistence::save(&link, &templates::create(1)).is_err());
    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn independent_recovery_slots_do_not_overwrite_each_other_or_legacy_snapshot() {
    let temp = TempDir::new();
    let legacy = temp.file("recovery.morph");
    let old = templates::create(0);
    let first = templates::create(1);
    let second = templates::create(2);
    persistence::save(&legacy, &old).unwrap();
    let slot_a = persistence::RecoverySlot::new(&legacy).unwrap();
    let slot_b = persistence::RecoverySlot::new(&legacy).unwrap();
    assert_ne!(slot_a.path(), slot_b.path());
    assert_eq!(
        persistence::list_recovery_paths(&legacy).unwrap(),
        vec![legacy.clone()]
    );
    slot_a.save(&first).unwrap();
    slot_b.save(&second).unwrap();
    let candidates = persistence::list_recovery_paths(&legacy).unwrap();
    assert_eq!(candidates.len(), 3);
    assert!(candidates.iter().any(|path| path == slot_a.path()));
    assert!(candidates.iter().any(|path| path == slot_b.path()));
    assert!(candidates.contains(&legacy));
    assert_eq!(persistence::load(slot_a.path()).unwrap(), first);
    assert_eq!(persistence::load(slot_b.path()).unwrap(), second);
    assert_eq!(persistence::load(&legacy).unwrap(), old);

    slot_a.clear().unwrap();
    assert_eq!(persistence::list_recovery_paths(&legacy).unwrap().len(), 2);
    assert_eq!(persistence::load(slot_b.path()).unwrap(), second);
    assert_eq!(persistence::load(&legacy).unwrap(), old);
    let preserved = slot_b.path().to_path_buf();
    drop(slot_b);
    assert_eq!(persistence::load(&preserved).unwrap(), second);
}

#[test]
fn broken_recovery_is_not_opened_and_other_snapshots_remain_available() {
    let temp = TempDir::new();
    let legacy = temp.file("recovery.morph");
    let first = persistence::RecoverySlot::new(&legacy).unwrap();
    let second = persistence::RecoverySlot::new(&legacy).unwrap();
    let original = templates::create(0);
    first.save(&original).unwrap();
    fs::write(second.path(), b"{truncated").unwrap();
    let candidates = persistence::list_recovery_paths(&legacy).unwrap();
    assert_eq!(candidates.len(), 2);
    assert!(persistence::load(second.path()).is_err());
    assert_eq!(persistence::load(first.path()).unwrap(), original);
    assert_eq!(fs::read(second.path()).unwrap(), b"{truncated");
}

#[test]
fn recovery_retains_previous_checkpoint_and_does_not_rotate_unchanged() {
    let temp = TempDir::new();
    let legacy = temp.file("recovery.morph");
    let slot = persistence::RecoverySlot::new(&legacy).unwrap();
    let first = templates::create(0);
    let second = templates::create(1);
    let third = templates::create(2);
    slot.save(&first).unwrap();
    let first_bytes = fs::read(slot.path()).unwrap();
    let fallback = slot.path().with_file_name("previous.morph");
    slot.save(&second).unwrap();
    assert_eq!(fs::read(&fallback).unwrap(), first_bytes);
    slot.save(&second).unwrap();
    assert_eq!(fs::read(&fallback).unwrap(), first_bytes);
    assert_eq!(persistence::load(slot.path()).unwrap(), second);

    // An interrupted staging write is not a published recovery checkpoint.
    let staging = slot.path().with_file_name(".morphlet-interrupted.tmp");
    fs::write(&staging, b"{partial").unwrap();
    fs::write(slot.path(), b"{broken").unwrap();
    let candidates = persistence::list_recovery_paths(&legacy).unwrap();
    assert_eq!(candidates.len(), 2);
    assert!(candidates.contains(&fallback));
    assert!(!candidates.contains(&staging));
    assert!(slot.save(&third).is_err());
    assert_eq!(fs::read(&fallback).unwrap(), first_bytes);
    assert_eq!(persistence::load(&fallback).unwrap(), first);
    assert_eq!(fs::read(slot.path()).unwrap(), b"{broken");

    slot.clear().unwrap();
    assert!(
        persistence::list_recovery_paths(&legacy)
            .unwrap()
            .is_empty()
    );
    assert!(staging.exists());
}

#[test]
fn unreadable_latest_recovery_continues_in_a_new_slot_and_keeps_the_old_snapshot() {
    let temp = TempDir::new();
    let legacy = temp.file("recovery.morph");
    let mut slot = persistence::RecoverySlot::new(&legacy).unwrap();
    let first = templates::create(0);
    let second = templates::create(1);
    slot.save(&first).unwrap();
    let first_bytes = fs::read(slot.path()).unwrap();
    let fallback = slot.path().with_file_name("previous.morph");
    slot.save(&second).unwrap();
    assert_eq!(fs::read(&fallback).unwrap(), first_bytes);

    // The latest snapshot cannot be decoded. Autosave must still advance,
    // while the broken file and the known-good fallback stay untouched.
    let broken = slot.path().to_path_buf();
    fs::write(&broken, b"{broken").unwrap();
    let third = templates::create(2);
    slot.save_rotating(&third).unwrap();
    assert_ne!(slot.path(), &broken);
    assert_eq!(fs::read(&broken).unwrap(), b"{broken");
    assert_eq!(fs::read(&fallback).unwrap(), first_bytes);
    assert_eq!(persistence::load(&fallback).unwrap(), first);
    assert_eq!(persistence::load(slot.path()).unwrap(), third);

    let candidates = persistence::list_recovery_paths(&legacy).unwrap();
    assert_eq!(candidates.len(), 3);
    assert!(candidates.contains(&broken));
    assert!(candidates.contains(&fallback));
    assert!(candidates.contains(&slot.path().to_path_buf()));
}

#[test]
fn failed_write_after_rotation_preserves_latest_previous_bytes_and_listing() {
    let temp = TempDir::new();
    let legacy = temp.file("recovery.morph");
    let mut slot = persistence::RecoverySlot::new(&legacy).unwrap();
    let first = templates::create(0);
    let second = templates::create(1);

    // Latest is second; the known-good fallback is first.
    slot.save(&first).unwrap();
    let first_bytes = fs::read(slot.path()).unwrap();
    slot.save(&second).unwrap();
    let old_latest = slot.path().to_path_buf();
    let old_previous = old_latest.with_file_name("previous.morph");
    let latest_checksum = old_latest.with_extension("morph.checksum");
    let previous_checksum = old_previous.with_extension("morph.checksum");
    let latest_digest = fs::read(&latest_checksum).unwrap();
    let previous_digest = fs::read(&previous_checksum).unwrap();
    assert_eq!(fs::read(&old_previous).unwrap(), first_bytes);

    // An unreadable latest forces the real rotation path. The replacement
    // passes validation but exceeds the serialized 8 MB limit, so the write
    // into the fresh slot fails without relying on OS permissions.
    fs::write(&old_latest, b"{broken").unwrap();
    let script_bytes = nodes::script::MAX_SCRIPT_BYTES;
    let nodes_needed = MAX_PROJECT_BYTES / script_bytes + 1;
    assert!(nodes_needed <= nodes::model::MAX_NODES);
    let mut graph = Graph::default();
    let script = "a".repeat(script_bytes);
    for _ in 0..nodes_needed {
        let id = graph.add(NodeKind::Expression, [0., 0.]).unwrap();
        graph.node_mut(id).unwrap().script.clone_from(&script);
    }
    let oversized = Project::new("oversized", graph);
    oversized.validate().unwrap();

    let error = slot.save_rotating(&oversized).unwrap_err();

    // Rotation moved to a fresh slot, but the failed write published nothing.
    assert!(error.contains("8 MB"), "{error}");
    assert_ne!(slot.path(), &old_latest);
    assert!(!slot.path().exists());
    assert!(!slot.path().with_extension("morph.checksum").exists());
    assert_eq!(fs::read(&old_latest).unwrap(), b"{broken");
    assert_eq!(fs::read(&old_previous).unwrap(), first_bytes);
    assert_eq!(fs::read(latest_checksum).unwrap(), latest_digest);
    assert_eq!(fs::read(previous_checksum).unwrap(), previous_digest);
    assert!(persistence::load_recovery(&old_latest).is_err());
    assert_eq!(persistence::load_recovery(&old_previous).unwrap(), first);

    // Both the corrupt candidate and the valid fallback remain discoverable.
    let candidates = persistence::list_recovery_paths(&legacy).unwrap();
    assert_eq!(candidates.len(), 2);
    assert!(candidates.contains(&old_latest));
    assert!(candidates.contains(&old_previous));
}

#[test]
fn read_only_latest_recovery_continues_in_a_new_slot_without_replacing_it() {
    let temp = TempDir::new();
    let legacy = temp.file("recovery.morph");
    let mut slot = persistence::RecoverySlot::new(&legacy).unwrap();
    let first = templates::create(0);
    let second = templates::create(1);
    slot.save(&first).unwrap();
    let original_path = slot.path().to_path_buf();
    let original = fs::read(&original_path).unwrap();
    let permissions = fs::metadata(&original_path).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&original_path, readonly).unwrap();

    let result = slot.save_rotating(&second);
    // Restore before assertions so the temporary directory can be cleaned up.
    fs::set_permissions(&original_path, permissions).unwrap();
    result.unwrap();

    assert_ne!(slot.path(), &original_path);
    assert_eq!(fs::read(&original_path).unwrap(), original);
    assert_eq!(persistence::load(&original_path).unwrap(), first);
    assert_eq!(persistence::load(slot.path()).unwrap(), second);
    let candidates = persistence::list_recovery_paths(&legacy).unwrap();
    assert_eq!(candidates.len(), 2);
    assert!(candidates.contains(&original_path));
    assert!(candidates.contains(&slot.path().to_path_buf()));
}

#[test]
fn recovery_backup_failure_leaves_latest_checkpoint_intact() {
    let temp = TempDir::new();
    let legacy = temp.file("recovery.morph");
    let slot = persistence::RecoverySlot::new(&legacy).unwrap();
    let first = templates::create(0);
    slot.save(&first).unwrap();
    let before = fs::read(slot.path()).unwrap();
    fs::create_dir(slot.path().with_file_name("previous.morph")).unwrap();
    assert!(slot.save(&templates::create(1)).is_err());
    assert_eq!(fs::read(slot.path()).unwrap(), before);
    assert_eq!(persistence::load(slot.path()).unwrap(), first);
}

const COMPACT_FIXTURE_NODES: usize = 8_000;

/// A valid project whose compact JSON is exactly `target_bytes` long.
/// Every script is a line comment, so ASCII padding needs no JSON escaping.
fn compact_fixture(target_bytes: usize) -> Project {
    let mut graph = Graph::default();
    let base_script = format!("//{}", "x".repeat(720));
    for index in 0..COMPACT_FIXTURE_NODES {
        let id = graph
            .add(
                NodeKind::Script,
                [(index % 128) as f32 * 200., (index / 128) as f32 * 100.],
            )
            .unwrap();
        graph.node_mut(id).unwrap().script = base_script.clone();
    }
    let mut project = Project::new("compact recovery fixture", graph);
    let base_len = serde_json::to_vec(&project).unwrap().len();
    assert!(base_len <= target_bytes, "{base_len} > {target_bytes}");
    let mut remaining = target_bytes - base_len;
    for node in &mut project.graph.nodes {
        if remaining == 0 {
            break;
        }
        let script = &mut node.script;
        let room = nodes::script::MAX_SCRIPT_BYTES - script.len();
        let add = remaining.min(room);
        script.extend(std::iter::repeat('x').take(add));
        remaining -= add;
    }
    assert_eq!(remaining, 0, "fixture capacity exhausted");
    project.validate().unwrap();
    assert_eq!(serde_json::to_vec(&project).unwrap().len(), target_bytes);
    project
}

fn assert_no_recovery_staging(directory: &std::path::Path) {
    assert!(fs::read_dir(directory).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".morphlet-")
    }));
}

#[test]
fn compact_recovery_fallback_protects_current_and_emergency_snapshots() {
    let temp = TempDir::new();
    let legacy = temp.file("recovery.morph");
    let mut slot = persistence::RecoverySlot::new(&legacy).unwrap();
    let first = templates::create(0);
    let second = templates::create(1);
    slot.save(&first).unwrap();
    slot.save(&second).unwrap();
    let fallback = slot.path().with_file_name("previous.morph");
    let first_bytes = fs::read(&fallback).unwrap();
    let second_bytes = fs::read(slot.path()).unwrap();
    assert_eq!(
        first_bytes,
        persistence::encode_normal_copy(&first).unwrap()
    );
    assert_eq!(
        second_bytes,
        persistence::encode_normal_copy(&second).unwrap()
    );

    let compact = compact_fixture(MAX_PROJECT_BYTES - 512 * 1024);
    let compact_bytes = serde_json::to_vec(&compact).unwrap();
    assert!(compact_bytes.len() <= MAX_PROJECT_BYTES);
    let pretty_error = persistence::encode_normal_copy(&compact).unwrap_err();
    assert!(pretty_error.contains("8 MB"), "{pretty_error}");

    // The emergency save path (`save`) accepts the compact snapshot.
    slot.save(&compact).unwrap();
    let latest = slot.path().to_path_buf();
    let latest_bytes = fs::read(&latest).unwrap();
    assert_eq!(latest_bytes, compact_bytes);
    assert_ne!(latest_bytes.last(), Some(&b'\n'));
    assert_eq!(fs::read(&fallback).unwrap(), second_bytes);
    assert!(latest.with_extension("morph.checksum").is_file());
    assert_eq!(persistence::load_recovery(&latest).unwrap(), compact);
    assert_eq!(persistence::load_recovery(&fallback).unwrap(), second);

    // The current periodic path (`save_rotating`) also rotates compact bytes.
    let mut edited = compact.clone();
    edited.name = "compact recovery edited".into();
    let edited_bytes = serde_json::to_vec(&edited).unwrap();
    assert!(!slot.save_rotating(&edited).unwrap());
    assert_eq!(slot.path(), latest.as_path());
    assert_eq!(fs::read(&fallback).unwrap(), latest_bytes);
    assert_eq!(fs::read(&latest).unwrap(), edited_bytes);
    assert_ne!(edited_bytes.last(), Some(&b'\n'));
    assert_eq!(persistence::load_recovery(&latest).unwrap(), edited);
    assert_eq!(persistence::load_recovery(&fallback).unwrap(), compact);
    assert_no_recovery_staging(latest.parent().unwrap());
    assert_eq!(persistence::list_recovery_paths(&legacy).unwrap().len(), 2);
}

#[test]
fn recovery_accepts_compact_snapshot_exactly_at_limit_without_newline() {
    let temp = TempDir::new();
    let legacy = temp.file("recovery.morph");
    let slot = persistence::RecoverySlot::new(&legacy).unwrap();
    let project = compact_fixture(MAX_PROJECT_BYTES);
    let compact = serde_json::to_vec(&project).unwrap();
    assert_eq!(compact.len(), MAX_PROJECT_BYTES);
    let pretty_error = persistence::encode_normal_copy(&project).unwrap_err();
    assert!(pretty_error.contains("8 MB"), "{pretty_error}");

    slot.save(&project).unwrap();
    let bytes = fs::read(slot.path()).unwrap();
    assert_eq!(bytes, compact);
    assert_eq!(bytes.len(), MAX_PROJECT_BYTES);
    assert_ne!(bytes.last(), Some(&b'\n'));
    assert!(slot.path().with_extension("morph.checksum").is_file());
    assert_eq!(persistence::load_recovery(slot.path()).unwrap(), project);
}

#[test]
fn recovery_rejects_compact_overflow_and_preserves_old_generation() {
    let temp = TempDir::new();
    let legacy = temp.file("recovery.morph");
    let mut slot = persistence::RecoverySlot::new(&legacy).unwrap();
    let first = templates::create(0);
    let second = templates::create(1);
    slot.save(&first).unwrap();
    slot.save(&second).unwrap();
    let latest = slot.path().to_path_buf();
    let fallback = latest.with_file_name("previous.morph");
    let files = [
        latest.clone(),
        fallback.clone(),
        latest.with_extension("morph.checksum"),
        fallback.with_extension("morph.checksum"),
    ];
    let before = files.each_ref().map(|path| fs::read(path).unwrap());

    let too_large = compact_fixture(MAX_PROJECT_BYTES + 1);
    assert_eq!(
        serde_json::to_vec(&too_large).unwrap().len(),
        MAX_PROJECT_BYTES + 1
    );
    let error = slot.save(&too_large).unwrap_err();
    assert!(error.contains("8 MB"), "{error}");
    assert_eq!(slot.path(), latest.as_path());
    assert_eq!(files.each_ref().map(|path| fs::read(path).unwrap()), before);
    assert_eq!(persistence::load_recovery(&latest).unwrap(), second);
    assert_eq!(persistence::load_recovery(&fallback).unwrap(), first);
    assert_no_recovery_staging(latest.parent().unwrap());

    let error = slot.save_rotating(&too_large).unwrap_err();
    assert!(error.contains("8 MB"), "{error}");
    assert_eq!(slot.path(), latest.as_path());
    assert_eq!(files.each_ref().map(|path| fs::read(path).unwrap()), before);
    assert_eq!(persistence::load_recovery(&latest).unwrap(), second);
    assert_eq!(persistence::load_recovery(&fallback).unwrap(), first);
    assert_no_recovery_staging(latest.parent().unwrap());
    assert_eq!(persistence::list_recovery_paths(&legacy).unwrap().len(), 2);
}

#[test]
fn recovery_does_not_fallback_for_validation_errors() {
    let temp = TempDir::new();
    let legacy = temp.file("recovery.morph");
    let mut slot = persistence::RecoverySlot::new(&legacy).unwrap();
    let mut invalid = templates::create(0);
    invalid.name = "x".repeat(MAX_PROJECT_NAME_BYTES + 1);
    let expected = persistence::encode_normal_copy(&invalid).unwrap_err();
    assert!(!expected.contains("8 MB"), "{expected}");

    let error = slot.save(&invalid).unwrap_err();
    assert_eq!(error, expected);
    assert!(!slot.path().exists());
    assert!(!slot.path().with_extension("morph.checksum").exists());

    let error = slot.save_rotating(&invalid).unwrap_err();
    assert_eq!(error, expected);
    assert!(!slot.path().exists());
    assert!(!slot.path().with_extension("morph.checksum").exists());
    assert!(
        persistence::list_recovery_paths(&legacy)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn project_name_byte_limit_matches_save_validation_and_handles_japanese() {
    let temp = TempDir::new();
    let path = temp.file("名前.morph");
    // 341 Japanese characters are 1023 bytes; one ASCII byte reaches the
    // exact 1024-byte limit that validate() accepts.
    let japanese = "あ".repeat(MAX_PROJECT_NAME_BYTES / 3);
    assert_eq!(japanese.len(), 1023);
    assert!(persistence::valid_project_name(&japanese));
    let exact = format!("{japanese}a");
    assert_eq!(exact.len(), MAX_PROJECT_NAME_BYTES);
    assert!(persistence::valid_project_name(&exact));
    persistence::save(&path, &Project::new(exact.clone(), Graph::default())).unwrap();
    assert_eq!(persistence::load(&path).unwrap().name, exact);

    let too_long = format!("{exact}a");
    assert_eq!(too_long.len(), MAX_PROJECT_NAME_BYTES + 1);
    assert!(!persistence::valid_project_name(&too_long));
    let before = fs::read(&path).unwrap();
    assert!(persistence::save(&path, &Project::new(too_long, Graph::default())).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(!persistence::valid_project_name("nul\0name"));
}

#[test]
fn project_10000_nodes_persistence_baseline() {
    use std::io::Write;
    use std::time::Instant;

    let temp = TempDir::new();
    let path = temp.file("large.morph");
    let mut graph = Graph::default();
    for index in 0..5_000 {
        let x = (index % 100) as f32 * 300.0;
        let y = (index / 100) as f32 * 160.0;
        let source = graph.add(NodeKind::Number, [x, y]).unwrap();
        graph.add(NodeKind::Add, [x + 150.0, y]).unwrap();
        graph
            .nodes
            .last_mut()
            .unwrap()
            .inputs
            .insert("a".into(), source);
    }
    let mut project = Project::new("10000 wired nodes", graph);
    project.validate().unwrap();

    let start = Instant::now();
    persistence::save(&path, &project).unwrap();
    let save_time = start.elapsed();
    let bytes = fs::metadata(&path).unwrap().len();
    let start = Instant::now();
    let loaded = persistence::load(&path).unwrap();
    let load_time = start.elapsed();

    assert_eq!(loaded, project);
    assert_eq!(loaded.graph.nodes.len(), 10_000);
    assert!(bytes <= MAX_PROJECT_BYTES as u64);

    project.name.push_str(" edited");
    let start = Instant::now();
    persistence::save_with_backup(&path, &project).unwrap();
    let backup_save_time = start.elapsed();
    assert_eq!(persistence::load(&path).unwrap(), project);
    let backup = temp.file(".nodes-backups/large.morph/previous.morph");
    assert_eq!(persistence::load(&backup).unwrap(), loaded);

    // Direct stderr avoids libtest capture, so passing CI logs retain timings.
    let _ = writeln!(
        std::io::stderr(),
        "persistence_baseline nodes=10000 wires=5000 bytes={bytes} save_ms={} load_ms={} backup_save_ms={}",
        save_time.as_millis(),
        load_time.as_millis(),
        backup_save_time.as_millis()
    );
}

// Remap keeps proportions for tiny nonzero source ranges.
fn remap_range_list(input: &[f64], source: Option<[f64; 2]>, clamp: bool) -> Vec<f64> {
    let values: Vec<_> = input.iter().copied().map(Value::Number).collect();
    let [lo, hi] = source.unwrap_or([0., 1.]);
    let output = gh_nodes::run_list(
        NodeKind::Remap,
        &[
            &values,
            &[Value::Number(10.)],
            &[Value::Number(30.)],
            &[Value::Number(f64::from(u8::from(source.is_some())))],
            &[Value::Number(lo)],
            &[Value::Number(hi)],
            &[Value::Number(f64::from(u8::from(clamp)))],
        ],
        &|| false,
    )
    .unwrap();
    output.iter().map(|v| v.number().unwrap()).collect()
}

#[test]
fn auto_remap_of_tiny_series_survives_native_reload() {
    let mut graph = Graph::default();
    let series = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    graph.node_mut(series).unwrap().params.extend([
        ("start".into(), 0.),
        ("step".into(), 2.5e-13),
        ("count".into(), 3.),
    ]);
    let remap = graph.add(NodeKind::Remap, [200., 0.]).unwrap();
    graph
        .node_mut(remap)
        .unwrap()
        .params
        .extend([("target_min".into(), 10.), ("target_max".into(), 30.)]);
    graph.connect(series, remap, "values").unwrap();

    let bytes = serde_json::to_vec(&Project::new("Remap", graph)).unwrap();
    let reloaded = decode_project(&bytes).unwrap();
    let output = Evaluator::default().evaluate(&reloaded.graph, &|| false);
    let tree = output.outputs[&remap].as_ref().unwrap();
    assert_eq!(
        tree.branches,
        [(
            vec![0],
            vec![Value::Number(10.), Value::Number(20.), Value::Number(30.)]
        )]
        .into()
    );
}

#[test]
fn explicit_tiny_descending_range_retains_clamp_and_extrapolation() {
    let step = 2.0_f64.powi(-44);
    let input = [3. * step, 2. * step, step, 0., -step];
    let source = Some([2. * step, 0.]);
    assert_eq!(
        remap_range_list(&input, source, false),
        [0., 10., 20., 30., 40.]
    );
    assert_eq!(
        remap_range_list(&input, source, true),
        [10., 10., 20., 30., 30.]
    );
}

#[test]
fn subnormal_nonzero_range_is_distinct_from_equal_endpoints() {
    let step = f64::from_bits(1);
    assert_eq!(
        remap_range_list(&[0., step, 2. * step], None, false),
        [10., 20., 30.]
    );
    assert_eq!(remap_range_list(&[step; 3], None, false), [20.; 3]);
    assert_eq!(
        remap_range_list(&[0., step, 2. * step], Some([-0., 0.]), true),
        [20.; 3]
    );
}

// GHX: two Number Slider wires into one Addition input keep archive source order.
const ORDERED: &str = include_str!("fixtures/ghx/ordered.ghx");
const REVERSED: &str = include_str!("fixtures/ghx/reversed.ghx");
const PARAMETER_TYPE: &str = "8ec86459-bf01-4409-baee-174d0d2b13d0";

#[test]
fn adds_two_slider_sources_in_archive_order_after_native_round_trip() {
    for (input, expected) in [(ORDERED, [12., 15.]), (REVERSED, [15., 12.])] {
        let project = convert(input.as_bytes()).unwrap();
        let serialized = serde_json::to_string(&project).unwrap();
        let project: Project = serde_json::from_str(&serialized).unwrap();
        let output = project
            .graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::Add)
            .unwrap();
        assert_eq!(
            project
                .graph
                .nodes
                .iter()
                .filter(|n| n.kind == NodeKind::MergeTree)
                .count(),
            1
        );
        let eval = Evaluator::default().evaluate(&project.graph, &|| false);
        assert_eq!(
            eval.outputs[&output.id].as_ref().unwrap().branches[&vec![0]],
            expected.map(Value::Number)
        );
    }
}

#[test]
fn source_indices_determine_order_not_physical_xml_item_order() {
    const ONE: &str =
        r#"<item name="Source" index="0">11111111-1111-1111-1111-111111111110</item>"#;
    const TWO: &str =
        r#"<item name="Source" index="1">11111111-1111-1111-1111-111111111111</item>"#;
    assert!(ORDERED.contains(&format!("{ONE}{TWO}")));
    let input = ORDERED.replace(&format!("{ONE}{TWO}"), &format!("{TWO}{ONE}"));
    let report = inspect(input.as_bytes()).unwrap();
    let indices: Vec<_> = report
        .connections
        .iter()
        .filter(|w| w.target_port == Some(0))
        .map(|w| w.source_object)
        .collect();
    assert_eq!(indices, [Some(0), Some(1)]);
    let project = convert(input.as_bytes()).unwrap();
    let helper = project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::MergeTree)
        .unwrap();
    assert_eq!(helper.inputs["a"], project.graph.nodes[0].id);
    assert_eq!(helper.inputs["b"], project.graph.nodes[1].id);
}

#[test]
fn still_refuses_duplicate_sources_modifiers_and_unproven_parameter_types() {
    let duplicate = ORDERED.replace(
        r#"name="Source" index="1">11111111-1111-1111-1111-111111111111"#,
        r#"name="Source" index="1">11111111-1111-1111-1111-111111111110"#,
    );
    let modifier = ORDERED.replace(
        r#"<item name="Name">A</item>"#,
        r#"<item name="Name">A</item><item name="DataMapping">2</item>"#,
    );
    let unknown = ORDERED.replace(PARAMETER_TYPE, "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa");
    for input in [duplicate, modifier, unknown] {
        assert_ne!(input, ORDERED);
        assert!(inspect(input.as_bytes()).is_ok());
        assert!(convert(input.as_bytes()).is_err());
    }
}

// Backup staging regressions (PR 467)
mod backup_staging_regressions {
    use nodes::model::{Graph, NodeKind};
    use nodes::persistence::{self, Project, RecoverySlot};
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
    };
    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "nodes-backup-staging-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn project(label: &str) -> Project {
        Project::new(label, Graph::default())
    }

    fn oversized_but_valid_project() -> Project {
        let mut graph = Graph::default();
        let payload = format!("{}1", "// linked worksheet revision\n".repeat(265));
        for index in 0..1150 {
            let id = graph
                .add(
                    NodeKind::Script,
                    [(index % 20) as f32 * 200., (index / 20) as f32 * 100.],
                )
                .unwrap();
            graph.node_mut(id).unwrap().script = payload.clone();
        }
        let result = Project::new("C: large edited project", graph);
        result.validate().unwrap();
        result
    }

    fn assert_no_staging_files(path: &Path) {
        assert!(fs::read_dir(path).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".morphlet-")
        }));
    }

    #[test]
    fn rejected_manual_save_keeps_both_current_and_previous_bytes() {
        let temp = Dir::new();
        let path = temp.0.join("設計.morph");
        let backup = temp.0.join(".nodes-backups/設計.morph/previous.morph");
        persistence::save_with_backup(&path, &project("A")).unwrap();
        let a = fs::read(&path).unwrap();
        persistence::save_with_backup(&path, &project("B")).unwrap();
        let b = fs::read(&path).unwrap();
        assert_eq!(fs::read(&backup).unwrap(), a);

        let error =
            persistence::save_with_backup(&path, &oversized_but_valid_project()).unwrap_err();
        assert!(error.contains("8 MB"), "{error}");
        assert_eq!(fs::read(&path).unwrap(), b);
        assert_eq!(fs::read(&backup).unwrap(), a);
        assert_no_staging_files(&temp.0);

        persistence::save_with_backup(&path, &project("compact C")).unwrap();
        assert_eq!(persistence::load(&path).unwrap().name, "compact C");
        assert_eq!(fs::read(&backup).unwrap(), b);
    }

    #[test]
    fn rejected_autosave_keeps_both_current_and_previous_checkpoints() {
        let temp = Dir::new();
        let slot = RecoverySlot::new(&temp.0.join("legacy.morph")).unwrap();
        let fallback = slot.path().with_file_name("previous.morph");
        slot.save(&project("A")).unwrap();
        let a = fs::read(slot.path()).unwrap();
        slot.save(&project("B")).unwrap();
        let b = fs::read(slot.path()).unwrap();
        assert_eq!(fs::read(&fallback).unwrap(), a);

        let error = slot.save(&oversized_but_valid_project()).unwrap_err();
        assert!(error.contains("8 MB"), "{error}");
        assert_eq!(fs::read(slot.path()).unwrap(), b);
        assert_eq!(fs::read(&fallback).unwrap(), a);
        assert_no_staging_files(slot.path().parent().unwrap());

        slot.save(&project("compact C")).unwrap();
        assert_eq!(persistence::load(slot.path()).unwrap().name, "compact C");
        assert_eq!(fs::read(fallback).unwrap(), b);
    }

    #[test]
    fn backup_publication_failure_still_blocks_replacement_and_cleans_staging() {
        let temp = Dir::new();
        let path = temp.0.join("existing.morph");
        let backup = temp.0.join(".nodes-backups/existing.morph/previous.morph");
        persistence::save_with_backup(&path, &project("B")).unwrap();
        let b = fs::read(&path).unwrap();
        fs::create_dir_all(&backup).unwrap();
        assert!(persistence::save_with_backup(&path, &project("C")).is_err());
        assert_eq!(fs::read(&path).unwrap(), b);
        assert!(backup.is_dir());
        assert_no_staging_files(&temp.0);

        let slot = RecoverySlot::new(&temp.0.join("legacy.morph")).unwrap();
        slot.save(&project("B")).unwrap();
        let b = fs::read(slot.path()).unwrap();
        let fallback = slot.path().with_file_name("previous.morph");
        fs::create_dir(&fallback).unwrap();
        assert!(slot.save(&project("C")).is_err());
        assert_eq!(fs::read(slot.path()).unwrap(), b);
        assert!(fallback.is_dir());
        assert_no_staging_files(slot.path().parent().unwrap());
    }
}

#[cfg(test)]
mod port_empty_topology_graph {
    use nodes::{
        engine::Evaluator,
        model::{Graph, NodeKind, Tree, Value},
        multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT},
        persistence::{Project, decode_project},
    };

    fn point_input() -> Tree {
        Tree {
            branches: [
                (
                    vec![2, 3],
                    vec![Value::Point([7., 8., 9.]), Value::Point([1., 2., 3.])],
                ),
                (vec![5], vec![]),
            ]
            .into(),
        }
    }

    fn projection(axis: usize) -> Tree {
        Tree {
            branches: [
                (
                    vec![2, 3],
                    vec![
                        Value::Number([7., 8., 9.][axis]),
                        Value::Number([1., 2., 3.][axis]),
                    ],
                ),
                (vec![5], vec![]),
            ]
            .into(),
        }
    }

    #[test]
    fn v2_coordinates_preserve_no_branches_and_distinguish_explicit_empties() {
        let mut graph = Graph::default();
        let empty = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let mixed = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let stats = graph.add(NodeKind::TreeStatistics, [0.; 2]).unwrap();
        graph.bake_node(empty, &Tree::default()).unwrap();
        graph.bake_node(mixed, &point_input()).unwrap();
        let mut doc = PortProject::from_legacy(Project::new("XYZ tree topology", graph)).unwrap();
        let x = PortRef {
            node: empty,
            port: X_PORT,
        };
        doc.connect(x, stats, NodeKind::TreeStatistics.spec().inputs[0].key)
            .unwrap();
        let doc = PortProject::decode(&doc.encode().unwrap()).unwrap();

        let mut evaluator = PortEvaluator::default();
        let requested: Vec<_> = [empty, mixed]
            .into_iter()
            .flat_map(|node| [X_PORT, Y_PORT, Z_PORT].map(move |port| PortRef { node, port }))
            .collect();
        for _ in 0..2 {
            let result = evaluator.evaluate(&doc, &requested, &|| false).unwrap();
            assert_eq!(
                result.outputs[&PortRef::primary(empty)],
                Ok(Tree::default())
            );
            assert_eq!(result.outputs[&PortRef::primary(mixed)], Ok(point_input()));
            for (axis, port) in [X_PORT, Y_PORT, Z_PORT].into_iter().enumerate() {
                assert_eq!(
                    result.outputs[&PortRef { node: empty, port }],
                    Ok(Tree::default())
                );
                assert_eq!(
                    result.outputs[&PortRef { node: mixed, port }],
                    Ok(projection(axis))
                );
            }
            assert_eq!(
                result.outputs[&PortRef::primary(stats)],
                Ok(Tree::default())
            );
        }
    }

    #[test]
    fn legacy_point_component_preserves_zero_branch_source_when_axis_is_given() {
        let mut graph = Graph::default();
        let points = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let axes = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let xyz = graph.add(NodeKind::PointComponent, [0.; 2]).unwrap();
        graph.bake_node(points, &Tree::default()).unwrap();
        graph
            .bake_node(
                axes,
                &Tree {
                    branches: [
                        (vec![4], vec![Value::Number(0.)]),
                        (vec![6, 1], vec![Value::Number(2.)]),
                    ]
                    .into(),
                },
            )
            .unwrap();
        graph.connect(points, xyz, "point").unwrap();
        graph.connect(axes, xyz, "axis").unwrap();
        let bytes = serde_json::to_vec(&Project::new("zero branches versus axes", graph)).unwrap();
        let graph = decode_project(&bytes).unwrap().graph;
        let result = Evaluator::default().evaluate(&graph, &|| false);
        assert_eq!(result.outputs[&xyz], Ok(Tree::default()));
    }

    #[test]
    fn disabling_and_reenabling_saved_point_preserves_empty_axis_topology() {
        use nodes::persistence::{load, save};

        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let source = graph.node_mut(point).unwrap();
        source
            .params
            .extend([("x".into(), 2.), ("y".into(), 7.), ("z".into(), 19.)]);
        let axes = [0., 1., 2.].map(|axis| {
            let id = graph.add(NodeKind::PointComponent, [40., 50.]).unwrap();
            graph
                .node_mut(id)
                .unwrap()
                .params
                .insert("axis".into(), axis);
            graph.connect(point, id, "point").unwrap();
            id
        });
        let mut project = Project::new("Visible XYZ and dormant Point", graph);
        let dir = std::env::temp_dir().join(format!(
            "nodes-dormant-axis-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("axes.morph");
        let mut evaluator = Evaluator::default();
        for disabled in [false, true, false] {
            project.graph.node_mut(point).unwrap().off = disabled;
            save(&path, &project).unwrap();
            let reopened = load(&path).unwrap();
            assert_eq!(reopened, project);
            let results = evaluator.evaluate(&reopened.graph, &|| false);
            for (axis, want) in axes.into_iter().zip([2., 7., 19.]) {
                let axis_tree = results.outputs[&axis].as_ref().unwrap();
                if disabled {
                    assert_eq!(axis_tree, &Tree::default());
                } else {
                    assert_eq!(axis_tree.branches[&vec![0]], [Value::Number(want)]);
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

// Multi-output baked-input port regressions (PR 470)
mod port_graph_bake_compat_regressions {
    use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
    use nodes::multi_port::{PortEvaluator, PortProject, PortRef, Wire, X_PORT};
    use nodes::persistence::Project;

    fn make() -> (PortProject, PortRef, PortRef, NodeId, NodeId) {
        let mut graph = Graph::default();
        let number = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let fixed = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let live = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        graph
            .bake_node(point, &Tree::single(Value::Point([3., 7., 11.])))
            .unwrap();
        graph.connect(number, fixed, "a").unwrap();
        graph
            .bake_node(fixed, &Tree::single(Value::Number(77.)))
            .unwrap();
        assert!(
            graph
                .connect(number, fixed, "a")
                .unwrap_err()
                .contains("固定")
        );
        (
            PortProject::from_legacy(Project::new("frozen ports", graph)).unwrap(),
            PortRef::primary(number),
            PortRef {
                node: point,
                port: X_PORT,
            },
            fixed,
            live,
        )
    }

    #[test]
    fn frozen_input_rewire_is_atomic_but_frozen_point_output_can_feed_a_live_node() {
        let (document, primary, x, frozen, live) = make();
        let mut doc = PortProject::decode(&document.encode().unwrap()).unwrap();
        assert_eq!(
            doc.to_legacy().unwrap().graph.node(frozen).unwrap().baked,
            document.project.graph.node(frozen).unwrap().baked
        );
        doc.connect(x, live, "a").unwrap();
        let before = doc.clone();
        for source in [primary, x] {
            let result = doc.connect(source, frozen, "a");
            assert!(
                result.as_ref().is_err_and(|error| error.contains("baked")),
                "got {result:?}"
            );
            assert_eq!(doc, before);
        }
        let doc = PortProject::decode(&doc.encode().unwrap()).unwrap();
        let eval = PortEvaluator::default()
            .evaluate(&doc, &[x], &|| false)
            .unwrap();
        for (port, expected) in [
            (x, 3.),
            (PortRef::primary(frozen), 77.),
            (PortRef::primary(live), 13.),
        ] {
            assert_eq!(
                eval.outputs[&port],
                Ok(Tree::single(Value::Number(expected)))
            );
        }
    }

    #[test]
    fn previously_saved_frozen_wires_roundtrip_without_blocking_other_work() {
        let (base, primary, x, frozen, live) = make();
        // Older .morph inputs are still retained by legacy migration, even if
        // someone previously constructed a wire on an already baked node.
        let mut v1 = base.to_legacy().unwrap();
        v1.graph
            .node_mut(frozen)
            .unwrap()
            .inputs
            .insert("a".into(), primary.node);
        let v1_bytes = serde_json::to_vec(&v1).unwrap();
        let v1_migrated = PortProject::decode(&v1_bytes).unwrap();
        assert_eq!(v1_migrated.to_legacy().unwrap(), v1);

        for mut previous in [v1_migrated, {
            let mut v2 = base;
            v2.wires.push(Wire {
                from: x,
                to: frozen,
                input: "a".into(),
            });
            v2
        }] {
            // These are the old endpoint schema bytes, with no new flags or rewrite.
            let bytes = serde_json::to_vec(&previous).unwrap();
            let mut saved = PortProject::decode(&bytes).unwrap();
            assert_eq!(saved, previous);
            previous.connect(x, live, "a").unwrap();
            saved.connect(x, live, "a").unwrap();
            let saved = PortProject::decode(&saved.encode().unwrap()).unwrap();
            assert_eq!(saved, previous);
            let result = PortEvaluator::default()
                .evaluate(&saved, &[x], &|| false)
                .unwrap();
            assert_eq!(
                result.outputs[&PortRef::primary(frozen)],
                Ok(Tree::single(Value::Number(77.)))
            );
            assert_eq!(
                result.outputs[&PortRef::primary(live)],
                Ok(Tree::single(Value::Number(13.)))
            );
            assert_eq!(
                saved.wires.iter().filter(|wire| wire.to == frozen).count(),
                1
            );
        }
    }
}

#[test]
fn project_without_controls_loads_and_keeps_the_old_graph() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let project = Project::new("操作盤なし", graph);
    let mut json = serde_json::to_value(&project).unwrap();
    json.as_object_mut().unwrap().remove("controls");
    let loaded = decode_project(&serde_json::to_vec(&json).unwrap()).unwrap();
    assert!(loaded.controls.is_empty());
    assert_eq!(loaded.graph, project.graph);
    assert_eq!(loaded, project);
    assert!(loaded.graph.node(number).is_some());
}

#[test]
fn control_marks_roundtrip_in_order_with_stale_and_duplicate_ids() {
    let temp = TempDir::new();
    let path = temp.file("操作盤.morph");
    let mut project = Project::new("操作盤", Graph::default());
    let first = project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let second = project.graph.add(NodeKind::Number, [0., 120.]).unwrap();
    let add = project.graph.add(NodeKind::Add, [220., 0.]).unwrap();
    project.controls = vec![second, 999_999, add, first, second];
    persistence::save(&path, &project).unwrap();
    let loaded = persistence::load(&path).unwrap();
    assert_eq!(loaded.controls, project.controls);
    assert_eq!(loaded.graph, project.graph);
    assert!(loaded.controls.contains(&999_999));
    assert!(loaded.controls.contains(&add));
}

#[test]
fn control_helpers_keep_order_stable_and_deduplicated() {
    let mut project = Project::new("並び", Graph::default());
    let first = project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let second = project.graph.add(NodeKind::Number, [0., 60.]).unwrap();
    let third = project.graph.add(NodeKind::Number, [0., 120.]).unwrap();

    project.toggle_control(first);
    project.toggle_control(second);
    project.toggle_control(third);
    assert_eq!(project.controls, vec![first, second, third]);
    assert!(project.is_control(second));

    project.toggle_control(second);
    assert_eq!(project.controls, vec![first, third]);
    project.toggle_control(second);
    assert_eq!(project.controls, vec![first, third, second]);

    assert!(project.move_control(second, -1));
    assert_eq!(project.controls, vec![first, second, third]);
    assert!(!project.move_control(first, -1));
    assert!(project.move_control(first, 2));
    assert_eq!(project.controls, vec![second, third, first]);

    project.controls = vec![first, second, first, third, second];
    assert!(project.remove_control(second));
    assert_eq!(project.controls, vec![first, third]);
    assert!(!project.remove_control(second));
}

#[test]
fn control_list_length_is_bounded_without_requiring_live_nodes() {
    let mut project = Project::new("上限", Graph::default());
    project.controls = (0..=MAX_CONTROLS).map(|id| id as NodeId).collect();
    assert_eq!(
        project.validate().unwrap_err(),
        format!("操作盤の登録は {MAX_CONTROLS} 件までです。")
    );
    project.controls.pop();
    assert!(project.validate().is_ok());
}

#[test]
fn old_plane_part_selectors_load_and_keep_their_point_outputs() {
    // Legacy v1 documents store three numeric point coordinates and a part
    // selector. The typed frame adapter must not reinterpret these as new ports.
    let old = r##"{
  "schema_version": 1,
  "name": "Legacy plane parts",
  "graph": {
    "nodes": [
      {"id": 0, "kind": "point", "name": "Origin", "position": [0.0, 0.0],
       "params": {"x": 4.0, "y": -2.0, "z": 6.0}, "inputs": {}, "preview": false},
      {"id": 1, "kind": "point", "name": "Normal", "position": [0.0, 100.0],
       "params": {"x": 0.0, "y": 0.0, "z": 2.0}, "inputs": {}, "preview": false},
      {"id": 2, "kind": "plane_from_normal", "name": "Origin part", "position": [200.0, 0.0],
       "params": {"part": 0.0}, "inputs": {"origin": 0, "normal": 1}, "preview": false},
      {"id": 3, "kind": "plane_from_normal", "name": "X part", "position": [200.0, 100.0],
       "params": {"part": 1.0}, "inputs": {"origin": 0, "normal": 1}, "preview": false},
      {"id": 4, "kind": "plane_from_normal", "name": "Y part", "position": [200.0, 200.0],
       "params": {"part": 2.0}, "inputs": {"origin": 0, "normal": 1}, "preview": false},
      {"id": 5, "kind": "plane_from_normal", "name": "Z part", "position": [200.0, 300.0],
       "params": {"part": 3.0}, "inputs": {"origin": 0, "normal": 1}, "preview": false}
    ],
    "next_id": 6
  },
  "pan": [0.0, 0.0],
  "zoom": 1.0
}"##;
    let project = decode_project(old.as_bytes()).unwrap();
    let temp = TempDir::new();
    let path = temp.file("legacy-plane.morph");
    persistence::save(&path, &project).unwrap();
    let reopened = persistence::load(&path).unwrap();
    assert_eq!(reopened, project);
    let expected = [[4., -2., 6.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    for graph in [&project.graph, &reopened.graph] {
        for (id, point) in (2..6).zip(expected) {
            let tree = evaluate_one(graph, id).unwrap();
            let items: Vec<_> = tree.branches.values().flatten().cloned().collect();
            assert_eq!(items, vec![Value::Point(point)]);
        }
    }
}

mod read_boundary_regressions {
    use super::*;

    // Literal v1 fixture: optional fields intentionally omitted. Do not use
    // the current serializer as the compatibility oracle.
    const LEGACY: &str = r#"{"schema_version":1,"name":"旧作","graph":{"nodes":[{"id":0,"kind":"number","name":"数値","position":[0,0],"params":{"value":-0.0},"inputs":{},"preview":false}],"next_id":1}}"#;

    #[test]
    fn legacy_read_boundary_keeps_defaults_and_parameter_bits() {
        let project = decode_project(LEGACY.as_bytes()).unwrap();
        assert_eq!(project.name, "旧作");
        assert_eq!(project.pan, [0., 0.]);
        assert_eq!(project.zoom, 1.);
        assert!(project.controls.is_empty());
        assert_eq!(
            project.graph.nodes[0].params["value"].to_bits(),
            (-0.0_f64).to_bits()
        );
    }

    #[test]
    fn malformed_project_boundaries_are_errors() {
        let invalid = [
            LEGACY.replace("\"schema_version\":1,", ""),
            LEGACY.replace("\"schema_version\":1", "\"schema_version\":4294967295"),
            LEGACY.replace("\"schema_version\":1", "\"schema_version\":4294967296"),
            LEGACY.replace("\"next_id\":1", "\"next_id\":-1"),
            LEGACY.replace("\"id\":0", "\"id\":18446744073709551616"),
            LEGACY.replace("[0,0]", "[0,0,0]"),
            LEGACY.replace("[0,0]", "[0]"),
            LEGACY.replace("\"value\":-0.0", "\"value\":1e999"),
            LEGACY.replace("\"value\":-0.0", "\"value\":0,\"value\":1"),
            LEGACY.replace("\"preview\":false", "\"preview\":null"),
            LEGACY.replace("\"kind\":\"number\"", "\"kind\":\"unknown_kind\""),
            format!("{LEGACY} trailing"),
        ];
        for (index, text) in invalid.iter().enumerate() {
            assert!(decode_project(text.as_bytes()).is_err(), "case {index}");
        }
        assert!(
            decode_project(
                LEGACY
                    .replace("\"schema_version\":1", "\"schema_version\":42")
                    .as_bytes()
            )
            .unwrap_err()
            .contains("v42")
        );
        assert!(decode_project(&[0xff, 0xfe]).is_err());
        assert!(decode_project(&vec![b' '; MAX_PROJECT_BYTES + 1]).is_err());
        let mut at_limit = LEGACY.as_bytes().to_vec();
        at_limit.resize(MAX_PROJECT_BYTES, b' ');
        assert!(decode_project(&at_limit).is_ok());
        at_limit.push(b' ');
        assert!(decode_project(&at_limit).is_err());
    }

    // A second literal seed exercises the nested fixed-value reader as well.
    const FIXED: &str = r#"{"schema_version":1,"name":"fixed","graph":{"nodes":[{"id":0,"kind":"number","name":"number","position":[0,0],"params":{"value":1.0},"inputs":{},"preview":false,"baked":{"data":{"branches":[{"path":[0],"items":[{"type":"number","value":2.0}]}]}}}],"next_id":1}}"#;

    #[test]
    fn corrupt_fixed_values_are_rejected_without_rewriting_source() {
        let temp = TempDir::new();
        let path = temp.file("corrupt.morph");
        assert!(decode_project(FIXED.as_bytes()).is_ok());
        let invalid = [
            FIXED.replace("\"value\":2.0", "\"value\":null"),
            FIXED.replace("\"value\":2.0", "\"unexpected\":2.0"),
            FIXED.replace("[0]", "[-1]"),
            FIXED.replace("[0]", "[4294967296]"),
            FIXED.replace(
                "{\"type\":\"number\",\"value\":2.0}",
                "{\"type\":\"mesh\",\"vertices\":[[0,0,0]],\"triangles\":[[0,1,4294967295]]}",
            ),
        ];
        for (index, text) in invalid.iter().enumerate() {
            fs::write(&path, text).unwrap();
            assert!(persistence::load(&path).is_err(), "case {index}");
            assert_eq!(fs::read(&path).unwrap(), text.as_bytes());
        }
    }

    // Reproducible byte mutation fuzz smoke test, with no additional runtime or
    // Cargo dependency. Any panic fails the normal all-targets CI gate.
    #[test]
    fn deterministic_project_read_mutation_fuzz() {
        for fixture in [LEGACY, FIXED] {
            fuzz_seed(fixture.as_bytes());
        }
    }

    fn fuzz_seed(seed: &[u8]) {
        for end in 0..seed.len() {
            assert!(decode_project(&seed[..end]).is_err(), "prefix {end}");
        }

        let mut state = 0x4e4f_4445_u32;
        for case in 0..2048 {
            let mut bytes = seed.to_vec();
            for _ in 0..=case % 4 {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let index = state as usize % bytes.len();
                match state % 3 {
                    0 => bytes[index] = (state >> 8) as u8,
                    1 => {
                        bytes.remove(index);
                    }
                    _ => bytes.insert(index, (state >> 8) as u8),
                }
            }
            if let Ok(project) = decode_project(&bytes) {
                project.validate().unwrap();
                let encoded = serde_json::to_vec(&project).unwrap();
                assert_eq!(decode_project(&encoded).unwrap(), project, "case {case}");
            }
        }
    }
}
