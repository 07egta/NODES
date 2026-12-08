//! Fault injection at the eframe shutdown boundary, without a GPU or user profile writes.
use super::*;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = (0..32)
            .find_map(|attempt| {
                let path = std::env::temp_dir().join(format!(
                    "nodes-runtime-recovery-{}-{stamp}-{attempt}",
                    std::process::id()
                ));
                match std::fs::create_dir(&path) {
                    Ok(()) => Some(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
                    Err(error) => panic!("cannot create fixture: {error}"),
                }
            })
            .expect("unique fixture directory");
        Self(root)
    }

    fn legacy(&self) -> PathBuf {
        self.0.join("recovery.morph")
    }

    fn app(&self) -> NodesApp {
        let current = self.0.join("original.morph");
        persistence::save(&current, &Project::new("original", Graph::default())).unwrap();
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut app = NodesApp::new(&cc, Some(current), None);
        app.last_autosave = Instant::now();
        assert!(!app.dirty);
        assert!(!app.allow_close);
        app
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn lost_renderer_exit_saves_latest_dirty_document_before_autosave_deadline() {
    let root = Scratch::new();
    let mut app = root.app();
    let original = app.file_path.clone().unwrap();
    let original_bytes = std::fs::read(&original).unwrap();
    let slot = persistence::RecoverySlot::new(&root.legacy()).unwrap();
    slot.save(&app.project).unwrap();
    let latest = slot.path().to_owned();
    app.recovery_slot = Some(slot);
    app.project.name = "最新の未保存作品".into();
    app.dirty = true;
    app.last_autosave = Instant::now();

    // Inject an unexpected renderer shutdown without any usable GL context.
    // This is the actual application callback, not a simulated driver reset.
    eframe::App::on_exit(&mut app, None);

    assert_eq!(persistence::load(&latest).unwrap(), app.project);
    assert_eq!(
        persistence::load(&latest.with_file_name("previous.morph"))
            .unwrap()
            .name,
        "original"
    );
    assert_eq!(std::fs::read(&original).unwrap(), original_bytes);
    assert_eq!(app.file_path.as_deref(), Some(original.as_path()));
    assert!(app.dirty);
}

#[test]
fn unexpected_exit_before_first_autosave_allocates_a_discoverable_recovery_slot() {
    let root = Scratch::new();
    let mut app = root.app();
    app.project.name = "first edit".into();
    app.dirty = true;
    assert!(app.recovery_slot.is_none());
    assert!(
        app.recover_on_unexpected_exit(|| Some(root.legacy()))
            .unwrap()
    );
    let paths = persistence::list_recovery_paths(&root.legacy()).unwrap();
    assert_eq!(paths.len(), 1);
    assert_eq!(persistence::load(&paths[0]).unwrap(), app.project);
}

#[test]
fn clean_and_explicit_discard_exit_do_not_create_recovery() {
    let root = Scratch::new();
    let mut app = root.app();
    assert!(
        !app.recover_on_unexpected_exit(|| panic!("clean exit must not resolve recovery path"))
            .unwrap()
    );
    app.project.name = "discard".into();
    app.dirty = true;
    app.allow_close = true;
    assert!(
        !app.recover_on_unexpected_exit(|| panic!("explicit exit must not resolve recovery path"))
            .unwrap()
    );
    assert!(app.recovery_slot.is_none());
    assert!(
        persistence::list_recovery_paths(&root.legacy())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn unavailable_recovery_destination_is_a_single_error_and_preserves_manual_save() {
    let root = Scratch::new();
    let mut app = root.app();
    let original = app.file_path.clone().unwrap();
    let original_bytes = std::fs::read(&original).unwrap();
    app.project.name = "unsaved".into();
    app.dirty = true;
    let mut calls = 0;
    let result = app.recover_on_unexpected_exit(|| {
        calls += 1;
        None
    });
    assert!(result.is_err());
    assert_eq!(calls, 1);
    assert!(app.recovery_slot.is_none());
    assert_eq!(std::fs::read(original).unwrap(), original_bytes);
    assert!(app.dirty);
}

#[test]
fn failed_exit_snapshot_does_not_replace_existing_recovery_or_manual_file() {
    let root = Scratch::new();
    let mut app = root.app();
    let original = app.file_path.clone().unwrap();
    let original_bytes = std::fs::read(&original).unwrap();
    let slot = persistence::RecoverySlot::new(&root.legacy()).unwrap();
    slot.save(&app.project).unwrap();
    app.project.name = "second".into();
    slot.save(&app.project).unwrap();
    let latest = slot.path().to_owned();
    let previous = latest.with_file_name("previous.morph");
    let previous_bytes = std::fs::read(&previous).unwrap();
    // Corrupt latest snapshot to inject the existing writer's refusal.
    let sentinel = b"corrupt recovery evidence";
    std::fs::write(&latest, sentinel).unwrap();
    app.recovery_slot = Some(slot);
    app.project.name = "third".into();
    app.dirty = true;

    eframe::App::on_exit(&mut app, None);

    assert_eq!(std::fs::read(&latest).unwrap(), sentinel);
    assert_eq!(std::fs::read(&previous).unwrap(), previous_bytes);
    assert_eq!(std::fs::read(original).unwrap(), original_bytes);
    assert!(app.dirty);
}
