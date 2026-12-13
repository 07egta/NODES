use nodes::direct_edit::{ParameterChange, Stamp, prepare_parameters, resolve_parameter_binding};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Value};
use nodes::persistence::{History, Project, decode_project, encode_normal_copy};

const STAMP: Stamp = Stamp {
    session: 7,
    revision: 12,
};
fn never() -> bool {
    false
}

#[test]
fn inverse_update_explicit_local_and_single_number_binding_uses_real_history() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let point = graph.add(NodeKind::Point, [100., 0.]).unwrap();
    graph.connect(number, point, "x").unwrap();
    let mut project = Project::new("inverse edit", graph);
    let original = project.clone();
    let mut preview = prepare_parameters(
        STAMP,
        &project.graph,
        &[
            ParameterChange {
                target: point,
                input: "x",
                value: 5.,
            },
            ParameterChange {
                target: point,
                input: "y",
                value: 7.,
            },
        ],
        &never,
    )
    .unwrap();
    assert_eq!(
        preview.destinations(),
        &[(number, "value".to_owned()), (point, "y".to_owned())]
    );
    assert_eq!(project.graph, original.graph);
    let output = preview.verify(&mut Evaluator::default(), &never).unwrap();
    assert_eq!(
        output.outputs[&point].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Point([5., 7., 0.])]
    );
    let mut history = History::default();
    assert!(preview.accept(STAMP, &mut project.graph, &never).unwrap());
    history.checkpoint_owned(original.clone());
    assert_eq!(project.graph.node(point).unwrap().inputs["x"], number);
    assert_eq!(project.graph.node(number).unwrap().params["value"], 5.);
    assert!(history.undo(&mut project));
    assert_eq!(project.graph, original.graph);
    assert!(history.redo(&mut project));
    assert_eq!(project.graph.node(number).unwrap().params["value"], 5.);

    let loaded = decode_project(&encode_normal_copy(&project).unwrap()).unwrap();
    assert_eq!(loaded.graph, project.graph);
    let output = Evaluator::default().evaluate(&loaded.graph, &never);
    assert_eq!(
        output.outputs[&point].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Point([5., 7., 0.])]
    );
}

#[test]
fn inverse_update_refuses_shared_computed_baked_stale_or_unverified_bindings() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let point = graph.add(NodeKind::Point, [100., 0.]).unwrap();
    let other = graph.add(NodeKind::Point, [200., 0.]).unwrap();
    graph.connect(number, point, "x").unwrap();
    graph.connect(number, other, "y").unwrap();
    let shared = ParameterChange {
        target: point,
        input: "x",
        value: 5.,
    };
    let local = ParameterChange {
        target: point,
        input: "z",
        value: 6.,
    };
    let before = graph.clone();
    assert!(prepare_parameters(STAMP, &graph, &[local, shared], &never).is_err());
    assert_eq!(graph, before);
    graph.disconnect(other, "y");
    let add = graph.add(NodeKind::Add, [0., 100.]).unwrap();
    graph.connect(add, point, "x").unwrap();
    assert!(prepare_parameters(STAMP, &graph, &[shared], &never).is_err());
    graph.disconnect(point, "x");
    assert!(prepare_parameters(STAMP, &graph, &[local, local], &never).is_err());
    let preview = prepare_parameters(STAMP, &graph, &[local], &never).unwrap();
    assert!(preview.accept(STAMP, &mut graph, &never).is_err());
    let mut preview = prepare_parameters(STAMP, &graph, &[local], &never).unwrap();
    preview.verify(&mut Evaluator::default(), &never).unwrap();
    graph
        .node_mut(point)
        .unwrap()
        .params
        .insert("z".into(), -0.);
    assert!(preview.accept(STAMP, &mut graph, &never).is_err());
    let mut preview = prepare_parameters(STAMP, &graph, &[local], &never).unwrap();
    assert!(preview.verify(&mut Evaluator::default(), &|| true).is_err());
    assert!(preview.accept(STAMP, &mut graph, &never).is_err());
    graph.node_mut(point).unwrap().off = true;
    assert!(prepare_parameters(STAMP, &graph, &[local], &never).is_err());
}

#[test]
fn inspect_handle_discloses_unique_binding_and_refuses_ambiguous_source() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let point = graph.add(NodeKind::Point, [100., 0.]).unwrap();
    let other = graph.add(NodeKind::Point, [200., 0.]).unwrap();
    graph.connect(number, point, "x").unwrap();
    let before = graph.clone();

    let x = resolve_parameter_binding(&graph, point, "x").unwrap();
    assert_eq!((x.target, x.input), (point, "x"));
    assert_eq!((x.destination, x.parameter), (number, "value"));
    assert_eq!(x.current_value, 1.);
    assert_eq!((x.min, x.max), (-1e5, 1e5));
    assert!(!x.integer);
    let y = resolve_parameter_binding(&graph, point, "y").unwrap();
    assert_eq!((y.destination, y.parameter), (point, "y"));
    assert_eq!(y.current_value, 0.);
    assert_eq!(graph, before);

    graph.connect(number, other, "z").unwrap();
    assert!(resolve_parameter_binding(&graph, point, "x").is_err());
    assert!(resolve_parameter_binding(&graph, point, "missing").is_err());
    let change = ParameterChange {
        target: point,
        input: "x",
        value: 3.,
    };
    assert!(prepare_parameters(STAMP, &graph, &[change], &never).is_err());
}
