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
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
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
    assert!(slot.save_rotating(&invalid).is_err());
    assert_eq!(slot.path(), damaged.as_path());
    assert_eq!(fs::read(&damaged).unwrap(), b"{damaged");
    assert_eq!(fs::read(&fallback).unwrap(), previous_bytes);

    assert!(slot.save_rotating(&third).unwrap());
    assert_ne!(slot.path(), damaged.as_path());
    assert_eq!(persistence::load_recovery(slot.path()).unwrap(), third);
    assert_eq!(persistence::load_recovery(&fallback).unwrap(), first);
    assert_eq!(fs::read(&damaged).unwrap(), b"{damaged");
    assert_eq!(fs::read(&fallback).unwrap(), previous_bytes);
    assert!(!slot.save_rotating(&third).unwrap());

    let restored = root.0.join("復元.morph");
    let loaded = persistence::load_recovery(slot.path()).unwrap();
    persistence::save_recovered_copy(&restored, &loaded).unwrap();
    assert_eq!(persistence::load(&restored).unwrap(), third);
    // A successful manual save clears this session's own abandoned
    // snapshots too (main's RecoverySlot contract); other sessions keep theirs.
    slot.clear().unwrap();
    assert!(!damaged.exists());
    assert!(!fallback.exists());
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
    assert!(slot.save_rotating(&project("Next", 4.)).is_err());
    assert_eq!(slot.path(), path.as_path());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(
        persistence::list_recovery_paths(&legacy).unwrap(),
        vec![path]
    );
}

#[test]
fn read_only_verified_fallback_rotates_when_changed_snapshot_replaces_it() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let mut slot = RecoverySlot::new(&legacy).unwrap();
    let first = project("First", 3.);
    let second = project("Second", 5.);
    let third = project("Third", 9.);
    let fourth = project("Fourth", 11.);
    slot.save(&first).unwrap();
    slot.save(&second).unwrap();
    let old_latest = slot.path().to_path_buf();
    let old_previous = old_latest.with_file_name("previous.morph");
    let old_files = [
        old_latest.clone(),
        old_previous.clone(),
        old_latest.with_extension("morph.checksum"),
        old_previous.with_extension("morph.checksum"),
    ];
    let before = old_files.each_ref().map(|path| fs::read(path).unwrap());
    let permissions = fs::metadata(&old_previous).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&old_previous, readonly).unwrap();

    let result = slot.save_rotating(&third);
    let preserved_readonly = fs::metadata(&old_previous)
        .unwrap()
        .permissions()
        .readonly();
    // Restore the attribute even if the rotation unexpectedly failed, so the
    // temporary fixture can always be cleaned up (especially on Windows).
    fs::set_permissions(&old_previous, permissions).unwrap();

    assert!(
        result.unwrap(),
        "the changed snapshot must move to a new slot"
    );
    assert!(
        preserved_readonly,
        "rotation must not rewrite the old fallback"
    );
    assert_ne!(slot.path(), old_latest.as_path());
    assert_eq!(persistence::load_recovery(&old_latest).unwrap(), second);
    assert_eq!(persistence::load_recovery(&old_previous).unwrap(), first);
    for (path, bytes) in old_files.iter().zip(before) {
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
    assert_eq!(persistence::load_recovery(slot.path()).unwrap(), third);

    let rotated = slot.path().to_path_buf();
    assert!(!slot.save_rotating(&fourth).unwrap());
    assert_eq!(slot.path(), rotated.as_path());
    assert_eq!(persistence::load_recovery(slot.path()).unwrap(), fourth);
    assert_eq!(
        persistence::load_recovery(&rotated.with_file_name("previous.morph")).unwrap(),
        third
    );
    let candidates = persistence::list_recovery_paths(&legacy).unwrap();
    assert!(candidates.contains(&old_latest));
    assert!(candidates.contains(&old_previous));
    assert!(candidates.contains(&rotated));
    slot.clear().unwrap();
    for path in old_files {
        assert!(!path.exists());
    }
    assert!(!rotated.exists());
}

#[test]
fn explicit_clear_removes_preserved_read_only_fallback_pair_after_rotation() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let mut slot = RecoverySlot::new(&legacy).unwrap();
    let first = project("First", 3.);
    let second = project("Second", 5.);
    let third = project("Third", 9.);
    slot.save(&first).unwrap();
    slot.save(&second).unwrap();
    let old_latest = slot.path().to_path_buf();
    let old_previous = old_latest.with_file_name("previous.morph");
    let old_previous_checksum = old_previous.with_extension("morph.checksum");
    let permissions = fs::metadata(&old_previous).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&old_previous, readonly).unwrap();

    assert!(slot.save_rotating(&third).unwrap());
    assert_ne!(slot.path(), old_latest.as_path());
    // Rotation preserves the old read-only pair until explicit cleanup.
    assert!(old_latest.exists());
    assert!(old_previous_checksum.exists());
    assert!(
        fs::metadata(&old_previous)
            .unwrap()
            .permissions()
            .readonly()
    );
    assert_eq!(persistence::load_recovery(&old_previous).unwrap(), first);

    let old_directory = old_latest.parent().unwrap().to_path_buf();
    let rotated_directory = slot.path().parent().unwrap().to_path_buf();
    let result = slot.clear();
    // Even if the cleanup assertion below fails, restore the attribute so the
    // temporary fixture can be cleaned up on Windows.
    if old_previous.exists() {
        fs::set_permissions(&old_previous, permissions).unwrap();
    }

    assert!(
        result.is_ok(),
        "explicit clear must remove the read-only verified pair: {result:?}"
    );
    assert!(!old_latest.exists());
    assert!(!old_previous.exists());
    assert!(!old_previous_checksum.exists());
    assert!(!old_directory.exists());
    assert!(!rotated_directory.exists());
    assert!(
        persistence::list_recovery_paths(&legacy)
            .unwrap()
            .is_empty()
    );
}

#[cfg(windows)]
#[test]
fn explicit_clear_preserves_locked_read_only_fallback_pair_and_attribute() {
    use std::os::windows::fs::OpenOptionsExt;

    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let mut slot = RecoverySlot::new(&legacy).unwrap();
    let first = project("First", 3.);
    let second = project("Second", 5.);
    let third = project("Third", 9.);
    slot.save(&first).unwrap();
    slot.save(&second).unwrap();
    let old_latest = slot.path().to_path_buf();
    let old_previous = old_latest.with_file_name("previous.morph");
    let old_previous_checksum = old_previous.with_extension("morph.checksum");
    let permissions = fs::metadata(&old_previous).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&old_previous, readonly).unwrap();
    assert!(slot.save_rotating(&third).unwrap());

    let old_bytes = fs::read(&old_previous).unwrap();
    let old_checksum = fs::read(&old_previous_checksum).unwrap();
    // Permit reads and attribute updates, but deny deletion/replacement.
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0x0000_0003) // FILE_SHARE_READ | FILE_SHARE_WRITE
        .open(&old_previous)
        .unwrap();
    let result = slot.clear();
    drop(lock);
    let still_readonly = fs::metadata(&old_previous)
        .unwrap()
        .permissions()
        .readonly();
    let preserved = (
        fs::read(&old_previous).unwrap(),
        fs::read(&old_previous_checksum).unwrap(),
    );
    fs::set_permissions(&old_previous, permissions).unwrap();

    assert!(
        result.is_err(),
        "a locked read-only fallback cannot be safely removed"
    );
    assert!(
        still_readonly,
        "failed cleanup must restore the read-only attribute"
    );
    assert_eq!(preserved.0, old_bytes);
    assert_eq!(preserved.1, old_checksum);
    assert_eq!(persistence::load_recovery(&old_previous).unwrap(), first);
    assert!(
        persistence::list_recovery_paths(&legacy)
            .unwrap()
            .contains(&old_previous)
    );
}

#[test]
fn unchanged_snapshot_keeps_slot_with_read_only_verified_fallback() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let mut slot = RecoverySlot::new(&legacy).unwrap();
    let first = project("First", 3.);
    let second = project("Second", 5.);
    slot.save(&first).unwrap();
    slot.save(&second).unwrap();
    let old_latest = slot.path().to_path_buf();
    let old_previous = old_latest.with_file_name("previous.morph");
    let latest_bytes = fs::read(&old_latest).unwrap();
    let previous_bytes = fs::read(&old_previous).unwrap();
    let permissions = fs::metadata(&old_previous).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&old_previous, readonly).unwrap();

    let result = slot.save_rotating(&second);
    let preserved_readonly = fs::metadata(&old_previous)
        .unwrap()
        .permissions()
        .readonly();
    fs::set_permissions(&old_previous, permissions).unwrap();

    assert!(
        !result.unwrap(),
        "unchanged snapshot does not replace the fallback"
    );
    assert!(preserved_readonly);
    assert_eq!(slot.path(), old_latest.as_path());
    assert_eq!(fs::read(&old_latest).unwrap(), latest_bytes);
    assert_eq!(fs::read(&old_previous).unwrap(), previous_bytes);
    assert_eq!(persistence::load_recovery(&old_latest).unwrap(), second);
    assert_eq!(persistence::load_recovery(&old_previous).unwrap(), first);
    slot.clear().unwrap();
}

#[cfg(unix)]
#[test]
fn read_only_fallback_symlink_is_not_followed_or_rotated() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let mut slot = RecoverySlot::new(&legacy).unwrap();
    let first = project("First", 3.);
    let second = project("Second", 5.);
    let third = project("Third", 9.);
    slot.save(&first).unwrap();
    slot.save(&second).unwrap();
    let current = slot.path().to_path_buf();
    let fallback = current.with_file_name("previous.morph");
    let target = root.0.join("readonly-target.morph");
    let first_bytes = fs::read(&fallback).unwrap();
    fs::rename(&fallback, &target).unwrap();
    let permissions = fs::metadata(&target).unwrap().permissions();
    let mut readonly = permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&target, readonly).unwrap();
    std::os::unix::fs::symlink(&target, &fallback).unwrap();

    let result = slot.save_rotating(&third);
    fs::set_permissions(&target, permissions).unwrap();

    assert!(result.is_err());
    assert_eq!(slot.path(), current.as_path());
    assert_eq!(fs::read(&target).unwrap(), first_bytes);
    assert_eq!(persistence::load_recovery(&current).unwrap(), second);
    assert!(
        fs::symlink_metadata(&fallback)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    slot.clear().unwrap();
    assert!(fs::symlink_metadata(&fallback).is_err());
    assert!(target.exists());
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
    let result = persistence::save_recovered_copy(&PathBuf::from(path), &project(&name, 3.));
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
    let codes = [first.wait().unwrap().code(), second.wait().unwrap().code()];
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

#[test]
fn checksum_rejects_valid_json_corruption_and_keeps_fallback() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let mut slot = RecoverySlot::new(&legacy).unwrap();
    let first = project("First", 3.);
    let second = project("Second", 5.);
    slot.save(&first).unwrap();
    slot.save(&second).unwrap();
    let path = slot.path().to_path_buf();
    let fallback = path.with_file_name("previous.morph");
    let checksum = path.with_extension("morph.checksum");
    let metadata = fs::read(&checksum).unwrap();
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("Second", "Seccnd");
    fs::write(&path, &text).unwrap();
    assert_eq!(persistence::load(&path).unwrap().name, "Seccnd");
    assert!(persistence::load_recovery(&path).is_err());
    assert_eq!(persistence::load_recovery(&fallback).unwrap(), first);
    assert!(slot.save_rotating(&project("Third", 9.)).unwrap());
    assert_ne!(slot.path(), path.as_path());
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    assert_eq!(fs::read(&checksum).unwrap(), metadata);
}

#[test]
fn interrupted_checksum_publication_keeps_old_payload_readable() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let slot = RecoverySlot::new(&legacy).unwrap();
    let first = project("First", 3.);
    slot.save(&first).unwrap();
    let path = slot.path();
    let bytes = fs::read(path).unwrap();
    // Independent FNV-1a reference with an intentionally different pending digest.
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in &bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    let checksum = path.with_extension("morph.checksum");
    let record = format!("NODES-recovery-fnv1a64-v1\n{hash:016x}\n0000000000000000\n");
    fs::write(&checksum, record).unwrap();
    assert_eq!(persistence::load_recovery(path).unwrap(), first);
    fs::remove_file(checksum).unwrap();
    assert!(persistence::load_recovery(path).is_err());
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn repeated_checkpoints_keep_two_generations_and_show_diff() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let slot = RecoverySlot::new(&legacy).unwrap();
    let mut previous = project("Revision 0", 0.);
    slot.save(&previous).unwrap();
    let fallback = slot.path().with_file_name("previous.morph");
    for index in 1..=128 {
        let next = project(&format!("Revision {index}"), f64::from(index));
        slot.save(&next).unwrap();
        assert_eq!(persistence::load_recovery(slot.path()).unwrap(), next);
        assert_eq!(persistence::load_recovery(&fallback).unwrap(), previous);
        let before = fs::read(&fallback).unwrap();
        slot.save(&next).unwrap();
        assert_eq!(fs::read(&fallback).unwrap(), before);
        previous = next;
    }
    assert_eq!(
        fs::read_dir(slot.path().parent().unwrap()).unwrap().count(),
        4
    );
    let summary = persistence::recovery_comparison_label(slot.path()).unwrap();
    assert!(summary.contains("チェックサム確認済み"));
    assert!(summary.contains("変更 1"));
    assert!(summary.contains("元作品との比較ではありません"));
    slot.clear().unwrap();
    assert!(
        persistence::list_recovery_paths(&legacy)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn damaged_previous_generation_is_not_overwritten_by_next_checkpoint() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let mut slot = RecoverySlot::new(&legacy).unwrap();
    let first = project("First", 3.);
    let second = project("Second", 5.);
    let third = project("Third", 9.);
    slot.save(&first).unwrap();
    slot.save(&second).unwrap();
    let current = slot.path().to_path_buf();
    let fallback = current.with_file_name("previous.morph");
    let altered = fs::read_to_string(&fallback)
        .unwrap()
        .replace("First", "F1rst");
    fs::write(&fallback, &altered).unwrap();
    assert!(persistence::load_recovery(&fallback).is_err());
    let current_bytes = fs::read(&current).unwrap();
    assert!(slot.save_rotating(&third).unwrap());
    assert_eq!(persistence::load_recovery(slot.path()).unwrap(), third);
    assert_eq!(fs::read(&current).unwrap(), current_bytes);
    assert_eq!(fs::read_to_string(&fallback).unwrap(), altered);
}

#[test]
fn unchanged_snapshot_does_not_conceal_damaged_fallback() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let mut slot = RecoverySlot::new(&legacy).unwrap();
    let first = project("First", 3.);
    let second = project("Second", 5.);
    slot.save(&first).unwrap();
    slot.save(&second).unwrap();
    let current = slot.path().to_path_buf();
    let fallback = current.with_file_name("previous.morph");
    let metadata = fallback.with_extension("morph.checksum");
    let current_bytes = fs::read(&current).unwrap();
    let metadata_bytes = fs::read(&metadata).unwrap();
    fs::write(&fallback, b"broken backup").unwrap();

    assert!(slot.save_rotating(&second).unwrap());
    assert_ne!(slot.path(), current.as_path());
    assert_eq!(persistence::load_recovery(slot.path()).unwrap(), second);
    assert_eq!(fs::read(&current).unwrap(), current_bytes);
    assert_eq!(fs::read(&fallback).unwrap(), b"broken backup");
    assert_eq!(fs::read(&metadata).unwrap(), metadata_bytes);
}

#[test]
fn independent_sessions_save_rotate_and_clear_without_clobbering() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let original = root.0.join("original.morph");
    persistence::save(&original, &project("Original", 1.)).unwrap();
    let original_bytes = fs::read(&original).unwrap();
    let mut first = RecoverySlot::new(&legacy).unwrap();
    let second = RecoverySlot::new(&legacy).unwrap();
    assert_ne!(first.path(), second.path());
    first.save(&project("A1", 2.)).unwrap();
    second.save(&project("B1", 3.)).unwrap();
    first.save(&project("A2", 4.)).unwrap();
    second.save(&project("B2", 5.)).unwrap();

    let second_path = second.path().to_path_buf();
    let second_previous = second_path.with_file_name("previous.morph");
    let second_files = [
        second_path.clone(),
        second_previous.clone(),
        second_path.with_extension("morph.checksum"),
        second_previous.with_extension("morph.checksum"),
    ];
    let before = second_files.each_ref().map(|path| fs::read(path).unwrap());
    let damaged = first.path().to_path_buf();
    fs::write(&damaged, b"interrupted payload").unwrap();
    assert!(first.save_rotating(&project("A3", 6.)).unwrap());
    first.clear().unwrap();

    for (path, bytes) in second_files.iter().zip(before) {
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
    assert_eq!(
        persistence::load_recovery(&second_path).unwrap(),
        project("B2", 5.)
    );
    assert_eq!(
        persistence::load_recovery(&second_previous).unwrap(),
        project("B1", 3.)
    );
    // The first session's own abandoned snapshot is removed by its clear.
    assert!(!damaged.exists());
    assert_eq!(fs::read(&original).unwrap(), original_bytes);
}
