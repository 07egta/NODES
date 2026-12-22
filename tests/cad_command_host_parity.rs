//! The staged UI runner and restricted JSON invocation share one command engine.
//! CLI is exercised through the actual console process; MCP here is a local mock.
use nodes::cad_command::{Arg, CommandKind, CommandRunner, Invocation};
use nodes::engine::Evaluator;
use nodes::model::{Graph, Value};
use nodes::persistence::{self, History, Project};
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let dir = std::env::temp_dir().join(format!("nodes-cad-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn staged_gui_cli_and_mock_mcp_agree_for_line_and_preserve_source() {
    let fixture = Fixture::new();
    let input = fixture.0.join("source.morph");
    let request = fixture.0.join("request.json");
    let output = fixture.0.join("result.morph");
    let source = Project::new("parity", Graph::default());
    persistence::save(&input, &source).unwrap();
    let bytes = std::fs::read(&input).unwrap();

    let mut gui = source.clone();
    let mut runner = CommandRunner::default();
    runner
        .start(
            CommandKind::from_name("ちょくせん").unwrap(),
            &gui.graph,
            7,
            [0., 0.],
        )
        .unwrap();
    // Interactive unit suffixes must produce the same canonical numeric
    // coordinates as the version-1 CLI and mock MCP invocation below.
    for text in ["1mm, 2mm, 3mm", "0.4cm, 0.5cm, 0.6cm"] {
        let step = runner.next_step().unwrap();
        runner
            .submit(Arg::parse_numeric(step.arg_type, text).unwrap())
            .unwrap();
    }
    let preview = runner
        .request_preview(&gui.graph, 7, None)
        .unwrap()
        .run(&|| false)
        .unwrap();
    assert!(runner.accept_preview(preview));
    let expected_tree = runner.preview().unwrap().clone();
    let mut history = History::default();
    history.checkpoint(&gui);
    let gui_id = runner.confirm(&mut gui.graph, 7).unwrap();
    assert_eq!(runner.history().back(), Some(&CommandKind::Line));

    let invocation = Invocation {
        version: 1,
        command: "cad.line".into(),
        args: vec![Arg::Point([1., 2., 3.]), Arg::Point([4., 5., 6.])],
    };
    let encoded = serde_json::to_vec(&invocation).unwrap();
    std::fs::write(&request, &encoded).unwrap();
    let parsed: Invocation = serde_json::from_slice(&encoded).unwrap();
    let mut mock_graph = source.graph.clone();
    let mut mock = parsed.prepare(&mock_graph, 0, [0., 0.], &|| false).unwrap();
    assert_eq!(mock.preview(), Some(&expected_tree));
    assert_eq!(mock.confirm(&mut mock_graph, 0).unwrap(), gui_id);
    assert_eq!(mock_graph, gui.graph);

    let preview = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("cad-preview")
        .arg(&input)
        .arg(&request)
        .output()
        .unwrap();
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stdout)
    );
    let preview: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(preview["result"]["confirmed"], false);
    assert_eq!(std::fs::read(&input).unwrap(), bytes);
    let applied = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("cad-apply")
        .arg(&input)
        .arg(&request)
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stdout)
    );
    let applied: serde_json::Value = serde_json::from_slice(&applied.stdout).unwrap();
    assert_eq!(
        applied["result"]["output_node_id"],
        serde_json::json!(gui_id)
    );
    assert_eq!(applied["result"]["preview"], preview["result"]["preview"]);
    let saved = persistence::load(&output).unwrap();
    assert_eq!(saved.graph, gui.graph);
    let evaluation = Evaluator::default().evaluate(&saved.graph, &|| false);
    let result = evaluation.outputs[&gui_id].as_ref().unwrap();
    assert_eq!(result, &expected_tree);
    let Value::Curve(curve) = result.branches.values().flatten().next().unwrap() else {
        panic!("expected curve");
    };
    assert_eq!(curve.points.first(), Some(&[1., 2., 3.]));
    assert_eq!(curve.points.last(), Some(&[4., 5., 6.]));
    assert_eq!(std::fs::read(&input).unwrap(), bytes);
    assert!(history.undo(&mut gui));
    assert_eq!(gui, source);

    // Invalid CLI input must not overwrite a previously valid destination.
    let output_bytes = std::fs::read(&output).unwrap();
    std::fs::write(&request, br#"{"version":1,"command":"Line","args":[]}"#).unwrap();
    let invalid = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
        .arg("cad-apply")
        .arg(&input)
        .arg(&request)
        .arg(&output)
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    assert_eq!(std::fs::read(&output).unwrap(), output_bytes);
}

#[test]
fn aliases_and_headless_cancel_are_fail_closed() {
    let mut graph = Graph::default();
    let before = graph.clone();
    for kind in CommandKind::ALL {
        for name in kind.aliases() {
            assert_eq!(CommandKind::from_name(name), Some(kind));
        }
        assert_eq!(CommandKind::from_name(kind.id()), Some(kind));
    }
    assert_eq!(CommandKind::from_name("lin"), None);
    let mut invocation = Invocation {
        version: 1,
        command: "Line".into(),
        args: vec![Arg::Point([0., 0., 0.]), Arg::Point([1., 0., 0.])],
    };
    assert!(invocation.prepare(&graph, 0, [0., 0.], &|| true).is_err());
    let mut ready = invocation.prepare(&graph, 0, [0., 0.], &|| false).unwrap();
    ready.cancel();
    assert!(ready.confirm(&mut graph, 0).is_err());
    assert!(ready.history().is_empty());
    assert_eq!(graph, before);
    invocation.args[1] = Arg::Length(4.);
    assert!(invocation.prepare(&graph, 0, [0., 0.], &|| false).is_err());
    invocation.args[1] = Arg::Point([0., 0., 0.]);
    assert!(invocation.prepare(&graph, 0, [0., 0.], &|| false).is_err());
    assert_eq!(graph, before);
}

#[test]
fn named_options_are_order_independent_and_reject_invalid_requests_atomically() {
    let graph = Graph::default();
    for kind in CommandKind::ALL {
        assert_eq!(kind.option_keys().len(), kind.steps().len());
        for (i, key) in kind.option_keys().iter().enumerate() {
            assert!(!kind.option_keys()[..i].contains(key));
        }
    }
    let invocation =
        Invocation::from_named_text("直方体; height=3cm; WIDTH=1cm; origin=0, 0, 0; depth=20mm")
            .unwrap();
    assert_eq!(invocation.command, "cad.box");
    assert_eq!(
        invocation.args,
        vec![
            Arg::Point([0.; 3]),
            Arg::Length(10.),
            Arg::Length(20.),
            Arg::Length(30.),
        ]
    );
    for invalid in [
        "Lin; start=0,0,0; end=1,0,0",
        "Line; start=0,0,0",
        "Line; start=0,0,0; START=1,0,0; end=2,0,0",
        "Line; start=0,0,0; target=1,0,0",
        "Line; start=0,0,0; end=NaN,0,0",
        "Line; start=0,0,0; end=1,0,0;",
        "Move; source=-1; delta=1,0,0",
        "Move; source=18446744073709551616; delta=1,0,0",
    ] {
        assert!(Invocation::from_named_text(invalid).is_err(), "{invalid}");
    }
    assert!(Invocation::from_named_text(&"x".repeat(1025)).is_err());
    let mut runner = CommandRunner::default();
    let bad = Invocation::from_named_text("Line; start=0,0,0; end=0,0,0").unwrap();
    assert!(
        runner
            .start_with_args(CommandKind::Line, &bad.args, &graph, 1, [0.; 2])
            .is_err()
    );
    assert!(runner.kind().is_none());
    assert!(runner.history().is_empty());
    runner.start(CommandKind::Line, &graph, 1, [0.; 2]).unwrap();
    runner.submit(Arg::Point([0.; 3])).unwrap();
    assert!(
        runner
            .start_with_args(CommandKind::Box, &invocation.args, &graph, 1, [0.; 2])
            .is_err()
    );
    assert_eq!(runner.kind(), Some(CommandKind::Line));
    assert_eq!(runner.args(), &[Arg::Point([0.; 3])]);
}

#[test]
fn named_text_cli_and_json_preview_match_and_invalid_apply_preserves_destination() {
    let fixture = Fixture::new();
    let input = fixture.0.join("source.morph");
    let json = fixture.0.join("request.json");
    let text = fixture.0.join("request.cadcmd");
    let output = fixture.0.join("result.morph");
    persistence::save(&input, &Project::new("named", Graph::default())).unwrap();
    let original = std::fs::read(&input).unwrap();
    let request = "ちょくせん; end=1cm,0,0; start=0,0,0";
    let invocation = Invocation::from_named_text(request).unwrap();
    std::fs::write(&text, request).unwrap();
    std::fs::write(&json, serde_json::to_vec(&invocation).unwrap()).unwrap();
    let preview = |request: &std::path::Path| {
        let run = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
            .arg("cad-preview")
            .arg(&input)
            .arg(request)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stdout)
        );
        serde_json::from_slice::<serde_json::Value>(&run.stdout).unwrap()
    };
    assert_eq!(preview(&json)["result"], preview(&text)["result"]);
    let apply = || {
        Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
            .arg("cad-apply")
            .arg(&input)
            .arg(&text)
            .arg(&output)
            .output()
            .unwrap()
    };
    assert!(apply().status.success());
    let saved = std::fs::read(&output).unwrap();
    std::fs::write(&text, "Line; start=0,0,0; end=0,0,0").unwrap();
    assert!(!apply().status.success());
    assert_eq!(std::fs::read(&output).unwrap(), saved);
    assert_eq!(std::fs::read(&input).unwrap(), original);
}

#[test]
fn exact_box_and_move_match_across_hosts() {
    let fixture = Fixture::new();
    let source_path = fixture.0.join("source.morph");
    let request_path = fixture.0.join("request.json");
    let box_path = fixture.0.join("box.morph");
    let move_path = fixture.0.join("move.morph");
    let mut project = Project::new("brep parity", Graph::default());
    persistence::save(&source_path, &project).unwrap();
    let mut source_id = 0;
    for (kind, name, input, output, expected_min_x) in [
        (CommandKind::Box, "直方体", &source_path, &box_path, 1.),
        (CommandKind::MoveBrep, "Move", &box_path, &move_path, 11.),
    ] {
        let args = if kind == CommandKind::Box {
            vec![
                Arg::Point([2., 3., 4.]),
                Arg::Length(2.),
                Arg::Length(3.),
                Arg::Length(4.),
            ]
        } else {
            vec![Arg::BrepNode(source_id), Arg::Point([10., 0., 0.])]
        };
        let before = project.graph.clone();
        let evaluation = Evaluator::default().evaluate(&before, &|| false);
        let mut staged = CommandRunner::default();
        staged.start(kind, &before, 1, [0., 0.]).unwrap();
        for &arg in &args {
            staged.submit(arg).unwrap();
        }
        let prepared = staged
            .request_preview(&before, 1, Some(&evaluation))
            .unwrap()
            .run(&|| false)
            .unwrap();
        assert!(staged.accept_preview(prepared));
        let id = staged.confirm(&mut project.graph, 1).unwrap();
        source_id = id;

        let invocation = Invocation {
            version: 1,
            command: name.into(),
            args,
        };
        let encoded = serde_json::to_vec(&invocation).unwrap();
        let parsed: Invocation = serde_json::from_slice(&encoded).unwrap();
        let mut mock = before.clone();
        let mut runner = parsed.prepare(&mock, 0, [0., 0.], &|| false).unwrap();
        assert_eq!(runner.confirm(&mut mock, 0).unwrap(), id);
        assert_eq!(mock, project.graph);

        std::fs::write(&request_path, encoded).unwrap();
        let applied = Command::new(env!("CARGO_BIN_EXE_nodes-cli"))
            .arg("cad-apply")
            .arg(input)
            .arg(&request_path)
            .arg(output)
            .output()
            .unwrap();
        assert!(
            applied.status.success(),
            "{}",
            String::from_utf8_lossy(&applied.stdout)
        );
        let saved = persistence::load(output).unwrap();
        assert_eq!(saved.graph, project.graph);
        assert_eq!(
            &saved.graph.nodes[..before.nodes.len()],
            before.nodes.as_slice()
        );
        for graph in [&saved.graph, &mock, &project.graph] {
            let result = Evaluator::default().evaluate(graph, &|| false);
            let tree = result.outputs[&id].as_ref().unwrap();
            let Value::Brep(brep) = tree.branches.values().flatten().next().unwrap() else {
                panic!("expected exact B-rep");
            };
            assert!((brep.volume().unwrap() - 24.).abs() < 1e-6);
            let min_x = brep
                .preview()
                .vertices
                .iter()
                .map(|p| p[0])
                .fold(f64::INFINITY, f64::min);
            assert!((min_x - expected_min_x).abs() < 1e-6);
        }
    }
}
