//! Explicit, independent snapshot of the currently edited ordinary project.
use super::{FilePicker, FileTask, NodesApp, recovery_path, safe_name};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

impl NodesApp {
    pub(super) fn open_manual_backup_dialog(&mut self) {
        if self.file_picker.is_some()
            || self.confirm_action.is_some()
            || self.after_save.is_some()
            || !self.recovery.is_empty()
        {
            return;
        }
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        // Bound UTF-8 length and keep the fixed prefix before device names.
        let name: String = safe_name(&self.project.name).chars().take(45).collect();
        self.file_picker = Some(FilePicker::new(
            FileTask::ManualBackup,
            self.start_directory(),
            format!("backup-{timestamp}-{name}.morph"),
        ));
    }

    /// Unlike Save/Save As, this never updates the active path, clears the
    /// dirty flag, advances the autosave clock or deletes a recovery slot.
    pub(super) fn manual_backup_to(&mut self, destination: &Path) -> bool {
        if self.refuse_pending_open_overwrite(destination) {
            return false;
        }
        let protected = self
            .file_path
            .as_deref()
            .is_some_and(|source| same_destination(source, destination))
            || self.recovery_slot.as_ref().is_some_and(|slot| {
                same_destination(slot.path(), destination)
                    || same_destination(&slot.path().with_file_name("previous.morph"), destination)
            });
        if protected || managed_destination(destination) {
            self.notify(
                "元の作品や自動バックアップ・復旧先とは別の場所に保存してください。",
                true,
            );
            return false;
        }
        if !destination
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("morph"))
        {
            self.notify(
                "バックアップには .morph のファイル名を指定してください。",
                true,
            );
            return false;
        }
        match crate::typed_port_editor::publish_manual_backup(&self.project, destination) {
            Ok(()) => {
                self.notify(
                    format!(
                        "バックアップを作成しました: {}（編集中の作品はそのままです）",
                        destination.display()
                    ),
                    false,
                );
                true
            }
            Err(error) => {
                self.notify(
                    format!(
                        "バックアップを作成できませんでした。元の作品は変更していません: {error}"
                    ),
                    true,
                );
                false
            }
        }
    }
}

fn canonical_parent(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new(".")),
    )
    .ok()
}

/// A chosen save target must not occupy space reserved for managed rotation
/// or recovery, even when the chosen filename is not already occupied.
pub(super) fn managed_destination(destination: &Path) -> bool {
    let Some(parent) = canonical_parent(destination) else {
        return false;
    };
    if parent.components().any(|component| {
        component
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(".nodes-backups")
    }) {
        return true;
    }
    let Some(legacy) = recovery_path() else {
        return false;
    };
    let Some(root) = canonical_parent(&legacy) else {
        return false;
    };
    same_destination(&legacy, destination)
        || (parent.parent() == Some(root.as_path())
            && parent
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("recovery-")))
}

/// Existing aliases are also rejected by no-replace publication. Compare
/// canonical parents and names to avoid recreating a missing active file
/// through a relative path or an ordinary Windows case alias.
fn same_destination(source: &Path, destination: &Path) -> bool {
    if source == destination {
        return true;
    }
    let (Some(a), Some(b)) = (source.file_name(), destination.file_name()) else {
        return false;
    };
    let same_name = if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    };
    same_name
        && canonical_parent(source)
            .zip(canonical_parent(destination))
            .is_some_and(|(a, b)| a == b)
}

#[cfg(test)]
mod manual_backup_tests {
    use super::*;
    use eframe::egui;
    use nodes::model::{Graph, NodeKind};
    use nodes::persistence::{self, Project};
    use std::fs;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(label: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            // The clock alone is too coarse on Windows: parallel tests can read the same tick.
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let nonce = format!(
                "{nonce}-{}",
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            );
            let root = std::env::temp_dir().join(format!(
                "nodes-manual-backup-{label}-{}-{nonce}",
                std::process::id()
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

    #[test]
    fn manual_backup_keeps_source_history_dirty_and_recovery() {
        let root = Scratch::new("state");
        let source = root.0.join("作品.morph");
        let original = Project::new("保存済み", Graph::default());
        persistence::save(&source, &original).unwrap();
        let original_bytes = fs::read(&source).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut app = NodesApp::new(&cc, Some(source.clone()), Some(root.0.join("unused.png")));
        app.history.checkpoint(&original);
        app.project.name = "未保存の編集".into();
        app.project.graph.add(NodeKind::Number, [20., 30.]).unwrap();
        app.dirty = true;
        let snapshot = app.project.clone();
        let expected = persistence::encode_normal_copy(&snapshot).unwrap();
        let recovery = persistence::RecoverySlot::new(&root.0.join("recovery.morph")).unwrap();
        recovery.save(&original).unwrap();
        let recovery_path = recovery.path().to_path_buf();
        let recovery_bytes = fs::read(&recovery_path).unwrap();
        app.recovery_slot = Some(recovery);
        let last_autosave = app.last_autosave;
        let folder = root.0.join("控え");
        fs::create_dir(&folder).unwrap();
        let backup = folder.join("編集時点.morph");

        assert!(app.manual_backup_to(&backup));
        assert_eq!(fs::read(&backup).unwrap(), expected);
        assert_eq!(persistence::load(&backup).unwrap(), snapshot);
        assert!(app.toast.active().is_some_and(|toast| !toast.error));

        assert!(!app.manual_backup_to(&backup));
        assert!(app.toast.active().is_some_and(|toast| toast.error));
        assert!(!app.manual_backup_to(&source));
        assert!(!app.manual_backup_to(&recovery_path));
        assert!(!app.manual_backup_to(&folder.join("missing").join("copy.morph")));
        assert_eq!(fs::read(&backup).unwrap(), expected);
        assert_eq!(fs::read(&source).unwrap(), original_bytes);
        assert_eq!(fs::read(&recovery_path).unwrap(), recovery_bytes);
        assert_eq!(app.recovery_slot.as_ref().unwrap().path(), recovery_path);
        assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
        assert_eq!(app.project, snapshot);
        assert!(app.dirty);
        assert!(app.history.can_undo());
        assert_eq!(app.last_autosave, last_autosave);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        assert!(!root.0.join(".nodes-backups").exists());
    }

    #[test]
    fn manual_backup_untitled_and_invalid_project() {
        let root = Scratch::new("untitled");
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut app = NodesApp::new(&cc, None, Some(root.0.join("unused.png")));
        app.dirty = true;
        let snapshot = app.project.clone();
        let backup = root.0.join("控え.morph");
        assert!(app.manual_backup_to(&backup));
        assert_eq!(persistence::load(&backup).unwrap(), snapshot);
        assert!(app.file_path.is_none());
        assert!(app.dirty);

        app.project.schema_version = u32::MAX;
        let invalid = app.project.clone();
        let rejected = root.0.join("invalid.morph");
        assert!(!app.manual_backup_to(&rejected));
        assert_eq!(app.project, invalid);
        assert!(app.file_path.is_none());
        assert!(app.dirty);
        assert!(!rejected.exists());
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }

    #[test]
    fn manual_backup_cannot_recreate_missing_source_via_parent_alias() {
        let root = Scratch::new("source-alias");
        let source = root.0.join("source.morph");
        persistence::save(&source, &Project::new("元", Graph::default())).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut app = NodesApp::new(&cc, Some(source.clone()), Some(root.0.join("unused.png")));
        fs::remove_file(&source).unwrap();
        let folder = root.0.join("sub");
        fs::create_dir(&folder).unwrap();
        assert!(!app.manual_backup_to(&folder.join("..").join("source.morph")));
        #[cfg(windows)]
        assert!(!app.manual_backup_to(&root.0.join("SOURCE.MORPH")));
        assert!(!source.exists());
        assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
    }

    #[test]
    fn manual_backup_picker_acceptance_keeps_a_clean_document_and_managed_paths() {
        let root = Scratch::new("accept");
        let source = root.0.join("source.morph");
        let original = Project::new("元", Graph::default());
        persistence::save(&source, &original).unwrap();
        let original_bytes = fs::read(&source).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(source.clone()), Some(root.0.join("unused.png")));
        assert!(!app.dirty);
        let managed = root.0.join(".nodes-backups").join("source.morph");
        fs::create_dir_all(&managed).unwrap();
        let previous = managed.join("previous.morph");
        assert!(!app.manual_backup_to(&previous));
        assert!(!previous.exists());

        let backup = root.0.join("copy.morph");
        app.file_picker = Some(FilePicker::new(
            FileTask::ManualBackup,
            root.0.clone(),
            "copy.morph".into(),
        ));
        for events in [
            vec![],
            vec![],
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: Some(egui::Key::Enter),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.file_dialog(ctx),
            );
        }
        assert!(app.file_picker.is_none());
        assert_eq!(persistence::load(&backup).unwrap(), original);
        assert_eq!(fs::read(&source).unwrap(), original_bytes);
        assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
        assert!(!app.dirty);
        assert!(!app.history.can_undo());
        assert!(!previous.exists());
    }

    #[test]
    fn manual_backup_picker_is_discarded_when_document_is_replaced() {
        let root = Scratch::new("replace");
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, None, Some(root.0.join("unused.png")));
        app.file_picker = Some(FilePicker::new(
            FileTask::ManualBackup,
            root.0.clone(),
            "copy.morph".into(),
        ));
        app.replaced_document_this_frame = true;
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.file_dialog(ctx));
        assert!(app.file_picker.is_none());
        assert!(app.file_path.is_none());
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
    }

    #[test]
    fn manual_backup_picker_escape_does_not_publish_or_change_state() {
        let root = Scratch::new("cancel");
        let source = root.0.join("source.morph");
        persistence::save(&source, &Project::new("元", Graph::default())).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(source.clone()), Some(root.0.join("unused.png")));
        app.dirty = true;
        app.project.name = "未保存".into();
        let snapshot = app.project.clone();
        app.open_manual_backup_dialog();
        assert!(
            app.file_picker
                .as_ref()
                .is_some_and(|p| p.task == FileTask::ManualBackup)
        );
        for events in [
            vec![],
            vec![],
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.file_dialog(ctx),
            );
        }
        assert!(app.file_picker.is_none());
        assert!(app.dirty);
        assert_eq!(app.project, snapshot);
        assert_eq!(app.file_path.as_deref(), Some(source.as_path()));
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }
}
