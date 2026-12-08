use nodes::dependency_lock::{
    ComputeMode, Context, DependencyKind, DependencyLock, DependencySpec, Diagnostic, LengthUnit,
    NodeVersion, Problem, Subject,
};
use nodes::model::{Graph, NodeKind};
use nodes::node_package::{Manifest, Package};
use nodes::persistence::{self, Project};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let parent = std::env::temp_dir();
        loop {
            let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!("nodes-lock-{}-{sequence}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{e}"),
            }
        }
    }

    fn project(&self) -> PathBuf {
        let path = self.0.join("作品.morph");
        let mut graph = Graph::default();
        graph.add(NodeKind::Number, [0., 0.]).unwrap();
        persistence::save(&path, &Project::new("fixture", graph)).unwrap();
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn context() -> Context {
    Context {
        engine_revision: "a".repeat(40),
        node_versions: vec![NodeVersion {
            node: "Number".into(),
            version: "1".into(),
        }],
        unit: LengthUnit::Millimeter,
        seed: Some(17),
        compute: ComputeMode::Cpu,
        worker_count: Some(1),
    }
}

fn spec(id: &str, path: &str, deps: &[&str]) -> DependencySpec {
    DependencySpec {
        id: id.into(),
        path: path.into(),
        kind: DependencyKind::ExternalData,
        depends_on: deps.iter().map(|s| (*s).to_string()).collect(),
    }
}

fn has(report: &[Diagnostic], id: &str, problem: Problem) -> bool {
    report.contains(&Diagnostic {
        subject: Subject::Dependency(id.into()),
        problem,
    })
}

#[test]
fn legacy_project_remains_unchanged_and_whole_tree_moves() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let original = fs::read(&project).unwrap();
    assert!(DependencyLock::load_optional(&project).unwrap().is_none());
    fs::create_dir(fixture.0.join("部品")).unwrap();
    fs::write(fixture.0.join("部品/leaf.dat"), b"abc").unwrap();
    fs::write(fixture.0.join("assembly.dat"), b"assembly").unwrap();
    let lock = DependencyLock::capture(
        &project,
        context(),
        vec![
            spec("assembly", "assembly.dat", &["leaf"]),
            spec("leaf", "部品/leaf.dat", &[]),
        ],
    )
    .unwrap();
    assert_eq!(
        lock.dependencies[1].sha256,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    lock.save_for_project(&project, &context()).unwrap();
    assert_eq!(fs::read(&project).unwrap(), original);
    assert_eq!(persistence::load(&project).unwrap().name, "fixture");
    let destination = Fixture::new();
    let moved = destination.0.join("移動済");
    fs::rename(&fixture.0, &moved).unwrap();
    let relocated = moved.join("作品.morph");
    let loaded = DependencyLock::load_optional(&relocated).unwrap().unwrap();
    assert_eq!(loaded, lock);
    assert!(loaded.verify(&relocated, &context()).unwrap().is_empty());
    assert_eq!(fs::read(&relocated).unwrap(), original);
}

#[test]
fn same_size_edit_missing_file_and_explicit_relink_are_not_silent() {
    let fixture = Fixture::new();
    let project = fixture.project();
    fs::write(fixture.0.join("a.dat"), b"abc").unwrap();
    fs::write(fixture.0.join("b.dat"), b"def").unwrap();
    let mut lock = DependencyLock::capture(
        &project,
        context(),
        vec![spec("a", "a.dat", &[]), spec("b", "b.dat", &["a"])],
    )
    .unwrap();
    lock.save_for_project(&project, &context()).unwrap();
    let old_sidecar = fs::read(fixture.0.join("作品.morph.nodeslock")).unwrap();
    fs::write(fixture.0.join("a.dat"), b"xyz").unwrap();
    fs::rename(fixture.0.join("b.dat"), fixture.0.join("moved.dat")).unwrap();
    let report = lock.verify(&project, &context()).unwrap();
    assert!(has(&report, "a", Problem::ContentChanged));
    assert!(has(&report, "b", Problem::Missing));
    let before = lock.clone();
    let paths = BTreeMap::from([("b".into(), "moved.dat".into())]);
    assert!(lock.relink(&project, &context(), &paths).is_err());
    assert_eq!(lock, before);
    assert!(lock.save_for_project(&project, &context()).is_err());
    assert_eq!(
        fs::read(fixture.0.join("作品.morph.nodeslock")).unwrap(),
        old_sidecar
    );
    fs::write(fixture.0.join("a.dat"), b"abc").unwrap();
    lock.relink(&project, &context(), &paths).unwrap();
    assert_eq!(lock.dependencies[1].sha256, before.dependencies[1].sha256);
    lock.save_for_project(&project, &context()).unwrap();
    assert!(lock.verify(&project, &context()).unwrap().is_empty());
    assert_eq!(DependencyLock::load_optional(&project).unwrap(), Some(lock));
}

#[test]
fn cycles_missing_ids_duplicate_paths_and_escape_are_rejected_before_read() {
    let fixture = Fixture::new();
    let project = fixture.project();
    for specs in [
        vec![spec("a", "a.dat", &["a"])],
        vec![spec("a", "a.dat", &["b"]), spec("b", "b.dat", &["a"])],
        vec![spec("a", "a.dat", &["missing"])],
        vec![spec("a", "a.dat", &[]), spec("b", "A.dat", &[])],
        vec![spec("a", "../outside.dat", &[])],
        vec![spec("a", "C:/secret.dat", &[])],
        vec![spec("a", "x\\secret.dat", &[])],
        vec![spec("a", "CON.txt", &[])],
    ] {
        assert!(DependencyLock::capture(&project, context(), specs).is_err());
    }
    let error = DependencyLock::capture(
        &project,
        context(),
        vec![spec("a", "a.dat", &["b"]), spec("b", "b.dat", &["a"])],
    )
    .unwrap_err();
    assert!(error.contains("循環"));
}

#[test]
fn shared_dag_is_valid_but_project_self_alias_is_not() {
    let fixture = Fixture::new();
    let project = fixture.project();
    for name in ["a", "b", "c", "d"] {
        fs::write(fixture.0.join(name), name).unwrap();
    }
    let lock = DependencyLock::capture(
        &project,
        context(),
        vec![
            spec("a", "a", &["b", "c"]),
            spec("b", "b", &["d"]),
            spec("c", "c", &["d"]),
            spec("d", "d", &[]),
        ],
    )
    .unwrap();
    assert!(lock.verify(&project, &context()).unwrap().is_empty());
    assert!(
        DependencyLock::capture(
            &project,
            context(),
            vec![spec("self", "作品.morph", &[])],
        )
        .is_err()
    );
    assert!(
        DependencyLock::capture(
            &project,
            context(),
            vec![spec("self", "作品.morph.nodeslock", &[])],
        )
        .is_err()
    );
}

#[test]
fn context_and_project_changes_are_distinct_and_future_format_is_rejected() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let lock = DependencyLock::capture(&project, context(), vec![]).unwrap();
    let mut actual = context();
    actual.seed = Some(18);
    actual.unit = LengthUnit::Inch;
    actual.node_versions[0].version = "2".into();
    let mut document = persistence::load(&project).unwrap();
    document.name = "different".into();
    persistence::save(&project, &document).unwrap();
    let report = lock.verify(&project, &actual).unwrap();
    for problem in [
        Problem::SeedChanged,
        Problem::UnitChanged,
        Problem::NodeVersionsChanged,
    ] {
        assert!(report.contains(&Diagnostic {
            subject: Subject::Context,
            problem,
        }));
    }
    assert!(report.contains(&Diagnostic {
        subject: Subject::Project,
        problem: Problem::ContentChanged,
    }));
    let mut json: serde_json::Value = serde_json::from_slice(&lock.encode().unwrap()).unwrap();
    json["schema_version"] = 2.into();
    assert!(DependencyLock::decode(&serde_json::to_vec(&json).unwrap()).is_err());
    json["schema_version"] = 1.into();
    json["unknown_future_field"] = true.into();
    assert!(DependencyLock::decode(&serde_json::to_vec(&json).unwrap()).is_err());
}

fn write_package(path: &Path, version: &str) {
    let mut graph = Graph::default();
    let node = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let instance = nodes::cluster::group_nodes(&mut graph, &[node], "Number part").unwrap();
    let root = graph.node(instance).unwrap().cluster.unwrap();
    let part = nodes::cluster::export_part(&graph, root).unwrap();
    let package = Package::from_part(
        Manifest {
            id: "studio.number".into(),
            version: version.into(),
            title: "数値部品".into(),
            author: "fixture".into(),
            description: "fixture".into(),
            license: "MIT".into(),
            tags: vec![],
        },
        part.as_bytes(),
    )
    .unwrap();
    package.save(path).unwrap();
}

#[test]
fn exact_package_versions_and_bytes_are_checked_using_existing_codec() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let path = fixture.0.join("number.nodespkg");
    write_package(&path, "1.2.3");
    let mut entry = spec("number", "number.nodespkg", &[]);
    entry.kind = DependencyKind::Package {
        package_id: "studio.number".into(),
        version: "1.2.3".into(),
    };
    let lock = DependencyLock::capture(&project, context(), vec![entry.clone()]).unwrap();
    write_package(&path, "1.2.4");
    let report = lock.verify(&project, &context()).unwrap();
    assert!(has(&report, "number", Problem::ContentChanged));
    assert!(has(&report, "number", Problem::PackageIdentityChanged));
    assert!(DependencyLock::capture(&project, context(), vec![entry]).is_err());
    fs::write(&path, b"invalid").unwrap();
    let report = lock.verify(&project, &context()).unwrap();
    assert!(has(&report, "number", Problem::InvalidPackage));
}

#[cfg(unix)]
#[test]
fn symlink_escape_and_alias_are_not_accepted() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    let project = fixture.project();
    let outside = Fixture::new();
    fs::write(outside.0.join("secret"), b"secret").unwrap();
    fs::write(fixture.0.join("data"), b"inside").unwrap();
    symlink(outside.0.join("secret"), fixture.0.join("escape")).unwrap();
    symlink(fixture.0.join("data"), fixture.0.join("alias")).unwrap();
    let escaped = DependencyLock::capture(
        &project,
        context(),
        vec![spec("external", "escape", &[])],
    )
    .unwrap_err();
    assert!(escaped.contains("EscapesRoot"));
    assert!(
        DependencyLock::capture(
            &project,
            context(),
            vec![spec("a", "data", &[]), spec("b", "alias", &[])],
        )
        .is_err()
    );
}

#[test]
fn oversized_inputs_and_invalid_sidecars_fail_without_replacing_files() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let large = fixture.0.join("large.dat");
    let file = fs::File::create(&large).unwrap();
    file.set_len(nodes::dependency_lock::MAX_FILE_BYTES as u64 + 1)
        .unwrap();
    drop(file);
    let error = DependencyLock::capture(
        &project,
        context(),
        vec![spec("large", "large.dat", &[])],
    )
    .unwrap_err();
    assert!(error.contains("SizeLimit"));
    let lock = DependencyLock::capture(&project, context(), vec![]).unwrap();
    let sidecar = fixture.0.join("作品.morph.nodeslock");
    fs::write(&sidecar, b"not a valid lock").unwrap();
    assert!(DependencyLock::load_optional(&project).is_err());
    assert!(lock.save_for_project(&project, &context()).is_err());
    assert_eq!(fs::read(&sidecar).unwrap(), b"not a valid lock");
}

#[test]
fn same_package_version_cannot_pin_two_distinct_byte_sequences() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let a = fixture.0.join("a.nodespkg");
    let b = fixture.0.join("b.nodespkg");
    write_package(&a, "1.2.3");
    let mut bytes = fs::read(&a).unwrap();
    bytes.push(b' ');
    fs::write(&b, bytes).unwrap();
    let kind = DependencyKind::Package {
        package_id: "studio.number".into(),
        version: "1.2.3".into(),
    };
    let mut first = spec("first", "a.nodespkg", &[]);
    first.kind = kind.clone();
    let mut second = spec("second", "b.nodespkg", &[]);
    second.kind = kind;
    assert!(DependencyLock::capture(&project, context(), vec![first, second]).is_err());
}
