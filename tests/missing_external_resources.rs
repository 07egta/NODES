//! Missing external inputs must not make a valid native project unreadable.
//! Fixture files are created in a private temporary directory and never touch
//! the import codec, path resolution, persistence schema or resource manager.
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{self, Project};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct FixtureDir(PathBuf);

impl FixtureDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nodes-missing-resources-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, filename: &str) -> PathBuf {
        self.0.join(filename)
    }
}

impl Drop for FixtureDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn add_reference(graph: &mut Graph, kind: NodeKind, path: &Path) -> NodeId {
    let id = graph.add(kind, [0., 0.]).unwrap();
    graph.node_mut(id).unwrap().script = path.to_string_lossy().into_owned();
    id
}

fn result<'a>(outputs: &'a nodes::engine::Evaluation, id: NodeId) -> &'a Result<Tree, String> {
    outputs.outputs.get(&id).expect("node must be evaluated")
}

fn assert_number(outputs: &nodes::engine::Evaluation, id: NodeId, expected: f64) {
    let value = result(outputs, id)
        .as_ref()
        .expect("independent number survives");
    let number = value
        .branches
        .values()
        .flatten()
        .next()
        .expect("number output");
    assert!(matches!(number, Value::Number(actual) if *actual == expected));
}

#[test]
fn absent_mesh_step_and_3dm_sources_preserve_native_project_and_unrelated_nodes() {
    let fixture = FixtureDir::new();
    let absent = [
        ("missing.stl", NodeKind::ImportMesh),
        ("missing.obj", NodeKind::ImportMesh),
        ("missing.3mf", NodeKind::ImportMesh),
        ("missing.3dm", NodeKind::ImportMesh),
        ("missing.step", NodeKind::ExactStepImport),
        ("missing-exact.3dm", NodeKind::Exact3dmImport),
    ];
    for (filename, kind) in absent {
        let missing = fixture.path(filename);
        assert!(!missing.exists());
        let mut graph = Graph::default();
        let source = add_reference(&mut graph, kind, &missing);
        let dependent = graph.add(NodeKind::Output, [200., 0.]).unwrap();
        graph.connect(source, dependent, "geometry").unwrap();
        let independent = graph.add(NodeKind::Number, [0., 200.]).unwrap();
        graph
            .node_mut(independent)
            .unwrap()
            .params
            .insert("value".into(), 42.0);
        let project = Project::new("欠落参照と正常データ", graph);
        let saved = fixture.path(&format!("{filename}.morph"));
        persistence::save(&saved, &project).unwrap();
        let reopened =
            persistence::load(&saved).expect("missing input must not invalidate project");
        assert_eq!(
            reopened, project,
            "missing resource path must remain editable"
        );

        let evaluated = Evaluator::default().evaluate(&reopened.graph, &|| false);
        assert!(!evaluated.cancelled);
        assert!(
            result(&evaluated, source).is_err(),
            "missing {filename} must be diagnosed"
        );
        assert!(
            result(&evaluated, dependent).is_err(),
            "dependent output must not invent geometry"
        );
        assert_number(&evaluated, independent, 42.0);
        assert_eq!(evaluated.outputs.len(), 3);
    }
}

#[test]
fn repaired_mesh_source_recovers_without_rewriting_project_or_breaking_other_nodes() {
    let fixture = FixtureDir::new();
    let referenced = fixture.path("relink.obj");
    let mut graph = Graph::default();
    let imported = add_reference(&mut graph, NodeKind::ImportMesh, &referenced);
    let independent = graph.add(NodeKind::Number, [0., 200.]).unwrap();
    graph
        .node_mut(independent)
        .unwrap()
        .params
        .insert("value".into(), 9.0);
    let project_path = fixture.path("scene.morph");
    persistence::save(&project_path, &Project::new("recover", graph)).unwrap();
    let initial_bytes = fs::read(&project_path).unwrap();
    let loaded = persistence::load(&project_path).unwrap();

    let missing = Evaluator::default().evaluate(&loaded.graph, &|| false);
    assert!(result(&missing, imported).is_err());
    assert_number(&missing, independent, 9.0);

    // The existing mesh importer accepts this triangle. No project mutation or
    // automatic path search/relink is involved: the original path becomes valid.
    fs::write(&referenced, b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    let repaired = Evaluator::default().evaluate(&loaded.graph, &|| false);
    assert!(
        result(&repaired, imported).is_ok(),
        "{:?}",
        result(&repaired, imported)
    );
    assert_number(&repaired, independent, 9.0);
    assert_eq!(fs::read(&project_path).unwrap(), initial_bytes);
}
