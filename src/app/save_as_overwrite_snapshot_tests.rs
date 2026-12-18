//! Exact disk witness for an ordinary Save As overwrite confirmation.
use super::*;
use std::{
    fs,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "nodes-save-as-overwrite-{}-{now}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn key(key: egui::Key, pressed: bool) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        modifiers: egui::Modifiers::NONE,
        pressed,
        repeat: false,
    }
}

fn has_text(output: &egui::FullOutput, label: &str) -> bool {
    fn find(shape: &egui::Shape, label: &str) -> bool {
        match shape {
            egui::Shape::Text(text) => text.galley.text() == label,
            egui::Shape::Vec(children) => children.iter().any(|shape| find(shape, label)),
            _ => false,
        }
    }
    output.shapes.iter().any(|shape| find(&shape.shape, label))
}

#[test]
fn ordinary_save_as_refuses_destination_changed_while_overwrite_prompt_is_open() {
    let temporary = Scratch::new();
    // First prove the same real modal accepts an unchanged destination. The
    // changed branch may then fail only at the intended disk integrity check.
    for externally_changed in [false, true] {
        let root = temporary.0.join(if externally_changed {
            "changed"
        } else {
            "control"
        });
        fs::create_dir(&root).unwrap();
        let source = root.join("編集中.morph");
        let destination = root.join("既存の保存先.morph");
        let original = Project::new("元の作品", Graph::default());
        persistence::save(&source, &original).unwrap();
        let source_bytes = fs::read(&source).unwrap();

        let original_destination = Project::new("version-A", Graph::default());
        let external_destination = Project::new("version-B", Graph::default());
        persistence::save(&destination, &original_destination).unwrap();
        let shown_bytes = fs::read(&destination).unwrap();
        let replacement = persistence::encode_normal_copy(&external_destination).unwrap();
        assert_ne!(shown_bytes, replacement);
        assert_eq!(shown_bytes.len(), replacement.len());

        let previous = root.join(".nodes-backups/既存の保存先.morph/previous.morph");
        fs::create_dir_all(previous.parent().unwrap()).unwrap();
        let sentinel =
            persistence::encode_normal_copy(&Project::new("以前の保存先", Graph::default()))
                .unwrap();
        fs::write(&previous, &sentinel).unwrap();

        let context = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(context.clone());
        // Screenshot mode keeps recent-project history nonpersistent; drive
        // the actual picker/save route only, not periodic app autosave.
        let mut app = NodesApp::new_with_recovery_path(
            &cc,
            Some(source.clone()),
            Some(root.join("unused.png")),
            None,
        );
        // Do not let an unrelated startup toast hide the save outcome.
        app.toast = Default::default();
        app.history.checkpoint(&original);
        app.project.graph.add(NodeKind::Number, [44., 55.]).unwrap();
        app.refresh_dirty();
        let edited = app.project.clone();
        let undo_before = (app.history.can_undo(), app.history.can_redo());
        assert!(app.dirty && undo_before.0);
        app.file_picker = Some(FilePicker::new(
            FileTask::Save,
            root.clone(),
            "既存の保存先.morph".into(),
        ));
        let frame = |app: &mut NodesApp, events| {
            context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100., 720.),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| app.file_dialog(ctx),
            )
        };

        let _ = frame(&mut app, vec![]);
        let filename = context
            .memory(|memory| memory.focused())
            .expect("ordinary Save As must focus filename initially");
        assert!(egui::TextEdit::load_state(&context, filename).is_some());
        let _ = frame(&mut app, vec![key(egui::Key::Enter, true)]);
        let prompt = frame(&mut app, vec![key(egui::Key::Enter, false)]);
        assert!(
            has_text(&prompt, "このファイルの内容を置き換えますか？"),
            "actual overwrite confirmation must be on screen before the fixture changes the target"
        );
        assert!(has_text(&prompt, "上書きする"));
        assert_eq!(fs::read(&destination).unwrap(), shown_bytes);
        assert_eq!(fs::read(&previous).unwrap(), sentinel);
        let back_button = context.memory(|memory| memory.focused()).unwrap();
        assert_ne!(back_button, filename, "overwrite initially focuses Back");

        if externally_changed {
            fs::write(&destination, &replacement).unwrap();
        }
        assert!(
            app.file_picker
                .as_ref()
                .is_some_and(|p| p.task == FileTask::Save)
        );

        // The only next focusable item after the overwrite Back button is
        // the Overwrite button. Tab and Space drive that real widget without
        // inferring a click position from the painted Japanese text.
        let _ = frame(&mut app, vec![key(egui::Key::Tab, true)]);
        let _ = frame(&mut app, vec![key(egui::Key::Tab, false)]);
        let action = context.memory(|memory| memory.focused()).unwrap();
        assert_ne!(action, back_button, "Tab must leave Back before committing");
        let _ = frame(&mut app, vec![key(egui::Key::Space, true)]);
        let _ = frame(&mut app, vec![key(egui::Key::Space, false)]);

        assert_eq!(fs::read(&source).unwrap(), source_bytes);
        if externally_changed {
            assert!(
                app.file_picker.is_none(),
                "stale-target attempt must dispatch the real overwrite button, not stay pending"
            );
            let toast = app
                .toast
                .active()
                .expect("dispatched stale overwrite must surface a conflict");
            assert!(
                toast.error && toast.message.contains("保存競合"),
                "stale overwrite must explain its conflict, got: {}",
                toast.message
            );
            assert!(
                fs::read(&destination).unwrap() == replacement,
                "stale ordinary Save As replaced the newly written destination"
            );
            assert_eq!(fs::read(&previous).unwrap(), sentinel);
            assert_eq!(app.file_path.as_ref(), Some(&source));
            assert_eq!(app.project, edited);
            assert!(app.dirty);
            assert_eq!(
                (app.history.can_undo(), app.history.can_redo()),
                undo_before
            );
        } else {
            assert_eq!(
                app.file_path.as_ref(),
                Some(&destination),
                "unchanged control must submit the same real overwrite action"
            );
            assert!(!app.dirty);
            assert_eq!(persistence::load(&destination).unwrap(), edited);
            assert_eq!(fs::read(&previous).unwrap(), shown_bytes);
        }
    }
}

#[test]
fn ordinary_save_as_cannot_replace_a_newly_occupied_destination() {
    let temporary = Scratch::new();
    let destination = temporary.0.join("新規保存先.morph");
    let context = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(context.clone());
    let mut app =
        NodesApp::new_with_recovery_path(&cc, None, Some(temporary.0.join("unused.png")), None);
    app.project = Project::new("保存する作品", Graph::default());
    app.project.graph.add(NodeKind::Number, [44., 55.]).unwrap();
    app.refresh_dirty();
    assert!(app.dirty);
    app.after_save = Some(PendingAction::Exit);

    let mut picker = FilePicker::new(
        FileTask::Save,
        temporary.0.clone(),
        "新規保存先.morph".into(),
    );
    let mut picked = None;
    for events in [vec![], vec![key(egui::Key::Enter, true)]] {
        let _ = context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100., 720.),
                )),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| picked = picker.show(ctx),
        );
    }
    let Some(PickerEvent::SaveChosen(path, expectation)) = picked else {
        panic!("real picker did not authorize the initially unused path");
    };
    assert_eq!(path, destination);
    assert!(matches!(expectation, SaveDestination::Unused));
    assert!(!path.exists());

    // Model the external file arriving after the picker chose the name but
    // before the app invokes its real completion handler.
    let arrived = Project::new("先に保存された作品", Graph::default());
    persistence::save(&path, &arrived).unwrap();
    let bytes = fs::read(&path).unwrap();
    app.finish_save_picker(path, &expectation, &context);

    assert_eq!(fs::read(&destination).unwrap(), bytes);
    assert!(!temporary.0.join(".nodes-backups").exists());
    assert!(app.dirty && app.file_path.is_none() && !app.allow_close);
    assert!(matches!(app.confirm_action, Some(PendingAction::Exit)));
    assert!(app.after_save.is_none());
}

#[test]
fn current_document_requires_its_loaded_revision_even_if_destination_consent_is_fresh() {
    let scratch = Scratch::new();
    let current = scratch.0.join("編集中.morph");
    let first = Project::new("version-A", Graph::default());
    let later = Project::new("version-B", Graph::default());
    let first_bytes = persistence::encode_normal_copy(&first).unwrap();
    let later_bytes = persistence::encode_normal_copy(&later).unwrap();
    assert_ne!(first_bytes, later_bytes);
    assert_eq!(first_bytes.len(), later_bytes.len());
    fs::write(&current, &first_bytes).unwrap();
    let previous = scratch.0.join(".nodes-backups/編集中.morph/previous.morph");
    fs::create_dir_all(previous.parent().unwrap()).unwrap();
    let sentinel =
        persistence::encode_normal_copy(&Project::new("以前の作品", Graph::default())).unwrap();
    fs::write(&previous, &sentinel).unwrap();
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new_with_recovery_path(
        &cc,
        Some(current.clone()),
        Some(scratch.0.join("unused.png")),
        None,
    );
    assert_eq!(
        app.file_source_bytes.as_deref(),
        Some(first_bytes.as_slice())
    );
    app.project.graph.add(NodeKind::Number, [44., 55.]).unwrap();
    app.refresh_dirty();
    let edited = app.project.clone();
    assert!(app.dirty);
    fs::write(&current, &later_bytes).unwrap();
    app.toast = Default::default();
    app.after_save = Some(PendingAction::Exit);
    // This revision is the one the picker would confirm right now. It must
    // not override the independently enforced editor-origin byte check.
    app.finish_save_picker(
        current.clone(),
        &SaveDestination::Confirmed(later_bytes.clone()),
        &ctx,
    );
    assert_eq!(fs::read(&current).unwrap(), later_bytes);
    assert_eq!(fs::read(&previous).unwrap(), sentinel);
    assert_eq!(app.project, edited);
    assert!(app.dirty && !app.allow_close && app.after_save.is_none());
    assert!(matches!(&app.confirm_action, Some(PendingAction::Exit)));
    let toast = app
        .toast
        .active()
        .expect("editor revision conflict must be explained");
    assert!(toast.error && toast.message.contains("編集中の作品と一致しません"));
}
