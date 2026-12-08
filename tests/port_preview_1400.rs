use nodes::model::{Graph, Mesh, NodeKind, Tree, Value};
use nodes::multi_port::preview::{PickToken, PortPreview, PortStyle};
use nodes::multi_port::session::PortSession;
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluation, PortEvaluator, PortProject, PortRef, X_PORT,
};
use nodes::persistence::Project;
use std::collections::BTreeMap;
use std::sync::Arc;

fn mesh(x: f64) -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices: vec![[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.]],
        triangles: vec![[0, 1, 2]],
    }))
}

fn fixture() -> (PortPreview, PortRef, PortRef, PortRef, u64) {
    let mut graph = Graph::default();
    let list = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    let mask = graph.add(NodeKind::Number, [0., 100.]).unwrap();
    let dispatch = graph.add(NodeKind::SetDispatch, [200., 0.]).unwrap();
    let point = graph.add(NodeKind::Point, [0., 200.]).unwrap();
    let sink = graph.add(NodeKind::Reroute, [400., 0.]).unwrap();
    graph.node_mut(dispatch).unwrap().preview = true;
    graph.node_mut(point).unwrap().preview = true;
    graph
        .bake_node(
            list,
            &Tree {
                branches: BTreeMap::from([
                    (vec![2, 3], vec![mesh(10.), mesh(80.)]),
                    (vec![5], vec![]),
                ]),
            },
        )
        .unwrap();
    graph
        .bake_node(
            mask,
            &Tree {
                branches: BTreeMap::from([(
                    vec![0],
                    vec![Value::Number(1.), Value::Number(0.)],
                )]),
            },
        )
        .unwrap();
    let mut doc = PortProject::from_legacy(Project::new("fixture", graph)).unwrap();
    doc.connect(PortRef::primary(list), dispatch, "list")
        .unwrap();
    doc.connect(PortRef::primary(mask), dispatch, "pattern")
        .unwrap();
    let a = PortRef {
        node: dispatch,
        port: DISPATCH_A_PORT,
    };
    let b = PortRef {
        node: dispatch,
        port: DISPATCH_B_PORT,
    };
    let x = PortRef {
        node: point,
        port: X_PORT,
    };
    doc.connect(a, sink, "value").unwrap();
    let session = PortSession::open_tagged(&doc.encode().unwrap()).unwrap();
    (PortPreview::new(session), a, b, x, sink)
}

fn evaluate(view: &mut PortPreview, ports: &[PortRef]) {
    let ticket = view.begin(ports).unwrap();
    let result = PortEvaluator::default()
        .evaluate(view.session().document(), &ticket.ports(), &|| false)
        .unwrap();
    view.publish(ticket, result).unwrap();
}

fn pick(view: &PortPreview, endpoint: PortRef) -> PickToken {
    view.rows()
        .into_iter()
        .find(|row| row.token.endpoint() == endpoint)
        .unwrap()
        .token
}

fn select(view: &mut PortPreview, endpoint: PortRef) -> PickToken {
    let token = pick(view, endpoint);
    view.select(&token, true).unwrap();
    token
}

fn first_x(value: &Value) -> f64 {
    let Value::Mesh(mesh) = value else {
        panic!("expected mesh")
    };
    mesh.vertices[0][0]
}

#[test]
fn dispatch_ports_are_independent_even_when_one_has_no_wire() {
    let (mut view, a, b, x, _) = fixture();
    assert!(view.begin(&[PortRef::primary(a.node)]).is_err());
    evaluate(&mut view, &[b, x, a, b]);
    let rows = view.rows();
    assert_eq!(
        rows.iter().map(|r| r.token.endpoint()).collect::<Vec<_>>(),
        vec![a, b]
    );
    assert!(rows[0].tree.branches[&vec![5]].is_empty());
    assert!(rows[1].tree.branches[&vec![5]].is_empty());
    let color = [11, 22, 33, 255];
    view.set_style(
        b,
        PortStyle {
            visible: None,
            color: Some(color),
        },
    )
    .unwrap();
    let selected = select(&mut view, b);
    let target = view.bake_target(&selected, &[2, 3], 0).unwrap();
    assert_eq!(target.endpoint, b);
    assert_eq!(target.path, vec![2, 3]);
    assert_eq!(target.index, 0);
    assert_eq!(target.color, Some(color));
    assert_eq!(first_x(target.value), 80.);
    assert!(view.bake_target(&pick(&view, a), &[2, 3], 0).is_err());
    assert!(!view.rows().iter().any(|r| r.token.endpoint() == x));
    assert!(view.bake_target(&selected, &[2, 3], 1).is_err());
    let (meshes, skipped) = nodes::stl_export::gather_meshes(&view.export_trees().unwrap()).unwrap();
    assert_eq!(skipped, 0);
    assert_eq!(meshes.len(), 1);
    assert_eq!(meshes[0].vertices[0][0], 80.);
}

#[test]
fn wire_change_keeps_style_but_invalidates_old_pick_and_worker() {
    let (mut view, a, b, _, sink) = fixture();
    evaluate(&mut view, &[a, b]);
    let old = view.rows()[0].token.clone();
    view.set_style(
        b,
        PortStyle {
            visible: Some(false),
            color: Some([9, 8, 7, 255]),
        },
    )
    .unwrap();
    let ticket = view.begin(&[a, b]).unwrap();
    let result = PortEvaluator::default()
        .evaluate(view.session().document(), &ticket.ports(), &|| false)
        .unwrap();
    assert!(view.replace_wire(Some(a), Some(b), sink, "value").unwrap());
    assert!(view.publish(ticket, result).is_err());
    assert!(view.select(&old, true).is_err());
    assert!(view.export_trees().is_err());
    evaluate(&mut view, &[b, a]);
    assert_eq!(view.rows().len(), 1);
    assert_eq!(view.rows()[0].token.endpoint(), a);
    assert_eq!(view.style(b).color, Some([9, 8, 7, 255]));
    assert!(view.undo().unwrap());
    assert!(view.redo().unwrap());
    assert!(view.export_trees().is_err());
}

#[test]
fn pinned_output_is_display_only_and_reopen_revokes_every_token() {
    let (mut view, a, b, _, _) = fixture();
    evaluate(&mut view, &[a, b]);
    let old = view.rows()[1].token.clone();
    view.pin(&old).unwrap();
    let request = view.begin(&[a, b]).unwrap();
    let mut result = PortEvaluation::default();
    result.outputs.insert(a, Ok(Tree::single(mesh(20.))));
    result.outputs.insert(b, Ok(Tree::single(mesh(90.))));
    view.publish(request, result).unwrap();
    let rows = view.rows();
    assert_eq!(first_x(&rows[1].tree.branches[&vec![2, 3]][0]), 80.);
    assert!(rows[1].pinned);
    assert!(view.select(&old, true).is_err());
    let pinned = select(&mut view, b);
    assert!(view.bake_target(&pinned, &[2, 3], 0).is_err());
    assert!(view.export_trees().is_err());
    view.unpin(b).unwrap();
    let current = select(&mut view, b);
    assert!(view.bake_target(&old, &[0], 0).is_err());
    assert!(view.bake_target(&pinned, &[0], 0).is_err());
    assert!(view.pin(&old).is_err());
    assert_eq!(
        first_x(view.bake_target(&current, &[0], 0).unwrap().value),
        90.
    );
    let token = view.rows()[1].token.clone();
    let bytes = view.session().encoded().to_vec();
    view.reopen(&bytes).unwrap();
    assert!(view.rows().is_empty());
    assert!(view.select(&token, true).is_err());
    assert_eq!(view.session().encoded(), bytes);
}

#[test]
fn stale_cancelled_and_mixed_outputs_never_fall_back_to_primary() {
    let (mut view, a, b, _, _) = fixture();
    let old = view.begin(&[a, b]).unwrap();
    let current = view.begin(&[b]).unwrap();
    assert!(view.publish(old, PortEvaluation::default()).is_err());
    let mut mixed = PortEvaluation::default();
    mixed.outputs.insert(a, Ok(Tree::single(mesh(10.))));
    mixed.outputs.insert(
        b,
        Ok(Tree {
            branches: BTreeMap::from([(vec![7], vec![mesh(80.), Value::Number(2.)])]),
        }),
    );
    view.publish(current, mixed).unwrap();
    assert_eq!(view.rows().len(), 1);
    let selected = select(&mut view, b);
    assert!(view.bake_target(&selected, &[7], 1).is_err());
    assert!(view.export_trees().is_err());
    assert!(view.bake_target(&selected, &[7], 0).is_ok());
    let request = view.begin(&[b]).unwrap();
    assert!(
        view.publish(
            request,
            PortEvaluation {
                cancelled: true,
                ..PortEvaluation::default()
            }
        )
        .is_err()
    );
    assert!(view.rows().is_empty());
}

#[test]
fn parent_visibility_is_a_gate_and_noop_wire_keeps_the_current_frame() {
    let (mut view, a, b, _, sink) = fixture();
    evaluate(&mut view, &[a, b]);
    let selected = select(&mut view, a);
    assert!(!view.replace_wire(Some(a), Some(a), sink, "value").unwrap());
    assert!(view.bake_target(&selected, &[2, 3], 0).is_ok());
    let mut hidden = PortProject::decode(view.session().encoded()).unwrap();
    hidden.project.graph.node_mut(a.node).unwrap().preview = false;
    view.reopen(&hidden.encode().unwrap()).unwrap();
    view.set_style(
        a,
        PortStyle {
            visible: Some(true),
            color: Some([1, 2, 3, 255]),
        },
    )
    .unwrap();
    evaluate(&mut view, &[a, b]);
    assert!(view.rows().is_empty());
    assert!(view.select(&selected, true).is_err());
    assert!(view.export_trees().is_err());
}
