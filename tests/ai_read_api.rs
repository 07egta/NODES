use nodes::ai_read::*;
use nodes::engine::Evaluation;
use nodes::model::{DataType, Graph, Mesh, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::Project;
use serde_json::{Value as Json, json};
use std::sync::Arc;
use std::time::Instant;

fn revision(sequence: u64) -> Revision {
    Revision {
        session: "test-document".to_owned(),
        sequence,
    }
}

fn request(sequence: u64) -> PageRequest {
    PageRequest::first(revision(sequence))
}

fn address(id: u64, item: usize) -> ItemAddress {
    ItemAddress {
        endpoint: Endpoint::primary(id),
        path: vec![0],
        item,
    }
}

fn graph_of_numbers(count: usize) -> Graph {
    let mut graph = Graph::default();
    for _ in 0..count {
        graph.add(NodeKind::Number, [0.0; 2]).unwrap();
    }
    graph
}

#[test]
fn pages_are_bounded_sorted_and_revision_scoped() {
    let mut graph = graph_of_numbers(100);
    graph.nodes.reverse();
    graph.nodes[0].name = "長い名前".repeat(150);
    let eval = Evaluation::default();
    let mut selection = Selection::default();
    selection.nodes.insert(9);
    let snapshot = Snapshot::legacy(revision(1), &graph, &eval, selection).unwrap();
    let mut req = request(1);
    req.limit = 17;
    req.max_bytes = 1024;
    let mut ids = Vec::new();
    loop {
        let page = snapshot.nodes(&req, &NodeFilter::default()).unwrap();
        assert!(serde_json::to_vec(&page).unwrap().len() <= req.max_bytes);
        assert!(page.items.len() <= req.limit);
        ids.extend(page.items.iter().map(|node| node.id));
        assert_eq!(page.truncated, page.next_offset.is_some());
        match page.next_offset {
            Some(offset) => {
                assert!(offset > req.offset);
                req.offset = offset;
            }
            None => break,
        }
    }
    assert_eq!(ids, (0..100).collect::<Vec<_>>());
    let selected = snapshot
        .nodes(
            &request(1),
            &NodeFilter {
                selected: Some(true),
                ..NodeFilter::default()
            },
        )
        .unwrap();
    assert_eq!(selected.items[0].id, 9);
    let matched = snapshot
        .nodes(
            &request(1),
            &NodeFilter {
                query: Some("長い名前".to_owned()),
                ..NodeFilter::default()
            },
        )
        .unwrap();
    assert_eq!(matched.items.len(), 1);
    assert!(matched.items[0].name.truncated);
    assert_eq!(
        snapshot
            .nodes(&request(0), &NodeFilter::default())
            .unwrap_err(),
        ReadError::StaleRevision
    );
    assert_eq!(
        snapshot
            .connections(&request(0), Some(u64::MAX))
            .unwrap_err(),
        ReadError::StaleRevision
    );
    req.offset = 101;
    assert_eq!(
        snapshot.nodes(&req, &NodeFilter::default()).unwrap_err(),
        ReadError::InvalidOffset
    );
    req.offset = 0;
    req.limit = 0;
    assert_eq!(
        snapshot.nodes(&req, &NodeFilter::default()).unwrap_err(),
        ReadError::InvalidPage
    );
}

#[test]
fn filtered_offsets_count_matches_and_preserve_original_ids() {
    let graph = graph_of_numbers(10);
    let mut eval = Evaluation::default();
    let mut selection = Selection::default();
    selection.nodes.extend([1, 3, 6, 9]);
    eval.outputs.insert(1, Ok(Tree::single(Value::Number(1.0))));
    eval.outputs.insert(3, Ok(Tree::single(Value::Number(3.0))));
    eval.outputs.insert(6, Err("failed".into()));
    eval.outputs.insert(9, Ok(Tree::single(Value::Number(9.0))));
    let snapshot = Snapshot::legacy(revision(1), &graph, &eval, selection).unwrap();
    let filter = NodeFilter {
        selected: Some(true),
        status: Some(Status::Available),
        ..NodeFilter::default()
    };
    let mut req = request(1);
    req.limit = 2;
    let first = snapshot.nodes(&req, &filter).unwrap();
    assert_eq!(
        first.items.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![1, 3]
    );
    assert_eq!(first.next_offset, Some(2));
    req.offset = first.next_offset.unwrap();
    let last = snapshot.nodes(&req, &filter).unwrap();
    assert_eq!(last.items[0].id, 9);
    assert_eq!(last.items.len(), 1);
    assert_eq!(last.next_offset, None);
    req.offset = 3;
    let empty = snapshot.nodes(&req, &filter).unwrap();
    assert!(empty.items.is_empty());
    assert!(!empty.truncated);
    req.offset = 4;
    assert_eq!(
        snapshot.nodes(&req, &filter).unwrap_err(),
        ReadError::InvalidOffset
    );
}

#[test]
fn large_node_ids_are_decimal_strings() {
    let mut graph = Graph {
        next_id: 9_007_199_254_740_993,
        ..Graph::default()
    };
    let id = graph.add(NodeKind::Number, [0.0; 2]).unwrap();
    let eval = Evaluation::default();
    let snapshot =
        Snapshot::legacy(revision(u64::MAX), &graph, &eval, Selection::default()).unwrap();
    let row = snapshot.node_detail(snapshot.revision(), id).unwrap();
    let serialized = serde_json::to_value(&row).unwrap();
    assert_eq!(serialized["summary"]["id"], id.to_string());
    let serialized = serde_json::to_value(snapshot.revision()).unwrap();
    assert_eq!(serialized["sequence"], u64::MAX.to_string());
    assert!(serde_json::from_value::<Endpoint>(json!({"node":id,"port":0})).is_err());
    assert!(serde_json::from_value::<Endpoint>(json!({"node":"01","port":0})).is_err());
}

#[test]
fn branches_keep_empty_and_missing_distinct_and_errors_are_paged() {
    let graph = graph_of_numbers(3);
    let mut eval = Evaluation::default();
    let mut tree = Tree::default();
    tree.branches.insert(vec![0], Vec::new());
    tree.branches.insert(vec![1], vec![Value::Number(42.0)]);
    eval.outputs.insert(0, Ok(tree));
    eval.outputs.insert(1, Err("失敗".repeat(300)));
    eval.cancelled = true;
    let report = nodes::diagnostics::diagnose(&graph, &eval);
    let snapshot = Snapshot::legacy(revision(1), &graph, &eval, Selection::default())
        .unwrap()
        .with_diagnostics(&report);
    let branches = snapshot
        .branches(&request(1), Endpoint::primary(0))
        .unwrap();
    assert_eq!(branches.items[0].item_count, 0);
    assert_eq!(branches.items[1].item_count, 1);
    assert!(
        snapshot
            .items(&request(1), Endpoint::primary(0), &[0], None)
            .unwrap()
            .items
            .is_empty()
    );
    assert_eq!(
        snapshot
            .items(&request(1), Endpoint::primary(0), &[2], None)
            .unwrap_err(),
        ReadError::MissingBranch
    );
    assert_eq!(
        snapshot
            .branches(&request(1), Endpoint::primary(1))
            .unwrap_err(),
        ReadError::FailedOutput
    );
    assert_eq!(
        snapshot
            .branches(&request(1), Endpoint::primary(2))
            .unwrap_err(),
        ReadError::MissingOutput
    );
    let errors = snapshot.errors(&request(1), None).unwrap();
    assert_eq!(errors.items.len(), 1);
    assert!(errors.items[0].message.truncated);
    assert!(errors.items[0].message.text.len() <= 512);
    assert!(snapshot.overview().evaluation_cancelled);
}

#[test]
fn real_multiple_outputs_and_port_identity() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Point, [0.0; 2]).unwrap();
    graph.node_mut(id).unwrap().params.insert("x".into(), 3.0);
    graph.node_mut(id).unwrap().params.insert("y".into(), 5.0);
    graph.node_mut(id).unwrap().params.insert("z".into(), 7.0);
    let project = PortProject::from_legacy(Project::new("ports", graph)).unwrap();
    let endpoints = [
        PortRef::primary(id),
        PortRef {
            node: id,
            port: X_PORT,
        },
        PortRef {
            node: id,
            port: Y_PORT,
        },
        PortRef {
            node: id,
            port: Z_PORT,
        },
    ];
    let eval = PortEvaluator::default()
        .evaluate_safe(&project, &endpoints, &|| false)
        .unwrap();
    let snapshot = Snapshot::ports(revision(1), &project, &eval, Selection::default()).unwrap();
    assert_eq!(snapshot.outputs(&request(1), id).unwrap().items.len(), 4);
    for (port, expected) in [(X_PORT, 3.0), (Y_PORT, 5.0), (Z_PORT, 7.0)] {
        let endpoint = Endpoint { node: id, port };
        let branches = snapshot.branches(&request(1), endpoint).unwrap();
        let path = &branches.items[0].path;
        let items = snapshot
            .items(&request(1), endpoint, path, Some(DataType::Number))
            .unwrap();
        assert_eq!(items.items.len(), 1);
        let shape = snapshot
            .shape(&items.items[0].reference, false, &|| false)
            .unwrap();
        assert_eq!(shape.number, Some(expected));
        assert_eq!(shape.reference.address.endpoint, endpoint);
    }
}

#[test]
fn exact_box_and_open_mesh_measurements_and_selection() {
    let graph = graph_of_numbers(2);
    let mut eval = Evaluation::default();
    let solid = nodes::surface_kernel::ClosedSolid::centered_box(2.0, 3.0, 4.0).unwrap();
    eval.outputs
        .insert(0, Ok(Tree::single(Value::Solid(Arc::new(solid)))));
    let mesh = Mesh {
        vertices: vec![[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [0.0, 4.0, 0.0]],
        triangles: vec![[0, 1, 2]],
    };
    eval.outputs
        .insert(1, Ok(Tree::single(Value::Mesh(Arc::new(mesh)))));
    let mut selection = Selection::default();
    selection.items.insert(address(0, 0));
    let snapshot = Snapshot::legacy(revision(2), &graph, &eval, selection).unwrap();
    let selected = snapshot.selected_items(&request(2)).unwrap();
    assert_eq!(selected.items.len(), 1);
    let reference = &selected.items[0].reference;
    let light = snapshot.shape(reference, false, &|| false).unwrap();
    assert_eq!(light.volume.quality, Quality::Unknown);
    let shape = snapshot.shape(reference, true, &|| false).unwrap();
    assert_eq!(
        shape.bounds.value,
        Some([[-1.0, -1.5, 0.0], [1.0, 1.5, 4.0]])
    );
    assert_eq!(shape.area.value, Some(52.0));
    assert_eq!(shape.volume.value, Some(24.0));
    assert_eq!(shape.volume.quality, Quality::Exact);
    assert_eq!(shape.centroid.value, Some([0.0, 0.0, 2.0]));
    assert_eq!(shape.topology.vertices, Some(8));
    assert_eq!(shape.topology.edges, Some(12));
    assert_eq!(shape.topology.faces, Some(6));
    let mut req = request(2);
    req.limit = 2;
    let faces = snapshot
        .topology(&req, reference, TopologyKind::Face, &|| false)
        .unwrap();
    assert_eq!(faces.items.len(), 2);
    assert_eq!(faces.next_offset, Some(2));
    let open_ref = ShapeRef {
        revision: revision(2),
        address: address(1, 0),
    };
    let shape = snapshot.shape(&open_ref, true, &|| false).unwrap();
    assert_eq!(shape.area.value, Some(6.0));
    assert_eq!(shape.volume.quality, Quality::Unknown);
    assert_eq!(shape.topology.closed, Some(false));
    let edges = snapshot
        .topology(&request(2), &open_ref, TopologyKind::Edge, &|| false)
        .unwrap();
    assert_eq!(edges.items.len(), 3);
    assert!(
        edges
            .items
            .iter()
            .all(|edge| edge.incident_face_count == Some(1))
    );
    let mut stale = reference.clone();
    stale.revision = revision(1);
    assert_eq!(
        snapshot.shape(&stale, true, &|| false).unwrap_err(),
        ReadError::StaleRevision
    );
    assert_eq!(
        snapshot.shape(reference, true, &|| true).unwrap_err(),
        ReadError::Cancelled
    );
}

#[test]
fn topology_search_preserves_indices_and_unknown_measurements() {
    let graph = graph_of_numbers(1);
    let mut evaluation = Evaluation::default();
    let mesh = Mesh {
        vertices: vec![[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [0.0, 4.0, 0.0]],
        triangles: vec![[0, 1, 2]],
    };
    evaluation
        .outputs
        .insert(0, Ok(Tree::single(Value::Mesh(Arc::new(mesh)))));
    let snapshot =
        Snapshot::legacy(revision(1), &graph, &evaluation, Selection::default()).unwrap();
    let reference = ShapeRef {
        revision: revision(1),
        address: address(0, 0),
    };
    let filter = TopologyFilter {
        min_index: Some(1),
        max_index: Some(2),
        ..TopologyFilter::default()
    };
    let mut req = request(1);
    req.limit = 1;
    let first = snapshot
        .topology_filtered(&req, &reference, TopologyKind::Edge, &filter, &|| false)
        .unwrap();
    assert_eq!(first.items[0].index, 1);
    assert_eq!(first.next_offset, Some(1));
    req.offset = first.next_offset.unwrap();
    let second = snapshot
        .topology_filtered(&req, &reference, TopologyKind::Edge, &filter, &|| false)
        .unwrap();
    assert_eq!(second.items[0].index, 2);
    assert!(!second.truncated);
    let filter = TopologyFilter {
        min_measure: Some(0.0),
        ..TopologyFilter::default()
    };
    let unknown = snapshot
        .topology_filtered(
            &request(1),
            &reference,
            TopologyKind::Edge,
            &filter,
            &|| false,
        )
        .unwrap();
    assert!(unknown.items.is_empty());
    let invalid = TopologyFilter {
        min_index: Some(2),
        max_index: Some(1),
        ..TopologyFilter::default()
    };
    assert_eq!(
        snapshot
            .topology_filtered(
                &request(1),
                &reference,
                TopologyKind::Edge,
                &invalid,
                &|| false,
            )
            .unwrap_err(),
        ReadError::InvalidQuery
    );
}

#[test]
fn vertex_queries_preserve_source_indices_and_exact_positions() {
    let graph = graph_of_numbers(2);
    let mut evaluation = Evaluation::default();
    let mesh = Mesh {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [0.0, 4.0, 0.0],
            [3.0, 0.0, 0.0],
        ],
        triangles: vec![[0, 1, 2]],
    };
    evaluation
        .outputs
        .insert(0, Ok(Tree::single(Value::Mesh(Arc::new(mesh)))));
    let body = nodes::kernel_bridge::box_solid(2.0, 3.0, 4.0, &|| false).unwrap();
    evaluation
        .outputs
        .insert(1, Ok(Tree::single(Value::Brep(Arc::new(body)))));
    let snapshot =
        Snapshot::legacy(revision(1), &graph, &evaluation, Selection::default()).unwrap();
    let reference = ShapeRef {
        revision: revision(1),
        address: address(0, 0),
    };
    let filter = TopologyFilter {
        center_bounds: Some([[3.0, 0.0, 0.0], [3.0, 0.0, 0.0]]),
        ..TopologyFilter::default()
    };
    let mut req = request(1);
    req.limit = 1;
    req.max_bytes = MIN_PAGE_BYTES;
    for (offset, index) in [(0, 1), (1, 3)] {
        req.offset = offset;
        let result = snapshot
            .topology_filtered(&req, &reference, TopologyKind::Vertex, &filter, &|| false)
            .unwrap();
        assert_eq!(result.items.len(), 1);
        let row = &result.items[0];
        assert_eq!(row.index, index);
        assert_eq!(row.vertices, vec![index]);
        assert_eq!(row.center.value, Some([3.0, 0.0, 0.0]));
        assert_eq!(row.center.quality, Quality::Exact);
        assert_eq!(row.area.quality, Quality::Unknown);
        assert_eq!(row.length.quality, Quality::Unknown);
        assert_eq!(result.next_offset, (offset == 0).then_some(1));
        assert!(serde_json::to_vec(&result).unwrap().len() <= req.max_bytes);
    }
    let reference = ShapeRef {
        revision: revision(1),
        address: address(1, 0),
    };
    let result = snapshot
        .topology(&request(1), &reference, TopologyKind::Vertex, &|| false)
        .unwrap();
    assert_eq!(result.items.len(), 8);
    for x in [-1.0, 1.0] {
        for y in [-1.5, 1.5] {
            for z in [0.0, 4.0] {
                assert_eq!(
                    result
                        .items
                        .iter()
                        .filter(|row| row.center.value == Some([x, y, z]))
                        .count(),
                    1
                );
            }
        }
    }
    assert!(
        result
            .items
            .iter()
            .enumerate()
            .all(|(i, row)| row.index == i && row.center.quality == Quality::Exact)
    );
    assert_eq!(
        snapshot
            .topology(&request(2), &reference, TopologyKind::Vertex, &|| false)
            .unwrap_err(),
        ReadError::StaleRevision
    );
}

#[test]
fn delta_includes_edits_connections_selections_errors_and_removals() {
    let mut graph = graph_of_numbers(3);
    let add = graph.add(NodeKind::Add, [0.0; 2]).unwrap();
    graph.connect(0, add, "a").unwrap();
    let mut first = Evaluation::default();
    first
        .outputs
        .insert(0, Ok(Tree::single(Value::Number(0.0))));
    first.outputs.insert(1, Err("old error".into()));
    first
        .outputs
        .insert(2, Ok(Tree::single(Value::Number(2.0))));
    let old = Snapshot::legacy(revision(1), &graph, &first, Selection::default()).unwrap();
    let mut edited = graph.clone();
    edited.disconnect(add, "a");
    edited.connect(1, add, "a").unwrap();
    edited.remove(2);
    let added = edited.add(NodeKind::Number, [0.0; 2]).unwrap();
    let mut second = first.clone();
    second.outputs.remove(&2);
    second
        .outputs
        .insert(0, Ok(Tree::single(Value::Number(-0.0))));
    second.outputs.insert(1, Err("new error".into()));
    let mut selected = Selection::default();
    selected.nodes.insert(1);
    let new = Snapshot::legacy(revision(2), &edited, &second, selected).unwrap();
    let delta = new.delta(&old, &request(2)).unwrap();
    assert_eq!(delta.items.len(), 5);
    let row = |id| delta.items.iter().find(|row| row.id == id).unwrap();
    assert!(row(0).outputs && row(0).connections);
    assert!(row(1).outputs && row(1).selection && row(1).diagnostics);
    assert_eq!(row(2).change, Change::Removed);
    assert!(row(add).connections);
    assert_eq!(row(added).change, Change::Added);
    let changed = new.errors(&request(2), Some(&old)).unwrap();
    assert_eq!(changed.items.len(), 1);
    assert_eq!(changed.items[0].message.text, "new error");
    let links = new.connections(&request(2), Some(add)).unwrap();
    assert_eq!(links.items[0].from.node, 1);
    assert_eq!(
        old.delta(&new, &request(1)).unwrap_err(),
        ReadError::StaleRevision
    );
}

#[test]
fn structural_error_visibility_invalidates_cached_node_diagnostics() {
    let graph = graph_of_numbers(2);
    let mut eval = Evaluation::default();
    eval.outputs.insert(0, Err("same failure".into()));
    eval.outputs.insert(1, Ok(Tree::single(Value::Number(1.0))));
    // Inject a structural report with no node classifications to isolate
    // visibility changes from edits, output changes, or root/blocked changes.
    let mut report = nodes::diagnostics::diagnose(&graph, &eval);
    report.graph_error = Some("structural validation failed".into());
    report.root_failures.clear();
    report.blocked_nodes.clear();
    let before = Snapshot::legacy(revision(1), &graph, &eval, Selection::default()).unwrap();
    let hidden = Snapshot::legacy(revision(2), &graph, &eval, Selection::default())
        .unwrap()
        .with_diagnostics(&report);
    let restored = Snapshot::legacy(revision(3), &graph, &eval, Selection::default()).unwrap();
    assert_eq!(before.errors(&request(1), None).unwrap().items.len(), 1);
    assert!(
        hidden
            .errors(&request(2), Some(&before))
            .unwrap()
            .items
            .is_empty()
    );
    assert!(hidden.overview().graph_error.is_some());
    assert_eq!(
        restored
            .errors(&request(3), Some(&hidden))
            .unwrap()
            .items
            .len(),
        1
    );
    for (new, old) in [(&hidden, &before), (&restored, &hidden)] {
        let delta = new
            .delta(old, &PageRequest::first(new.revision().clone()))
            .unwrap();
        assert_eq!(delta.items.len(), 1);
        let row = &delta.items[0];
        assert_eq!(row.id, 0);
        assert_eq!(row.change, Change::Changed);
        assert!(row.diagnostics);
        assert!(!row.definition && !row.outputs && !row.connections && !row.selection);
    }
}

#[test]
fn disabled_node_error_changes_invalidate_diagnostics() {
    let mut graph = graph_of_numbers(1);
    graph.node_mut(0).unwrap().off = true;
    let mut first = Evaluation::default();
    first.outputs.insert(0, Err("old error".into()));
    let mut second = first.clone();
    second.outputs.insert(0, Err("new error".into()));
    let old = Snapshot::legacy(revision(1), &graph, &first, Selection::default()).unwrap();
    let new = Snapshot::legacy(revision(2), &graph, &second, Selection::default()).unwrap();
    let delta = new.delta(&old, &request(2)).unwrap();
    assert_eq!(delta.items.len(), 1);
    assert!(delta.items[0].outputs && delta.items[0].diagnostics);
    assert_eq!(new.errors(&request(2), Some(&old)).unwrap().items.len(), 1);
}

#[test]
fn opaque_geometry_change_is_conservative_even_for_equal_preview() {
    let graph = graph_of_numbers(1);
    let mesh = Arc::new(Mesh::default());
    let mut before = Evaluation::default();
    before
        .outputs
        .insert(0, Ok(Tree::single(Value::Mesh(mesh.clone()))));
    let same = before.clone();
    let mut after = before.clone();
    after
        .outputs
        .insert(0, Ok(Tree::single(Value::Mesh(Arc::new((*mesh).clone())))));
    let a = Snapshot::legacy(revision(1), &graph, &before, Selection::default()).unwrap();
    let b = Snapshot::legacy(revision(2), &graph, &same, Selection::default()).unwrap();
    let c = Snapshot::legacy(revision(3), &graph, &after, Selection::default()).unwrap();
    assert!(b.delta(&a, &request(2)).unwrap().items.is_empty());
    assert!(c.delta(&b, &request(3)).unwrap().items[0].outputs);
}

#[test]
fn large_shape_listing_has_no_coordinate_payload() {
    let graph = graph_of_numbers(1);
    let mut eval = Evaluation::default();
    let mesh = Mesh {
        vertices: vec![[1.0, 2.0, 3.0]; 100_000],
        triangles: Vec::new(),
    };
    eval.outputs
        .insert(0, Ok(Tree::single(Value::Mesh(Arc::new(mesh)))));
    let snapshot = Snapshot::legacy(revision(1), &graph, &eval, Selection::default()).unwrap();
    let items = snapshot
        .items(&request(1), Endpoint::primary(0), &[0], None)
        .unwrap();
    let bytes = serde_json::to_vec(&items).unwrap();
    assert!(bytes.len() < 1024);
    let shape = snapshot
        .shape(&items.items[0].reference, false, &|| false)
        .unwrap();
    assert_eq!(shape.display_vertices, Some(100_000));
    assert!(serde_json::to_vec(&shape).unwrap().len() < 4096);
}

// Deliberately limited to the scalar fixture: serializes ALL node definitions and
// all evaluated branch values, as the unbounded context baseline.
fn full_scalar_context(graph: &Graph, evaluation: &Evaluation) -> Vec<u8> {
    let outputs: Vec<_> = evaluation
        .outputs
        .iter()
        .map(|(&id, output)| {
            let tree = output.as_ref().unwrap();
            let branches: Vec<_> = tree
                .branches
                .iter()
                .map(|(path, values)| {
                    let numbers: Vec<_> =
                        values.iter().map(|value| value.number().unwrap()).collect();
                    json!({"path":path,"values":numbers})
                })
                .collect();
            json!({"node":id.to_string(),"branches":branches})
        })
        .collect();
    serde_json::to_vec(&json!({"nodes":&graph.nodes,"outputs":outputs})).unwrap()
}

fn metric(bytes: usize, calls: usize, start: Instant) -> Json {
    json!({
        "bytes":bytes,
        "estimated_tokens_bytes_div_4":bytes.div_ceil(4),
        "calls":calls,
        "elapsed_ms":start.elapsed().as_secs_f64()*1000.0
    })
}

/// Reproducible measurement on the actual graph API and evaluator. No
/// wall-clock speed assertions: correctness and page budgets are asserted.
#[test]
#[ignore = "run explicitly for release measurements at 100/1000/10000 nodes"]
fn benchmark_ai_read_scaling() {
    for count in [100, 1000, 10000] {
        let graph = graph_of_numbers(count);
        let evaluation = nodes::graph_api::evaluate(&graph, &|| false).unwrap();
        let mut edited = graph.clone();
        let changed_id = (count - 1) as u64;
        edited
            .node_mut(changed_id)
            .unwrap()
            .params
            .insert("value".into(), 12.0);
        let updated = nodes::graph_api::evaluate(&edited, &|| false).unwrap();
        assert_eq!(evaluation.outputs.len(), count);
        assert_eq!(updated.outputs.len(), count);
        let t = Instant::now();
        let before =
            Snapshot::legacy(revision(1), &graph, &evaluation, Selection::default()).unwrap();
        let after = Snapshot::legacy(revision(2), &edited, &updated, Selection::default()).unwrap();
        let index_ms = t.elapsed().as_secs_f64() * 1000.0;

        let t = Instant::now();
        let full_before = full_scalar_context(&graph, &evaluation);
        let full_after = full_scalar_context(&edited, &updated);
        let baseline = metric(full_before.len() + full_after.len(), 2, t);

        let t = Instant::now();
        let first = before.nodes(&request(1), &NodeFilter::default()).unwrap();
        let delta = after.delta(&before, &request(2)).unwrap();
        assert_eq!(delta.items.len(), 1);
        assert_eq!(delta.items[0].id, changed_id);
        assert!(delta.items[0].definition && delta.items[0].outputs);
        assert!(!delta.truncated);
        let detail = after.node_detail(after.revision(), changed_id).unwrap();
        let parameters = after.parameters(&request(2), changed_id).unwrap();
        assert_eq!(parameters.items[0].value, Some(12.0));
        let items = after
            .items(&request(2), Endpoint::primary(changed_id), &[0], None)
            .unwrap();
        let shape = after
            .shape(&items.items[0].reference, false, &|| false)
            .unwrap();
        assert_eq!(shape.number, Some(12.0));
        let staged_bytes = serde_json::to_vec(&first).unwrap().len()
            + serde_json::to_vec(&delta).unwrap().len()
            + serde_json::to_vec(&detail).unwrap().len()
            + serde_json::to_vec(&parameters).unwrap().len()
            + serde_json::to_vec(&items).unwrap().len()
            + serde_json::to_vec(&shape).unwrap().len();
        let staged = metric(staged_bytes, 6, t);

        let t = Instant::now();
        let mut req = request(1);
        let mut ids = Vec::new();
        let mut bytes = 0;
        let mut calls = 0;
        loop {
            let page = before.nodes(&req, &NodeFilter::default()).unwrap();
            let len = serde_json::to_vec(&page).unwrap().len();
            assert!(len <= req.max_bytes);
            bytes += len;
            calls += 1;
            ids.extend(page.items.iter().map(|node| node.id));
            match page.next_offset {
                Some(offset) => req.offset = offset,
                None => break,
            }
        }
        let all_node_pages = metric(bytes, calls, t);
        assert_eq!(ids, (0..count as u64).collect::<Vec<_>>());
        println!(
            "{}",
            json!({
                "nodes":count,
                "snapshot_pair_index_ms":index_ms,
                "full_scalar_context_twice":baseline,
                "first_page_delta_and_changed_detail":staged,
                "all_initial_node_summary_pages":all_node_pages,
                "correct":true
            })
        );
    }
}
