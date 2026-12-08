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
    assert!(slot.save_or_rotate(&legacy, &project("Next", 4.)).is_err());
    assert_eq!(slot.path(), path.as_path());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(
        persistence::list_recovery_paths(&legacy).unwrap(),
        vec![path]
    );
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
    assert!(slot.save_or_rotate(&legacy, &project("Third", 9.)).unwrap());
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
    assert!(slot.save_or_rotate(&legacy, &third).unwrap());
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

    assert!(slot.save_or_rotate(&legacy, &second).unwrap());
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
    assert!(first.save_or_rotate(&legacy, &project("A3", 6.)).unwrap());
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
    assert_eq!(fs::read(&damaged).unwrap(), b"interrupted payload");
    assert_eq!(fs::read(&original).unwrap(), original_bytes);
}


// Literal independent disk fixtures, not generated by the current v1 encoder.
// The v2 envelope follows #1118's tagged format; port 99 is intentionally
// unsupported. The v1 fixture has an unknown output declaration.
const UNKNOWN_V1: &[u8] = br#"{
  "schema_version":1,"name":"future ports",
  "graph":{"nodes":[{"id":0,"kind":"point","name":"P","position":[0,0],
    "params":{"x":2,"y":7,"z":19},"inputs":{},"preview":true,
    "future_outputs":[{"id":99,"name":"Retired"}]}],"next_id":1}
}"#;
const UNKNOWN_V2: &[u8] = br#"{
  "schema_version":2,"format":"nodes-port-graph",
  "project":{"schema_version":1,"name":"ordered wires","graph":{"nodes":[
    {"id":0,"kind":"point","name":"P","position":[0,0],
     "params":{"x":2,"y":7,"z":19},"inputs":{},"preview":true},
    {"id":1,"kind":"add","name":"A","position":[200,0],
     "params":{"a":0,"b":100},"inputs":{},"preview":true}],"next_id":2}},
  "wires":[{"from":{"node":0,"port":3},"to":1,"input":"a"},
           {"from":{"node":0,"port":99},"to":1,"input":"a"}]
}"#;

fn install_checksum_valid_payload(path: &std::path::Path, bytes: &[u8]) {
    // Independently calculate the documented on-disk FNV-1a checksum.
    let mut hash = 14695981039346656037_u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    fs::write(path, bytes).unwrap();
    fs::write(
        path.with_extension("morph.checksum"),
        format!("NODES-recovery-fnv1a64-v1\n{hash:016x}\n"),
    )
    .unwrap();
}

fn generation_files(path: &std::path::Path) -> [PathBuf; 4] {
    let fallback = path.with_file_name("previous.morph");
    [
        path.to_path_buf(),
        fallback.clone(),
        path.with_extension("morph.checksum"),
        fallback.with_extension("morph.checksum"),
    ]
}

#[test]
fn manual_save_cleanup_preserves_incompatible_generation_and_its_sibling() {
    for (bytes, diagnostic) in [
        (UNKNOWN_V1, "future_outputs"),
        (UNKNOWN_V2, "形式 v2"),
    ] {
        for index in 0..2 {
            let root = Scratch::new();
            let legacy = root.0.join("recovery.morph");
            let saved = root.0.join("manual.morph");
            let slot = RecoverySlot::new(&legacy).unwrap();
            slot.save(&project("First", 1.)).unwrap();
            slot.save(&project("Second", 2.)).unwrap();
            let paths = generation_files(slot.path());
            install_checksum_valid_payload(&paths[index], bytes);
            let before = paths.each_ref().map(|path| fs::read(path).unwrap());
            let error = persistence::load_recovery(&paths[index]).unwrap_err();
            assert!(error.contains(diagnostic), "{error}");
            // Same sequence as the GUI: manual save succeeds, cleanup follows.
            let edited = project("Manual", 3.);
            persistence::save(&saved, &edited).unwrap();
            let saved_bytes = fs::read(&saved).unwrap();
            let error = slot.clear().unwrap_err();
            assert!(error.contains("保持しました"), "{error}");
            for (path, expected) in paths.iter().zip(before) {
                assert_eq!(fs::read(path).unwrap(), expected);
            }
            assert_eq!(fs::read(&saved).unwrap(), saved_bytes);
            assert_eq!(persistence::load(&saved).unwrap(), edited);
            let candidates = persistence::list_recovery_paths(&legacy).unwrap();
            assert!(candidates.contains(&paths[0]));
            assert!(candidates.contains(&paths[1]));
        }
    }
}

#[test]
fn incompatible_checkpoint_rotates_without_decoding_or_rewriting_its_ports() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let mut slot = RecoverySlot::new(&legacy).unwrap();
    slot.save(&project("First", 1.)).unwrap();
    slot.save(&project("Second", 2.)).unwrap();
    let paths = generation_files(slot.path());
    install_checksum_valid_payload(&paths[0], UNKNOWN_V2);
    let before = paths.each_ref().map(|path| fs::read(path).unwrap());
    let next = project("Fresh", 3.);
    assert!(slot.save_or_rotate(&legacy, &next).unwrap());
    assert_ne!(slot.path(), paths[0].as_path());
    assert_eq!(persistence::load_recovery(slot.path()).unwrap(), next);
    slot.clear().unwrap();
    for (path, expected) in paths.iter().zip(before) {
        assert_eq!(fs::read(path).unwrap(), expected);
    }
}

#[test]
fn cleanup_rejects_orphan_metadata_and_preserves_the_other_generation() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let slot = RecoverySlot::new(&legacy).unwrap();
    slot.save(&project("First", 1.)).unwrap();
    slot.save(&project("Second", 2.)).unwrap();
    let paths = generation_files(slot.path());
    fs::remove_file(&paths[1]).unwrap();
    let preserved = [&paths[0], &paths[2], &paths[3]];
    let before = preserved.map(|path| fs::read(path).unwrap());
    assert!(slot.clear().unwrap_err().contains("チェックサムだけ"));
    for (path, expected) in preserved.into_iter().zip(before) {
        assert_eq!(fs::read(path).unwrap(), expected);
    }
    assert!(!paths[1].exists());
}

#[test]
fn cleanup_keeps_oversized_or_unchecksummed_checkpoint() {
    for oversized in [false, true] {
        let root = Scratch::new();
        let legacy = root.0.join("recovery.morph");
        let slot = RecoverySlot::new(&legacy).unwrap();
        slot.save(&project("First", 1.)).unwrap();
        slot.save(&project("Second", 2.)).unwrap();
        let paths = generation_files(slot.path());
        if oversized {
            File::options()
                .write(true)
                .open(&paths[1])
                .unwrap()
                .set_len(persistence::MAX_PROJECT_BYTES as u64 + 1)
                .unwrap();
        } else {
            fs::remove_file(&paths[3]).unwrap();
        }
        let before = paths.each_ref().map(|path| fs::read(path).ok());
        assert!(slot.clear().is_err());
        assert_eq!(paths.each_ref().map(|path| fs::read(path).ok()), before);
    }
}

#[test]
fn old_v1_recovery_restores_values_and_connection_into_a_fresh_copy() {
    let root = Scratch::new();
    let legacy = root.0.join("recovery.morph");
    let destination = root.0.join("restored.morph");
    let bytes = br#"{
      "schema_version":1,"name":"legacy",
      "graph":{"nodes":[
        {"id":0,"kind":"number","name":"N","position":[0,0],
         "params":{"value":5.0},"inputs":{},"preview":false},
        {"id":1,"kind":"divide","name":"D","position":[200,0],
         "params":{"a":1.0,"b":2.0},"inputs":{"a":0},"preview":false}],
        "next_id":2}
    }"#;
    fs::write(&legacy, bytes).unwrap();
    let restored = persistence::load_recovery(&legacy).unwrap();
    assert_eq!(restored.pan, [0., 0.]);
    assert_eq!(restored.zoom, 1.);
    assert_eq!(restored.graph.nodes[0].params["value"], 5.);
    assert_eq!(restored.graph.nodes[1].params["b"], 2.);
    assert_eq!(restored.graph.nodes[1].inputs["a"], 0);
    persistence::save_recovered_copy(&destination, &restored).unwrap();
    assert_eq!(persistence::load(&destination).unwrap(), restored);
    assert_eq!(fs::read(&legacy).unwrap(), bytes);
}
