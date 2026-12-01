use nodes::model::{Graph, NodeKind};
use nodes::persistence::{self, Project, RecoverySlot};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nodes-backup-staging-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn project(label: &str) -> Project {
    Project::new(label, Graph::default())
}

fn oversized_but_valid_project() -> Project {
    let mut graph = Graph::default();
    let payload = format!("{}1", "// linked worksheet revision\n".repeat(265));
    for index in 0..1150 {
        let id = graph
            .add(
                NodeKind::Script,
                [(index % 20) as f32 * 200., (index / 20) as f32 * 100.],
            )
            .unwrap();
        graph.node_mut(id).unwrap().script = payload.clone();
    }
    let result = Project::new("C: large edited project", graph);
    result.validate().unwrap();
    result
}

fn assert_no_staging_files(path: &Path) {
    assert!(fs::read_dir(path).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".morphlet-")
    }));
}

#[test]
fn rejected_manual_save_keeps_both_current_and_previous_bytes() {
    let temp = Dir::new();
    let path = temp.0.join("設計.morph");
    let backup = temp.0.join(".nodes-backups/設計.morph/previous.morph");
    persistence::save_with_backup(&path, &project("A")).unwrap();
    let a = fs::read(&path).unwrap();
    persistence::save_with_backup(&path, &project("B")).unwrap();
    let b = fs::read(&path).unwrap();
    assert_eq!(fs::read(&backup).unwrap(), a);

    let error = persistence::save_with_backup(&path, &oversized_but_valid_project()).unwrap_err();
    assert!(error.contains("8 MB"), "{error}");
    assert_eq!(fs::read(&path).unwrap(), b);
    assert_eq!(fs::read(&backup).unwrap(), a);
    assert_no_staging_files(&temp.0);

    persistence::save_with_backup(&path, &project("compact C")).unwrap();
    assert_eq!(persistence::load(&path).unwrap().name, "compact C");
    assert_eq!(fs::read(&backup).unwrap(), b);
}

#[test]
fn rejected_autosave_keeps_both_current_and_previous_checkpoints() {
    let temp = Dir::new();
    let slot = RecoverySlot::new(&temp.0.join("legacy.morph")).unwrap();
    let fallback = slot.path().with_file_name("previous.morph");
    slot.save(&project("A")).unwrap();
    let a = fs::read(slot.path()).unwrap();
    slot.save(&project("B")).unwrap();
    let b = fs::read(slot.path()).unwrap();
    assert_eq!(fs::read(&fallback).unwrap(), a);

    let error = slot.save(&oversized_but_valid_project()).unwrap_err();
    assert!(error.contains("8 MB"), "{error}");
    assert_eq!(fs::read(slot.path()).unwrap(), b);
    assert_eq!(fs::read(&fallback).unwrap(), a);
    assert_no_staging_files(slot.path().parent().unwrap());

    slot.save(&project("compact C")).unwrap();
    assert_eq!(persistence::load(slot.path()).unwrap().name, "compact C");
    assert_eq!(fs::read(fallback).unwrap(), b);
}

#[test]
fn backup_publication_failure_still_blocks_replacement_and_cleans_staging() {
    let temp = Dir::new();
    let path = temp.0.join("existing.morph");
    let backup = temp.0.join(".nodes-backups/existing.morph/previous.morph");
    persistence::save_with_backup(&path, &project("B")).unwrap();
    let b = fs::read(&path).unwrap();
    fs::create_dir_all(&backup).unwrap();
    assert!(persistence::save_with_backup(&path, &project("C")).is_err());
    assert_eq!(fs::read(&path).unwrap(), b);
    assert!(backup.is_dir());
    assert_no_staging_files(&temp.0);

    let slot = RecoverySlot::new(&temp.0.join("legacy.morph")).unwrap();
    slot.save(&project("B")).unwrap();
    let b = fs::read(slot.path()).unwrap();
    let fallback = slot.path().with_file_name("previous.morph");
    fs::create_dir(&fallback).unwrap();
    assert!(slot.save(&project("C")).is_err());
    assert_eq!(fs::read(slot.path()).unwrap(), b);
    assert!(fallback.is_dir());
    assert_no_staging_files(slot.path().parent().unwrap());
}
