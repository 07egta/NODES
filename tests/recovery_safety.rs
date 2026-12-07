use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::persistence::{self, Project, RecoverySlot};
use std::fs::{self, File, FileTimes};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nodes-recovery-safety-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn project(name: &str, x: f64) -> Project {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Point, [12., 34.]).unwrap();
    graph
        .bake_node(id, &Tree::single(Value::Point([x, 7., 11.])))
        .unwrap();
    Project::new(name, graph)
}

#[test]
fn damaged_slot_is_retained_and_new_snapshot_restores_baked_geometry() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let mut slot = RecoverySlot::new(&legacy).unwrap();
    let first = project("First", 3.);
    let second = project("Second", 5.);
    let third = project("Third", 9.);
    slot.save(&first).unwrap();
    slot.save(&second).unwrap();
    let damaged = slot.path().to_path_buf();
    let fallback = damaged.with_file_name("previous.morph");
    let previous_bytes = fs::read(&fallback).unwrap();
    fs::write(&damaged, b"{damaged").unwrap();

    // A failed new snapshot must not switch the active slot.
    let mut invalid = third.clone();
    invalid.zoom = f32::NAN;
    assert!(slot.save_or_rotate(&legacy, &invalid).is_err());
    assert_eq!(slot.path(), damaged.as_path());
    assert_eq!(fs::read(&damaged).unwrap(), b"{damaged");
    assert_eq!(fs::read(&fallback).unwrap(), previous_bytes);

    assert!(slot.save_or_rotate(&legacy, &third).unwrap());
    assert_ne!(slot.path(), damaged.as_path());
    assert_eq!(persistence::load_recovery(slot.path()).unwrap(), third);
    assert_eq!(persistence::load_recovery(&fallback).unwrap(), first);
    assert_eq!(fs::read(&damaged).unwrap(), b"{damaged");
    assert_eq!(fs::read(&fallback).unwrap(), previous_bytes);
    assert!(!slot.save_or_rotate(&legacy, &third).unwrap());

    let restored = root.0.join("復元.morph");
    let loaded = persistence::load_recovery(slot.path()).unwrap();
    persistence::save_recovered_copy(&restored, &loaded).unwrap();
    assert_eq!(persistence::load(&restored).unwrap(), third);
    slot.clear().unwrap();
    assert_eq!(fs::read(&damaged).unwrap(), b"{damaged");
    assert_eq!(fs::read(&fallback).unwrap(), previous_bytes);
}

#[test]
fn storage_error_does_not_abandon_a_valid_slot() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let mut slot = RecoverySlot::new(&legacy).unwrap();
    slot.save(&project("Last good", 3.)).unwrap();
    let path = slot.path().to_path_buf();
    let bytes = fs::read(&path).unwrap();
    fs::create_dir(path.with_file_name("previous.morph")).unwrap();
    assert!(
        slot.save_or_rotate(&legacy, &project("Next", 4.))
            .is_err()
    );
    assert_eq!(slot.path(), path.as_path());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(persistence::list_recovery_paths(&legacy).unwrap(), vec![path]);
}

#[test]
fn older_recovery_is_marked_but_remains_selectable() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let old = project("Old", 1.);
    persistence::save(&legacy, &old).unwrap();
    // 2020-02-29 12:34:56 UTC, independently fixed leap-day fixture.
    let modified = UNIX_EPOCH + Duration::from_secs(1_582_979_696);
    File::options()
        .write(true)
        .open(&legacy)
        .unwrap()
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    let now = modified + Duration::from_secs(8 * 86_400);
    assert_eq!(
        persistence::recovery_time_label(&legacy, now),
        "2020-02-29 12:34:56 UTC · 7日以上前"
    );
    assert_eq!(
        persistence::list_recovery_paths(&legacy).unwrap(),
        vec![legacy.clone()]
    );
    assert_eq!(persistence::load_recovery(&legacy).unwrap(), old);
}

#[test]
fn competing_recovery_copy_child() {
    let Some(path) = std::env::var_os("NODES_TEST_RECOVERY_COPY_TARGET") else {
        return;
    };
    let name = std::env::var("NODES_TEST_RECOVERY_COPY_NAME").unwrap();
    let result = persistence::save_recovered_copy(
        &PathBuf::from(path),
        &project(&name, 3.),
    );
    std::process::exit(if result.is_ok() { 73 } else { 74 });
}

#[test]
fn two_processes_cannot_overwrite_a_recovery_destination() {
    let root = Scratch::new();
    let original = root.0.join("original.morph");
    let snapshot = root.0.join("recovery.morph");
    let destination = root.0.join("restored.morph");
    persistence::save(&original, &project("Original", 1.)).unwrap();
    persistence::save(&snapshot, &project("Snapshot", 2.)).unwrap();
    let original_bytes = fs::read(&original).unwrap();
    let recovery_bytes = fs::read(&snapshot).unwrap();
    let spawn = |name: &str| {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "competing_recovery_copy_child"])
            .env("NODES_TEST_RECOVERY_COPY_TARGET", &destination)
            .env("NODES_TEST_RECOVERY_COPY_NAME", name)
            .spawn()
            .unwrap()
    };
    let mut first = spawn("First");
    let mut second = spawn("Second");
    let codes = [
        first.wait().unwrap().code(),
        second.wait().unwrap().code(),
    ];
    let winner = match codes {
        [Some(73), Some(74)] => "First",
        [Some(74), Some(73)] => "Second",
        _ => panic!("expected exactly one winner, got {codes:?}"),
    };
    assert_eq!(
        persistence::load(&destination).unwrap(),
        project(winner, 3.)
    );
    assert_eq!(fs::read(&original).unwrap(), original_bytes);
    assert_eq!(fs::read(&snapshot).unwrap(), recovery_bytes);
    assert!(persistence::save_recovered_copy(&original, &project("Third", 4.)).is_err());
    assert_eq!(fs::read(&original).unwrap(), original_bytes);
}

#[cfg(unix)]
#[test]
fn substituted_symlink_is_not_a_recovery_candidate_or_restore_destination() {
    let root = Scratch::new();
    let original = root.0.join("original.morph");
    let link = root.0.join("recovery.morph");
    persistence::save(&original, &project("Original", 1.)).unwrap();
    let bytes = fs::read(&original).unwrap();
    std::os::unix::fs::symlink(&original, &link).unwrap();
    assert!(persistence::list_recovery_paths(&link).unwrap().is_empty());
    assert!(persistence::load_recovery(&link).is_err());
    assert!(persistence::save_recovered_copy(&link, &project("Other", 2.)).is_err());
    assert_eq!(fs::read(&original).unwrap(), bytes);
}
