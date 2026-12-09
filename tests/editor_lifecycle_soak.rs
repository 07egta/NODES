//! Bounded editor-lifecycle stress fixture. Run with --ignored --nocapture.
//! This is a headless model/evaluator test; process RSS belongs to an external
//! sampler, not an estimate derived from Rust heap sizes.
use nodes::{
    engine::Evaluator,
    model::NodeKind,
    persistence::{self, History, Project},
};
use std::{
    env, fs,
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

fn cycles() -> usize {
    let value = env::var("NODES_LIFECYCLE_CYCLES").unwrap_or_else(|_| "128".into());
    let count: usize = value
        .parse()
        .expect("NODES_LIFECYCLE_CYCLES must be an integer");
    assert!(
        (1..=100_000).contains(&count),
        "cycle count must be 1..=100000"
    );
    count
}

fn assert_evaluates(project: &Project, evaluator: &mut Evaluator, cycle: usize, stage: &str) {
    let result = evaluator.evaluate(&project.graph, &|| false);
    assert!(
        !result.cancelled,
        "cycle {cycle} {stage}: unexpected cancellation"
    );
    assert_eq!(
        result.outputs.len(),
        project.graph.nodes.len(),
        "cycle {cycle} {stage}: missing output"
    );
    for (id, value) in &result.outputs {
        assert!(
            value.is_ok(),
            "cycle {cycle} {stage}: node {id}: {value:?}"
        );
    }
}

#[test]
#[ignore = "manual opt-in lifecycle soak; no duration or RSS guarantees in CI"]
fn repeated_project_switch_create_delete_and_undo_redo() {
    let count = cycles();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples");
    let templates = ["04.morph", "01.morph", "02.morph"];
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let temp = env::temp_dir().join(format!(
        "nodes-lifecycle-{}-{unique}",
        std::process::id()
    ));
    fs::create_dir(&temp).expect("isolated lifecycle workspace");
    let path = temp.join("active.morph");
    let started = Instant::now();
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(1);
    let mut completed = 0usize;
    for cycle in 0..count {
        // A new document resets editor undo state, matching document switching.
        let source = root.join(templates[cycle % templates.len()]);
        let mut project = persistence::load(&source).expect("load real example document");
        let mut history = History::default();
        assert_evaluates(&project, &mut evaluator, cycle, "loaded");
        let original = project.clone();
        history.checkpoint(&project);
        // Point is a real geometric output. Do not wire it, so deletion cannot
        // invalidate pre-existing example connections.
        let added = project
            .graph
            .add(NodeKind::Point, [72.0, 48.0])
            .expect("create point");
        assert_evaluates(&project, &mut evaluator, cycle, "point-created");
        let created = project.clone();
        assert!(history.undo(&mut project), "cycle {cycle}: undo creation");
        assert_eq!(project, original, "cycle {cycle}: creation undo");
        assert!(history.redo(&mut project), "cycle {cycle}: redo creation");
        assert_eq!(project, created, "cycle {cycle}: creation redo");
        assert_evaluates(&project, &mut evaluator, cycle, "creation-redone");
        history.checkpoint(&project);
        project.graph.remove(added);
        assert_evaluates(&project, &mut evaluator, cycle, "point-deleted");
        assert!(history.undo(&mut project), "cycle {cycle}: undo deletion");
        assert_eq!(project, created, "cycle {cycle}: deletion undo");
        assert!(history.redo(&mut project), "cycle {cycle}: redo deletion");
        assert_eq!(project, original, "cycle {cycle}: deletion redo");
        persistence::save(&path, &project).expect("save document");
        let loaded = persistence::load(&path).expect("reload document");
        assert_eq!(loaded, original, "cycle {cycle}: file roundtrip");
        drop(loaded);
        // Explicitly drop retained history and results before the next document.
        history.clear();
        drop(history);
        completed += 1;
        if completed % 16 == 0 || completed == count {
            println!(
                "lifecycle_sample cycle={completed} elapsed_ms={:.3} template={} document_nodes={}",
                started.elapsed().as_secs_f64() * 1000.0,
                templates[cycle % templates.len()],
                project.graph.nodes.len()
            );
        }
    }
    drop(evaluator);
    fs::remove_dir_all(&temp).expect("release isolated test files");
    assert!(!temp.exists(), "test work directory was not removed");
    println!(
        "lifecycle_summary cycles={completed} actual_elapsed_seconds={:.3} crash=false rss_bytes=not_measured vram_bytes=not_measured gui=not_exercised",
        started.elapsed().as_secs_f64()
    );
}
