//! Cancellation isolation of the existing graph-backed command runner.
//! This is not a native CAD scene or desktop input test.

use nodes::cad_command::{Arg, CommandKind, CommandRunner};
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Value};
use nodes::persistence::Project;

const REVISION: u64 = 42;
const AT: [f32; 2] = [10., 20.];

fn assert_idle(runner: &CommandRunner) {
    assert_eq!(runner.kind(), None);
    assert!(runner.args().is_empty());
    assert!(runner.next_step().is_none());
    assert!(!runner.pending());
    assert!(runner.preview().is_none());
}

fn start_fresh(runner: &mut CommandRunner, graph: &Graph, kind: CommandKind) {
    runner.start(kind, graph, REVISION, AT).unwrap();
    assert_eq!(runner.kind(), Some(kind));
    assert!(runner.args().is_empty());
    assert_eq!(runner.next_step(), kind.steps().first().copied());
    assert!(!runner.pending());
    assert!(runner.preview().is_none());
}

fn submit_all(runner: &mut CommandRunner, args: &[Arg]) {
    for &arg in args {
        runner.submit(arg).unwrap();
    }
}

fn commit_box(runner: &mut CommandRunner, graph: &mut Graph, center: [f64; 3]) -> NodeId {
    start_fresh(runner, graph, CommandKind::Box);
    submit_all(
        runner,
        &[
            Arg::Point(center),
            Arg::Length(2.),
            Arg::Length(3.),
            Arg::Length(4.),
        ],
    );
    let request = runner.request_preview(graph, REVISION, None).unwrap();
    assert!(runner.accept_preview(request.run(&|| false).unwrap()));
    runner.confirm(graph, REVISION).unwrap()
}

#[test]
fn cancellation_at_each_input_boundary_preserves_project_and_repeat_kind() {
    let mut project = Project::new("cancel fixture", Graph::default());
    let mut runner = CommandRunner::default();
    let _ = commit_box(&mut runner, &mut project.graph, [0.; 3]);
    let before = project.clone();
    let history = runner.history().clone();
    let line = [Arg::Point([21., 22., 23.]), Arg::Point([31., 32., 33.])];
    let box_args = [
        Arg::Point([41., 42., 43.]),
        Arg::Length(5.),
        Arg::Length(6.),
        Arg::Length(7.),
    ];

    for (kind, args) in [
        (CommandKind::Line, line.as_slice()),
        (CommandKind::Box, box_args.as_slice()),
    ] {
        for count in 0..=args.len() {
            start_fresh(&mut runner, &project.graph, kind);
            submit_all(&mut runner, &args[..count]);
            runner.cancel();
            runner.cancel();
            assert_idle(&runner);
            assert!(runner.confirm(&mut project.graph, REVISION).is_err());
            assert!(
                runner
                    .request_preview(&project.graph, REVISION, None)
                    .is_err()
            );
            assert_eq!(project, before);
            assert_eq!(project.graph.next_id, before.graph.next_id);
            assert_eq!(runner.history(), &history);
            assert_eq!(runner.last(), Some(CommandKind::Box));

            runner.repeat(&project.graph, REVISION, AT).unwrap();
            assert_eq!(runner.kind(), Some(CommandKind::Box));
            assert!(runner.args().is_empty());
            assert_eq!(
                runner.next_step(),
                CommandKind::Box.steps().first().copied()
            );
            assert!(!runner.pending());
            assert!(runner.preview().is_none());
            runner.cancel();
            assert_idle(&runner);
        }
    }
}

#[test]
fn cancelled_line_reply_cannot_replace_or_reject_new_box_preview() {
    let mut graph = Graph::default();
    graph.add(NodeKind::Point, [0., 0.]).unwrap();
    let before = graph.clone();
    let mut runner = CommandRunner::default();
    start_fresh(&mut runner, &graph, CommandKind::Line);
    submit_all(
        &mut runner,
        &[Arg::Point([100., 0., 0.]), Arg::Point([120., 0., 0.])],
    );
    let old_request = runner.request_preview(&graph, REVISION, None).unwrap();
    let old_ticket = old_request.ticket();
    runner.cancel();
    assert_idle(&runner);

    start_fresh(&mut runner, &graph, CommandKind::Box);
    let box_args = [
        Arg::Point([4., 5., 6.]),
        Arg::Length(2.),
        Arg::Length(3.),
        Arg::Length(4.),
    ];
    submit_all(&mut runner, &box_args);
    let new_request = runner.request_preview(&graph, REVISION, None).unwrap();
    assert_ne!(old_ticket, new_request.ticket());
    // Deliberately finish the old request after the new command has started.
    assert!(!runner.accept_preview(old_request.run(&|| false).unwrap()));
    assert!(!runner.reject_preview(old_ticket));
    assert!(runner.pending());
    assert_eq!(runner.args(), box_args.as_slice());
    assert!(runner.preview().is_none());
    assert!(runner.confirm(&mut graph, REVISION).is_err());
    assert_eq!(graph, before);

    assert!(runner.accept_preview(new_request.run(&|| false).unwrap()));
    assert!(runner.preview().is_some());
    assert!(!runner.reject_preview(old_ticket));
    assert!(runner.preview().is_some());
    runner.cancel();
    assert_idle(&runner);
    assert!(runner.confirm(&mut graph, REVISION).is_err());
    assert_eq!(graph, before);
    assert_eq!(runner.last(), None);
    assert!(runner.history().is_empty());

    // A subsequent explicit confirmation is equivalent to a fresh runner.
    let mut control = before.clone();
    let expected = commit_box(&mut CommandRunner::default(), &mut control, [4., 5., 6.]);
    let actual = commit_box(&mut runner, &mut graph, [4., 5., 6.]);
    assert_eq!(actual, expected);
    assert_eq!(graph, control);
    assert_eq!(runner.history().len(), 1);
}

#[test]
fn cancelled_source_argument_does_not_leak_into_next_move() {
    let mut graph = Graph::default();
    let mut runner = CommandRunner::default();
    let source_a = commit_box(&mut runner, &mut graph, [0.; 3]);
    let source_b = commit_box(&mut runner, &mut graph, [50., 60., 70.]);
    let before = graph.clone();
    let history = runner.history().clone();
    let evaluation = Evaluator::default().evaluate(&graph, &|| false);

    start_fresh(&mut runner, &graph, CommandKind::MoveBrep);
    runner.submit(Arg::BrepNode(source_a)).unwrap();
    runner.cancel();
    assert_idle(&runner);
    assert_eq!(runner.history(), &history);
    assert_eq!(graph, before);

    start_fresh(&mut runner, &graph, CommandKind::MoveBrep);
    submit_all(
        &mut runner,
        &[Arg::BrepNode(source_a), Arg::Point([100., 0., 0.])],
    );
    let old = runner
        .request_preview(&graph, REVISION, Some(&evaluation))
        .unwrap();
    runner.cancel();
    assert_idle(&runner);

    start_fresh(&mut runner, &graph, CommandKind::MoveBrep);
    assert!(runner.submit(Arg::Point([7., 0., 0.])).is_err());
    assert!(runner.args().is_empty());
    let new_args = [Arg::BrepNode(source_b), Arg::Point([7., 0., 0.])];
    submit_all(&mut runner, &new_args);
    let current = runner
        .request_preview(&graph, REVISION, Some(&evaluation))
        .unwrap();
    assert!(!runner.accept_preview(old.run(&|| false).unwrap()));
    assert_eq!(runner.args(), new_args.as_slice());
    assert!(runner.pending());
    assert!(runner.accept_preview(current.run(&|| false).unwrap()));
    assert_eq!(graph, before);
    assert_eq!(runner.history(), &history);

    let output = runner.confirm(&mut graph, REVISION).unwrap();
    assert_eq!(&graph.nodes[..before.nodes.len()], before.nodes.as_slice());
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let value = result.outputs[&output]
        .as_ref()
        .unwrap()
        .branches
        .values()
        .flatten()
        .next()
        .unwrap();
    let Value::Brep(brep) = value else {
        panic!("expected B-rep");
    };
    let min_x = brep
        .preview()
        .vertices
        .iter()
        .map(|p| p[0])
        .fold(f64::INFINITY, f64::min);
    assert!((min_x - 56.).abs() < 1e-6);
    assert_eq!(runner.history().len(), history.len() + 1);
    assert_eq!(runner.last(), Some(CommandKind::MoveBrep));
}
