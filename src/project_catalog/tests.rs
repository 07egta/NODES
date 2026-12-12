use super::*;
use crate::model::NodeKind;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        loop {
            let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("nodes-catalog-{}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("{error}"),
            }
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn part(id: &str, source: &str, requires: &[&str]) -> PartRecord {
    PartRecord {
        id: id.into(),
        name: format!("部品 {id}"),
        source: source.into(),
        unit: LengthUnit::Millimeter,
        attributes: vec![Attribute {
            key: "材質".into(),
            value: "Steel".into(),
        }],
        requires: requires.iter().map(|id| (*id).into()).collect(),
    }
}

#[test]
fn native_part_and_manifest_round_trip_without_evaluation() {
    let dir = TempDir::new();
    let mut graph = Graph::default();
    graph.add(NodeKind::Point, [0.0, 0.0]).unwrap();
    let project = Project::new("保存した部品", graph);
    let source = dir.0.join("部品 A.morph");
    persistence::save(&source, &project).unwrap();
    let original = fs::read(&source).unwrap();
    let record = part("A", "部品 A.morph", &[]);
    let library = PartLibrary::new(&dir.0, vec![record.clone()]).unwrap();
    let manifest_path = dir.0.join("library.nodes-parts.json");
    persistence::save_bytes_atomic(&manifest_path, &library.manifest_json().unwrap()).unwrap();
    let reopened = PartLibrary::load_manifest(&dir.0, &manifest_path).unwrap();
    assert_eq!(reopened.get("A"), Some(&record));
    assert_eq!(reopened.open_native("A").unwrap(), project);
    assert_eq!(fs::read(source).unwrap(), original);
    assert_eq!(LengthUnit::Inch.meters_per_unit(), Some(0.0254));
    assert_eq!(LengthUnit::Unknown.meters_per_unit(), None);
}

#[test]
fn file_update_move_relink_and_missing_are_distinct() {
    let dir = TempDir::new();
    let first = dir.0.join("a.step");
    fs::write(&first, b"old").unwrap();
    let mut library = PartLibrary::new(&dir.0, vec![part("A", "a.step", &[])]).unwrap();
    let before = library.observe();
    fs::write(&first, b"longer new contents").unwrap();
    let updated = library.observe();
    assert_eq!(changed_parts(&before, &updated), vec!["A".to_string()]);
    assert!(matches!(
        updated["A"].file,
        FileState::Present { bytes: 19, .. }
    ));
    fs::rename(&first, dir.0.join("b.step")).unwrap();
    let missing = library.observe();
    assert_eq!(missing["A"].file, FileState::Missing);
    library.relink("A", "b.step".into()).unwrap();
    let relinked = library.observe();
    assert!(matches!(relinked["A"].file, FileState::Present { .. }));
    assert_eq!(relinked["A"].record.unit, before["A"].record.unit);
    assert_eq!(
        relinked["A"].record.attributes,
        before["A"].record.attributes
    );
    assert_eq!(before["A"].record.source, "a.step");
    assert_eq!(
        fs::read(dir.0.join("b.step")).unwrap(),
        b"longer new contents"
    );
}

#[test]
fn moving_library_root_preserves_relative_paths() {
    let dir = TempDir::new();
    let original = dir.0.join("old");
    let moved = dir.0.join("moved");
    fs::create_dir(&original).unwrap();
    fs::write(original.join("part.obj"), b"mesh").unwrap();
    let mut library = PartLibrary::new(&original, vec![part("P", "part.obj", &[])]).unwrap();
    fs::rename(&original, &moved).unwrap();
    assert_eq!(library.observe()["P"].file, FileState::Missing);
    library.rebase(&moved).unwrap();
    assert!(matches!(
        library.observe()["P"].file,
        FileState::Present { .. }
    ));
    assert_eq!(library.get("P").unwrap().source, "part.obj");
}

#[test]
fn missing_dependencies_and_atomic_cycle_rejection() {
    let dir = TempDir::new();
    let mut library = PartLibrary::new(&dir.0, vec![part("A", "a.step", &["B"])]).unwrap();
    assert_eq!(
        library.observe()["A"].missing_dependencies,
        vec!["B".to_string()]
    );
    assert!(library.upsert(part("B", "b.step", &["A"])).is_err());
    assert!(library.get("B").is_none());
    library.upsert(part("B", "b.step", &["C"])).unwrap();
    library.upsert(part("C", "c.step", &[])).unwrap();
    let before = library.manifest_json().unwrap();
    assert!(library.upsert(part("C", "c.step", &["A"])).is_err());
    assert_eq!(library.manifest_json().unwrap(), before);
    assert!(library.remove("B").is_err());
    assert!(library.observe()["A"].missing_dependencies.is_empty());
    assert!(PartLibrary::new(&dir.0, vec![part("self", "s.step", &["self"])]).is_err());
}

#[test]
fn rejects_invalid_paths_duplicate_ids_attributes_and_versions() {
    let dir = TempDir::new();
    for path in ["../x", "a/../x", "/x", "C:/x", "C:x", "a\\b", "a//b", "./a"] {
        assert!(
            PartLibrary::new(&dir.0, vec![part("A", path, &[])]).is_err(),
            "{path}"
        );
    }
    assert!(
        PartLibrary::new(
            &dir.0,
            vec![part("A", "a.step", &[]), part("A", "b.step", &[])]
        )
        .is_err()
    );
    let mut bad = part("A", "a.step", &[]);
    bad.attributes.push(bad.attributes[0].clone());
    assert!(PartLibrary::new(&dir.0, vec![bad]).is_err());
    assert!(PartLibrary::from_manifest(&dir.0, br#"{"version":2,"parts":[]}"#).is_err());
    assert!(PartLibrary::from_manifest(&dir.0, br#"{"version":1,"parts":[],"extra":1}"#).is_err());
    assert!(PartLibrary::from_manifest(&dir.0, b"not JSON").is_err());
    assert!(PartLibrary::from_manifest(&dir.0, &vec![0; MAX_MANIFEST_BYTES + 1]).is_err());
}

#[test]
fn directories_and_invalid_native_parts_are_not_loaded() {
    let dir = TempDir::new();
    fs::create_dir(dir.0.join("directory.morph")).unwrap();
    fs::write(dir.0.join("bad.morph"), b"not a project").unwrap();
    let library = PartLibrary::new(
        &dir.0,
        vec![
            part("D", "directory.morph", &[]),
            part("B", "bad.morph", &[]),
        ],
    )
    .unwrap();
    assert_eq!(library.observe()["D"].file, FileState::NotFile);
    assert!(library.open_native("D").is_err());
    assert!(library.open_native("B").is_err());
    assert_eq!(fs::read(dir.0.join("bad.morph")).unwrap(), b"not a project");
}

#[cfg(unix)]
#[test]
fn symlink_outside_root_is_diagnosed_not_opened() {
    let dir = TempDir::new();
    let outside = TempDir::new();
    let target = outside.0.join("outside.morph");
    fs::write(&target, b"private source").unwrap();
    std::os::unix::fs::symlink(target, dir.0.join("link.morph")).unwrap();
    let library = PartLibrary::new(&dir.0, vec![part("L", "link.morph", &[])]).unwrap();
    assert_eq!(library.observe()["L"].file, FileState::OutsideRoot);
    assert!(library.open_native("L").is_err());
}

#[test]
fn ten_thousand_instances_are_search_metadata_only_and_paged() {
    let dir = TempDir::new();
    let library = PartLibrary::new(&dir.0, vec![part("A", "a.step", &[])]).unwrap();
    let mut graph = Graph::default();
    let node = graph.add(NodeKind::Point, [0.0, 0.0]).unwrap();
    let index = ProjectSearch::build(
        &graph,
        Some(&library),
        (0..10_000).map(|id| SearchRecord {
            key: SearchKey::Instance(id),
            name: format!("Bolt {id}"),
            context: "Shared definition A".into(),
        }),
    )
    .unwrap();
    let page = index
        .search("bOLT shared", Some(SearchKind::Instance), 9990, 32, &|| {
            false
        })
        .unwrap();
    assert_eq!(page.total, 10_000);
    assert_eq!(page.hits.len(), 10);
    assert_eq!(page.hits[0].key, SearchKey::Instance(9990));
    assert_eq!(page.hits[9].key, SearchKey::Instance(9999));
    let parts = index
        .search(
            "部品 steel",
            Some(SearchKind::LibraryPart),
            0,
            20,
            &|| false,
        )
        .unwrap();
    assert_eq!(parts.total, 1);
    assert_eq!(parts.hits[0].key, SearchKey::LibraryPart("A".into()));
    let nodes = index
        .search("点", Some(SearchKind::Node), 0, 20, &|| false)
        .unwrap();
    assert_eq!(nodes.hits[0].key, SearchKey::Node(node));
    assert!(
        index
            .search("", None, 0, MAX_PAGE_SIZE + 1, &|| false)
            .is_err()
    );
    assert!(index.search("", None, 0, 1, &|| true).is_err());
}

#[test]
fn duplicate_search_keys_rejected_and_namespaces_are_separate() {
    let graph = Graph::default();
    let record = SearchRecord {
        key: SearchKey::Instance(1),
        name: "Bolt".into(),
        context: String::new(),
    };
    assert!(ProjectSearch::build(&graph, None, [record.clone(), record.clone()]).is_err());
    let object = SearchRecord {
        key: SearchKey::CadObject(1),
        ..record.clone()
    };
    let index = ProjectSearch::build(&graph, None, [record, object]).unwrap();
    assert_eq!(
        index.search("bolt", None, 0, 2, &|| false).unwrap().total,
        2
    );
}

#[test]
fn multiple_documents_keep_edits_and_copy_round_trip_separate() {
    use super::documents::DocumentWorkspace;

    let dir = TempDir::new();
    let first = Project::new("first", Graph::default());
    let second = Project::new("second", Graph::default());
    let a_path = dir.0.join("a.morph");
    persistence::save(&a_path, &first).unwrap();
    persistence::save(&dir.0.join("b.morph"), &second).unwrap();
    let original = fs::read(&a_path).unwrap();
    let library = PartLibrary::new(
        &dir.0,
        vec![
            part("A", "a.morph", &[]),
            part("alias", "a.morph", &[]),
            part("B", "b.morph", &[]),
        ],
    )
    .unwrap();
    let mut workspace = DocumentWorkspace::default();
    let a = workspace.open(&library, "A").unwrap();
    let b = workspace.open(&library, "B").unwrap();
    assert_ne!(a, b);
    assert_eq!(workspace.active(), Some(b));
    let edited = Project::new("edited", Graph::default());
    workspace.replace(a, 0, edited.clone()).unwrap();
    assert!(workspace.replace(a, 0, first.clone()).is_err());
    assert_eq!(workspace.open(&library, "alias").unwrap(), a);
    assert_eq!(workspace.active(), Some(a));
    assert_eq!(workspace.get(a).unwrap().project(), &edited);
    assert_eq!(workspace.get(b).unwrap().project(), &second);
    assert!(workspace.reload(a, 1, &library).is_err());
    assert!(workspace.close(a, 1, false).is_err());
    let copy = workspace.duplicate(a, 1).unwrap();
    assert_ne!(copy, a);
    assert!(workspace.get(copy).unwrap().source().is_none());
    workspace.replace(copy, 0, first.clone()).unwrap();
    let bytes = workspace.copy_bytes(copy, 1).unwrap();
    let copy_path = dir.0.join("copy.morph");
    persistence::save_bytes_atomic(&copy_path, &bytes).unwrap();
    assert_eq!(persistence::load(&copy_path).unwrap(), first);
    assert_eq!(workspace.get(a).unwrap().project(), &edited);
    assert_eq!(fs::read(a_path).unwrap(), original);
    workspace.close(copy, 1, true).unwrap();
    assert!(workspace.get(copy).is_none());
}

#[test]
fn relocated_missing_and_relinked_document_reload_is_explicit() {
    use super::documents::DocumentWorkspace;

    let dir = TempDir::new();
    let root = dir.0.join("old");
    let moved = dir.0.join("new");
    fs::create_dir(&root).unwrap();
    let initial = Project::new("initial", Graph::default());
    persistence::save(&root.join("a.morph"), &initial).unwrap();
    let mut library = PartLibrary::new(&root, vec![part("A", "a.morph", &[])]).unwrap();
    let mut workspace = DocumentWorkspace::default();
    let id = workspace.open(&library, "A").unwrap();
    fs::rename(&root, &moved).unwrap();
    library.rebase(&moved).unwrap();
    fs::rename(moved.join("a.morph"), moved.join("b.morph")).unwrap();
    assert!(workspace.reload(id, 0, &library).is_err());
    assert_eq!(workspace.get(id).unwrap().project(), &initial);
    assert_eq!(workspace.get(id).unwrap().revision(), 0);
    library.relink("A", "b.morph".into()).unwrap();
    fs::write(moved.join("b.morph"), b"corrupt").unwrap();
    assert!(workspace.reload(id, 0, &library).is_err());
    let updated = Project::new("updated", Graph::default());
    persistence::save(&moved.join("b.morph"), &updated).unwrap();
    assert_eq!(workspace.get(id).unwrap().project(), &initial);
    workspace.reload(id, 0, &library).unwrap();
    assert_eq!(workspace.get(id).unwrap().project(), &updated);
    assert_eq!(workspace.get(id).unwrap().revision(), 1);
    assert!(workspace.unlink(id, 0).is_err());
    workspace.unlink(id, 1).unwrap();
    assert!(workspace.get(id).unwrap().source().is_none());
    assert_eq!(workspace.get(id).unwrap().project(), &updated);
    assert!(workspace.reload(id, 2, &library).is_err());
    assert_eq!(persistence::load(&moved.join("b.morph")).unwrap(), updated);
}

#[test]
fn document_capacity_and_failed_edits_do_not_change_selection() {
    use super::documents::{DocumentWorkspace, MAX_OPEN_DOCUMENTS};

    let dir = TempDir::new();
    let project = Project::new("valid", Graph::default());
    persistence::save(&dir.0.join("a.morph"), &project).unwrap();
    let library = PartLibrary::new(&dir.0, vec![part("A", "a.morph", &[])]).unwrap();
    let mut workspace = DocumentWorkspace::default();
    let original = workspace.open(&library, "A").unwrap();
    let mut invalid = project.clone();
    invalid.zoom = f32::NAN;
    assert!(workspace.replace(original, 0, invalid).is_err());
    assert_eq!(workspace.get(original).unwrap().revision(), 0);
    for _ in 1..MAX_OPEN_DOCUMENTS {
        workspace.duplicate(original, 0).unwrap();
    }
    let active = workspace.active();
    assert!(workspace.duplicate(original, 0).is_err());
    assert_eq!(workspace.active(), active);
    assert_eq!(workspace.open(&library, "A").unwrap(), original);
    assert_eq!(workspace.active(), Some(original));
}
