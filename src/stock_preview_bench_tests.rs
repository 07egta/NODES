//! Release-only stock-example latency benchmark for an edit -> CPU evaluation ->
//! completed CPU preview frame. It runs the real headless `NodesApp::right_panel`
//! / `Viewport` path already used by `benchmark_pending_preview`, but with committed
//! stock `.morph` examples and real shape-changing parameter edits.
//!
//! ```text
//! cargo test --release --locked --bin NODES3D benchmark_stock_preview_latency -- --ignored --nocapture --test-threads=1
//! ```
//!
//! `eval_ms` is `Evaluator::evaluate` in isolation. `completed_frame_ms` is the
//! `egui::Context::run -> NodesApp::right_panel -> Viewport::show_shared` frame
//! after that evaluation is adopted. The paired sum is a proxy only: it excludes
//! edit dispatch, mailbox delivery, native/GPU work, and OS input latency.
//! Set `NODES_PREVIEW_PHASES=1` for opt-in CPU phase timings. Scene time
//! includes `stats_ms`; upload includes `conversion_ms` and only enqueues the
//! egui texture delta. Raster includes allocation and per-triangle wall times;
//! the per-triangle timer adds overhead, so use the default run for comparisons.
//! Set `NODES_PREVIEW_DIGEST=1` to print per-frame digests of the raster RGBA,
//! pick owners and owner nodes, plus the print-check report, so two builds can
//! prove identical output. Digest runs hash every pixel; do not time them.

use super::super::*;
use super::PreviewTest;
use nodes::model::Value;

/// Edit values are copied from the committed stock fixtures in
/// `tests/example_edit_workflows.rs`, not invented for this benchmark.
#[derive(Clone, Copy)]
struct StockEdit {
    path: &'static str,
    node: NodeId,
    parameter: &'static str,
    edited: f64,
}

const STOCK_EDITS: &[StockEdit] = &[
    StockEdit {
        path: "01.morph",
        node: 0,
        parameter: "height",
        edited: 112.0,
    },
    StockEdit {
        path: "02.morph",
        node: 1,
        parameter: "x",
        edited: 75.0,
    },
    StockEdit {
        path: "05.morph",
        node: 2,
        parameter: "amplitude",
        edited: 25.0,
    },
];

const ITERATIONS: usize = 8;

struct Measurements {
    eval_ms: Vec<f64>,
    frame_ms: Vec<f64>,
    paired_ms: Vec<f64>,
}

impl Measurements {
    fn new() -> Self {
        Self {
            eval_ms: Vec::with_capacity(ITERATIONS),
            frame_ms: Vec::with_capacity(ITERATIONS),
            paired_ms: Vec::with_capacity(ITERATIONS),
        }
    }

    fn push(&mut self, eval_ms: f64, frame_ms: f64) {
        self.eval_ms.push(eval_ms);
        self.frame_ms.push(frame_ms);
        self.paired_ms.push(eval_ms + frame_ms);
    }
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        (values[middle - 1] + values[middle]) / 2.0
    } else {
        values[middle]
    }
}

fn mesh_summary(tree: &Tree) -> (usize, usize) {
    let mut vertices = 0;
    let mut triangles = 0;
    for value in tree.branches.values().flatten() {
        if let Value::Mesh(mesh) = value {
            vertices += mesh.vertices.len();
            triangles += mesh.triangles.len();
        }
    }
    (vertices, triangles)
}

fn examples_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples")
}

fn terminal_node(project: &Project) -> NodeId {
    let mut outputs = project
        .graph
        .nodes
        .iter()
        .filter(|node| node.kind == NodeKind::Output)
        .map(|node| node.id);
    let terminal = outputs
        .next()
        .expect("stock example must have an Output node");
    assert!(
        outputs.next().is_none(),
        "benchmark case must render exactly one stock Output"
    );
    terminal
}

fn baseline_value(project: &Project, edit: StockEdit) -> f64 {
    let node = project
        .graph
        .node(edit.node)
        .unwrap_or_else(|| panic!("{}: edit node missing", edit.path));
    assert!(!node.off, "{}: edit node is disabled", edit.path);
    assert!(
        !node.inputs.contains_key(edit.parameter),
        "{}: wire overrides edited parameter",
        edit.path
    );
    let spec = node
        .kind
        .spec()
        .inputs
        .iter()
        .find(|port| port.key == edit.parameter && port.default.is_some())
        .unwrap_or_else(|| {
            panic!(
                "{}: {} is not a declared editable numeric input",
                edit.path, edit.parameter
            )
        });
    assert!(
        edit.edited.is_finite() && edit.edited >= spec.min && edit.edited <= spec.max,
        "{}: benchmark edit is outside declared limits",
        edit.path
    );
    assert!(
        !spec.integer || edit.edited.fract() == 0.0,
        "{}: benchmark edit is not integral",
        edit.path
    );
    let baseline = *node
        .params
        .get(edit.parameter)
        .unwrap_or_else(|| panic!("{}: parameter not saved", edit.path));
    assert_ne!(
        baseline, edit.edited,
        "{}: benchmark edit does not change the saved value",
        edit.path
    );
    baseline
}

fn prepare(edit: StockEdit) -> (PreviewTest, NodeId, f64, Tree) {
    let path = examples_root().join(edit.path);
    let project =
        persistence::load(&path).unwrap_or_else(|error| panic!("{}: load: {error}", edit.path));
    let terminal = terminal_node(&project);
    let baseline = baseline_value(&project, edit);

    let mut test = PreviewTest::new(8);
    test.app.project = project;
    test.output = terminal;
    test.evaluator = Evaluator::default();
    let initial = test.evaluate();
    assert!(
        !initial.cancelled,
        "{}: initial evaluation cancelled",
        edit.path
    );
    assert!(
        initial.outputs.values().all(Result::is_ok),
        "{}: initial evaluation has an error output",
        edit.path
    );
    assert!(
        initial.computed > 0,
        "{}: initial evaluation was cached",
        edit.path
    );
    let initial_tree = initial.outputs[&terminal]
        .as_ref()
        .unwrap_or_else(|error| panic!("{}: terminal error: {error}", edit.path))
        .clone();
    let (_, initial_triangles) = mesh_summary(&initial_tree);
    assert!(initial_triangles > 0, "{}: terminal has no mesh", edit.path);

    test.app.evaluation = Some(initial);
    test.app.evaluation_serial = test.app.evaluation_serial.wrapping_add(1);
    let report = diagnostics::diagnose(
        &test.app.project.graph,
        test.app.evaluation.as_ref().unwrap(),
    );
    test.app.diagnostics = Some(report);
    test.app.revision = 0;
    test.app.result_revision = 0;
    test.app.in_flight = None;
    test.app.pending_compute = false;
    test.app.worker_failed = false;
    test.app.canvas.selected.clear();
    test.app.preview_mode = 0;
    test.app.show_inspector = false;
    test.app.preview_revision = Some(test.app.result_revision);

    // Warm fonts, layout, projection and the actual viewport scene build.
    test.frame(vec![]);
    let state = test.app.viewport.test_cache_state();
    assert!(
        state.has_bounds,
        "{}: initial scene has no bounds",
        edit.path
    );
    assert_eq!(
        state.triangles, initial_triangles,
        "{}: initial stock mesh was not adopted by the viewport",
        edit.path
    );
    test.frame(vec![]);

    (test, terminal, baseline, initial_tree)
}

fn set_edit(test: &mut PreviewTest, edit: StockEdit, value: f64) {
    test.app
        .project
        .graph
        .node_mut(edit.node)
        .unwrap_or_else(|| panic!("{}: edit node missing", edit.path))
        .params
        .insert(edit.parameter.into(), value);
    test.app.queue_compute();
    // A worker accepted the request; completion is delivered deterministically
    // below instead of by a competing evaluator thread.
    test.app.pending_compute = false;
    assert!(
        test.app.stale(),
        "{}: edit did not become pending",
        edit.path
    );
}

fn measure_cycle(
    test: &mut PreviewTest,
    edit: StockEdit,
    terminal: NodeId,
    value: f64,
    previous: &Tree,
) -> (f64, f64, Tree) {
    set_edit(test, edit, value);

    let eval_start = Instant::now();
    let evaluation = test.evaluate();
    let eval_ms = eval_start.elapsed().as_secs_f64() * 1e3;

    assert!(
        !evaluation.cancelled,
        "{}: timed evaluation cancelled",
        edit.path
    );
    assert!(
        evaluation.outputs.values().all(Result::is_ok),
        "{}: timed evaluation has an error output",
        edit.path
    );
    assert!(
        evaluation.computed > 0,
        "{}: timed evaluation reused every result",
        edit.path
    );
    let timing = evaluation
        .node_timings
        .get(&edit.node)
        .unwrap_or_else(|| panic!("{}: edit node was not visited", edit.path));
    assert!(
        !timing.cached,
        "{}: edit node was served from cache in a timed iteration",
        edit.path
    );

    let current_tree = evaluation.outputs[&terminal]
        .as_ref()
        .unwrap_or_else(|error| panic!("{}: terminal error: {error}", edit.path))
        .clone();
    assert_ne!(
        current_tree, *previous,
        "{}: stock edit did not change the terminal output",
        edit.path
    );
    let (_, triangles) = mesh_summary(&current_tree);
    assert!(triangles > 0, "{}: terminal has no mesh", edit.path);

    // Adopt the exact evaluation revision through the real mailbox path.
    test.complete(evaluation);
    assert_eq!(
        test.app.result_revision, test.app.revision,
        "{}: an older evaluation was adopted",
        edit.path
    );
    assert!(
        !test.app.stale(),
        "{}: evaluation stayed pending",
        edit.path
    );

    // Time only the completed CPU preview frame that renders the new scene.
    let frame_start = Instant::now();
    test.frame(vec![]);
    let frame_ms = frame_start.elapsed().as_secs_f64() * 1e3;

    let adopted = test
        .app
        .evaluation
        .as_ref()
        .and_then(|evaluation| evaluation.outputs.get(&terminal))
        .and_then(|result| result.as_ref().ok())
        .unwrap_or_else(|| panic!("{}: latest terminal result was not adopted", edit.path));
    assert_eq!(
        adopted, &current_tree,
        "{}: latest changed output was not adopted",
        edit.path
    );
    assert_eq!(
        test.app.result_revision, test.app.revision,
        "{}: viewport used an older evaluation revision",
        edit.path
    );
    assert!(
        !test.app.stale(),
        "{}: viewport rendered while stale",
        edit.path
    );

    let state = test.app.viewport.test_cache_state();
    assert!(
        state.has_bounds,
        "{}: completed scene has no bounds",
        edit.path
    );
    assert_eq!(
        state.triangles, triangles,
        "{}: completed frame did not render the changed stock mesh",
        edit.path
    );

    (eval_ms, frame_ms, current_tree)
}

/// cargo test --release --locked --bin NODES3D benchmark_stock_preview_latency -- --ignored --nocapture --test-threads=1
#[test]
#[ignore = "manual release measurement of stock edit -> CPU evaluation -> completed preview frame"]
fn benchmark_stock_preview_latency() {
    let split_phases = std::env::var_os("NODES_PREVIEW_PHASES").is_some();
    let digests = std::env::var_os("NODES_PREVIEW_DIGEST").is_some();
    println!(
        "{}",
        serde_json::json!({
            "benchmark": "stock_preview_latency",
            "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "available_parallelism": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
            "iterations_per_example": ITERATIONS,
            "examples": STOCK_EDITS.len(),
            "order": "one untimed warm edit, then baseline/edited alternating each timed iteration",
            "timed": "eval_ms = Evaluator::evaluate only; completed_frame_ms = egui Context::run -> actual NodesApp::right_panel -> Viewport::show_shared after adoption",
            "proxy_note": "paired_total_ms is eval_ms + completed_frame_ms only; it is not end-to-end interaction latency and excludes edit dispatch, mailbox/adoption, native/GPU and OS input latency",
            "correctness": "each timed iteration asserts the edit node was recomputed, the terminal tree changed, the exact latest revision was adopted, and the completed frame triangle count matches",
        })
    );

    for edit in STOCK_EDITS {
        let (mut test, terminal, baseline, mut previous) = prepare(*edit);

        // One untimed cycle warms the changed-shape completed-preview path and
        // leaves the graph edited, so the first timed iteration changes it back.
        let (_, _, tree) = measure_cycle(&mut test, *edit, terminal, edit.edited, &previous);
        previous = tree;
        test.frame(vec![]);

        let mut measurements = Measurements::new();
        let mut phases = Vec::new();
        let mut frame_digests = Vec::new();
        let mut report_digests = Vec::new();
        for iteration in 0..ITERATIONS {
            let value = if iteration % 2 == 0 {
                baseline
            } else {
                edit.edited
            };
            if split_phases {
                crate::viewport::PreviewPhases::start();
            }
            if digests {
                crate::viewport::start_preview_digest();
            }
            let (eval_ms, frame_ms, tree) =
                measure_cycle(&mut test, *edit, terminal, value, &previous);
            if split_phases {
                let phase = crate::viewport::PreviewPhases::finish();
                assert!(phase.scene_ms > 0.0 && phase.projection_ms > 0.0);
                assert!(phase.raster_ms > 0.0 && phase.upload_ms > 0.0);
                phases.push(phase);
            }
            if digests {
                let frame = crate::viewport::finish_preview_digest();
                assert_ne!(
                    frame, 0,
                    "{}: completed frame was not rasterized",
                    edit.path
                );
                frame_digests.push(format!("{frame:016x}"));
                let report = format!("{:?}", test.app.viewport.test_report());
                let mut h = std::hash::DefaultHasher::new();
                std::hash::Hash::hash(&report, &mut h);
                report_digests.push(format!("{:016x}", std::hash::Hasher::finish(&h)));
            }
            previous = tree;
            measurements.push(eval_ms, frame_ms);
        }

        let (vertices, triangles) = mesh_summary(&previous);
        let eval_median = median(&mut measurements.eval_ms.clone());
        let frame_median = median(&mut measurements.frame_ms.clone());
        let paired_median = median(&mut measurements.paired_ms.clone());

        println!(
            "{}",
            serde_json::json!({
                "scenario": "stock_morph_edit_to_completed_cpu_preview",
                "path": edit.path,
                "edit_node": edit.node,
                "parameter": edit.parameter,
                "baseline": baseline,
                "edited": edit.edited,
                "terminal": terminal,
                "vertices": vertices,
                "triangles": triangles,
                "cycles": ITERATIONS,
                "eval_ms": measurements.eval_ms,
                "completed_frame_ms": measurements.frame_ms,
                "paired_total_ms": measurements.paired_ms,
                "phases_ms": phases,
                "frame_digests": frame_digests,
                "report_digests": report_digests,
                "last_report": digests.then(|| format!("{:?}", test.app.viewport.test_report())),
                "eval_median_ms": eval_median,
                "completed_frame_median_ms": frame_median,
                "paired_total_proxy_median_ms": paired_median,
                "edit_node_recomputed_every_timed_iteration": true,
                "terminal_changed_every_timed_iteration": true,
                "latest_evaluation_adopted": true,
                "completed_frame_triangles_match": true,
            })
        );
    }
}
