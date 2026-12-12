//! Manual v1 project-save failure matrix on the real filesystem.
//! Existing atomic writer / backup implementation only: no codec or recovery changes.
use nodes::model::Graph;
use nodes::persistence::{self, Project};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(1);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let nonce = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nodes-save-fault-matrix-{}-{nonce}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn document(name: &str) -> Project {
    Project::new(name, Graph::default())
}

fn stage_files(parent: &Path) -> Vec<PathBuf> {
    fs::read_dir(parent)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".morphlet-")
        })
        .collect()
}

fn assert_last_good(path: &Path, bytes: &[u8], expected: &Project) {
    assert_eq!(fs::read(path).unwrap(), bytes, "last good bytes changed");
    assert_eq!(&persistence::load(path).unwrap(), expected);
    assert!(
        stage_files(path.parent().unwrap()).is_empty(),
        "temporary file leaked"
    );
}

#[test]
fn destination_denial_keeps_last_good_and_retry_rotates_only_after_success() {
    let fixture = Scratch::new();
    let path = fixture.path("保存対象.morph");
    let first = document("first complete");
    let second = document("second complete");
    let third = document("retry complete");

    persistence::save_with_backup(&path, &first).unwrap();
    let first_bytes = fs::read(&path).unwrap();
    persistence::save_with_backup(&path, &second).unwrap();
    let second_bytes = fs::read(&path).unwrap();
    let backup = fixture.path(".nodes-backups/保存対象.morph/previous.morph");
    assert_eq!(fs::read(&backup).unwrap(), first_bytes);

    // Directory/special-file collision is a deterministic publication refusal on
    // Windows and Unix; no assumptions about elevated-user ACL permissions.
    let obstructed = fixture.path(".nodes-backups/保存対象.morph/previous.morph");
    fs::remove_file(&obstructed).unwrap();
    fs::create_dir(&obstructed).unwrap();

    assert!(persistence::save_with_backup(&path, &third).is_err());
    assert_last_good(&path, &second_bytes, &second);
    assert!(obstructed.is_dir(), "existing obstruction was modified");

    fs::remove_dir(&obstructed).unwrap();
    persistence::save_with_backup(&path, &third).unwrap();
    assert_eq!(persistence::load(&path).unwrap(), third);
    assert_eq!(fs::read(&backup).unwrap(), second_bytes);
    assert!(stage_files(&fixture.0).is_empty());
}

#[test]
fn readonly_destination_denial_preserves_document_and_prior_backup() {
    let fixture = Scratch::new();
    let path = fixture.path("readonly.morph");
    let first = document("first");
    let second = document("second");
    let attempted = document("never published");
    persistence::save_with_backup(&path, &first).unwrap();
    let first_bytes = fs::read(&path).unwrap();
    persistence::save_with_backup(&path, &second).unwrap();
    let second_bytes = fs::read(&path).unwrap();
    let backup = fixture.path(".nodes-backups/readonly.morph/previous.morph");
    assert_eq!(fs::read(&backup).unwrap(), first_bytes);

    let permissions = fs::metadata(&path).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&path, readonly).unwrap();
    let failure = persistence::save_with_backup(&path, &attempted);
    fs::set_permissions(&path, permissions).unwrap();
    assert!(failure.is_err(), "read-only target was replaced");
    assert_last_good(&path, &second_bytes, &second);
    assert_eq!(fs::read(&backup).unwrap(), first_bytes);

    persistence::save_with_backup(&path, &attempted).unwrap();
    assert_eq!(persistence::load(&path).unwrap(), attempted);
    assert_eq!(fs::read(&backup).unwrap(), second_bytes);
    assert!(stage_files(&fixture.0).is_empty());
}

#[test]
fn missing_parent_denial_never_creates_or_overwrites_existing_document() {
    let fixture = Scratch::new();
    let original = fixture.path("original.morph");
    let last_good = document("existing original");
    persistence::save_with_backup(&original, &last_good).unwrap();
    let original_bytes = fs::read(&original).unwrap();
    let missing = fixture.path("not-created/alternative.morph");
    assert!(persistence::save_with_backup(&missing, &document("unwritten")).is_err());
    assert!(!missing.exists());
    assert!(!missing.parent().unwrap().exists());
    assert_last_good(&original, &original_bytes, &last_good);
    fs::create_dir(missing.parent().unwrap()).unwrap();
    persistence::save_with_backup(&missing, &document("now saved")).unwrap();
    assert_eq!(persistence::load(&missing).unwrap().name, "now saved");
}

#[test]
fn readonly_previous_backup_keeps_both_generations_and_retry_is_safe() {
    let fixture = Scratch::new();
    let path = fixture.path("バックアップ保護.morph");
    let backup = fixture.path(".nodes-backups/バックアップ保護.morph/previous.morph");
    let first = document("first");
    let second = document("second");
    let third = document("third");

    persistence::save_with_backup(&path, &first).unwrap();
    let first_bytes = fs::read(&path).unwrap();
    persistence::save_with_backup(&path, &second).unwrap();
    let second_bytes = fs::read(&path).unwrap();
    assert_last_good(&backup, &first_bytes, &first);

    let permissions = fs::metadata(&backup).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&backup, readonly).unwrap();
    let failure = persistence::save_with_backup(&path, &third);
    fs::set_permissions(&backup, permissions).unwrap();

    assert!(failure.is_err(), "read-only previous backup was replaced");
    assert_last_good(&path, &second_bytes, &second);
    assert_last_good(&backup, &first_bytes, &first);

    persistence::save_with_backup(&path, &third).unwrap();
    assert_eq!(persistence::load(&path).unwrap(), third);
    assert_last_good(&backup, &second_bytes, &second);
    assert!(stage_files(&fixture.0).is_empty());
}
