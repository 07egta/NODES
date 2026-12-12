//! Confirmation for stale manual saves. The checked persistence API remains
//! the only writer; approval applies to exactly the revision shown.
use super::NodesApp;
use eframe::egui;
use nodes::persistence;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
enum Destination {
    Existing(Vec<u8>),
    Missing,
    Unavailable(String),
}

impl Destination {
    fn observe(path: &Path) -> Self {
        match std::fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_file() => {
                match persistence::load_with_bytes(path) {
                    Ok((_, bytes)) => Self::Existing(bytes),
                    Err(error) => Self::Unavailable(error),
                }
            }
            Ok(_) => Self::Unavailable("保存先が通常のファイルではありません。".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::Missing,
            Err(error) => Self::Unavailable(format!("保存先を確認できませんでした: {error}")),
        }
    }

    fn matches_source(&self, source: Option<&[u8]>) -> bool {
        matches!(self, Self::Existing(bytes) if source == Some(bytes.as_slice()))
    }
}

pub(super) struct Conflict {
    path: PathBuf,
    observed: Destination,
}

#[derive(Clone, Copy)]
enum Choice {
    Cancel,
    SaveAs,
    Overwrite,
}

impl Conflict {
    fn show(&self, ctx: &egui::Context) -> Option<Choice> {
        let modal = egui::Modal::new(egui::Id::new("project_save_conflict")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 64.0).clamp(260.0, 460.0));
            ui.heading("作品ファイルが外部で変更されました");
            ui.label(self.path.display().to_string());
            match &self.observed {
                Destination::Existing(_) => {
                    ui.label("開いた時または前回保存した時の内容と一致しません。");
                }
                Destination::Missing => {
                    ui.label("元の作品ファイルが削除または移動されています。");
                }
                Destination::Unavailable(reason) => {
                    ui.label("現在の作品を安全に確認できません。別名で保存してください。");
                    ui.label(reason);
                }
            }
            ui.label("取消または別名保存を選ぶと、元のファイルは変更されません。");
            ui.add_space(8.0);
            let mut choice = None;
            ui.horizontal_wrapped(|ui| {
                if ui.button("取消").clicked() {
                    choice = Some(Choice::Cancel);
                }
                if ui.button("別名で保存").clicked() {
                    choice = Some(Choice::SaveAs);
                }
                let label = match &self.observed {
                    Destination::Existing(_) => Some("確認して上書き"),
                    Destination::Missing => Some("確認して再作成"),
                    Destination::Unavailable(_) => None,
                };
                if let Some(label) = label
                    && ui.button(label).clicked()
                {
                    choice = Some(Choice::Overwrite);
                }
            });
            choice
        });
        modal
            .inner
            .or_else(|| modal.should_close().then_some(Choice::Cancel))
    }
}

impl NodesApp {
    /// Called only after a checked save to the current document failed. Ordinary
    /// I/O errors with unchanged source bytes keep the existing error handling.
    pub(super) fn capture_save_conflict(&mut self, path: &Path) -> bool {
        let observed = Destination::observe(path);
        if observed.matches_source(self.file_source_bytes.as_deref()) {
            return false;
        }
        self.save_conflict = Some(Conflict {
            path: path.to_owned(),
            observed,
        });
        true
    }

    pub(super) fn save_conflict_dialog(&mut self, ctx: &egui::Context) {
        if let Some(choice) = self
            .save_conflict
            .as_ref()
            .and_then(|conflict| conflict.show(ctx))
        {
            self.resolve_save_conflict(choice, ctx);
            ctx.request_repaint();
        }
    }

    fn resolve_save_conflict(&mut self, choice: Choice, ctx: &egui::Context) {
        let Some(mut conflict) = self.save_conflict.take() else {
            return;
        };
        match choice {
            Choice::Cancel => self.after_save = None,
            Choice::SaveAs => {
                // A pending departure is retained until a different save
                // succeeds or the existing picker is cancelled.
                self.save(true);
            }
            Choice::Overwrite => {
                if matches!(&conflict.observed, Destination::Unavailable(_)) {
                    self.after_save = None;
                    return;
                }
                let observed = Destination::observe(&conflict.path);
                if observed != conflict.observed {
                    // Approval of one revision is not approval of a later one.
                    conflict.observed = observed;
                    self.save_conflict = Some(conflict);
                    return;
                }
                let expected = match &observed {
                    Destination::Existing(bytes) => Some(bytes.as_slice()),
                    Destination::Missing => None,
                    Destination::Unavailable(_) => {
                        self.after_save = None;
                        return;
                    }
                };
                let result =
                    persistence::save_with_backup_checked(&conflict.path, &self.project, expected);
                if result.is_err() {
                    let latest = Destination::observe(&conflict.path);
                    if latest != observed {
                        conflict.observed = latest;
                        self.save_conflict = Some(conflict);
                        return;
                    }
                }
                if self.finish_save(conflict.path, result) {
                    if let Some(action) = self.after_save.take() {
                        self.perform(action, ctx);
                    }
                } else {
                    self.after_save = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::PendingAction;
    use nodes::{model::Graph, persistence::Project};
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            loop {
                let id = NEXT.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir().join(format!(
                    "nodes-save-confirm-{}-{now}-{id}",
                    std::process::id()
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(error) => panic!("fixture directory: {error}"),
                }
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct Fixture {
        root: Scratch,
        path: PathBuf,
        backup: PathBuf,
        source: Vec<u8>,
        previous: Vec<u8>,
        ctx: egui::Context,
        app: NodesApp,
    }

    fn project(name: &str) -> Project {
        Project::new(name, Graph::default())
    }

    impl Fixture {
        fn new() -> Self {
            let root = Scratch::new();
            let path = root.0.join("共同 作品.morph");
            persistence::save(&path, &project("previous")).unwrap();
            let previous = fs::read(&path).unwrap();
            persistence::save_with_backup(&path, &project("initial")).unwrap();
            let source = fs::read(&path).unwrap();
            let backup = root.0.join(".nodes-backups/共同 作品.morph/previous.morph");
            assert_eq!(fs::read(&backup).unwrap(), previous);
            let ctx = egui::Context::default();
            let cc = eframe::CreationContext::_new_kittest(ctx.clone());
            let mut app = NodesApp::new(&cc, Some(path.clone()), Some(root.0.join("unused.png")));
            app.project.name = "edited".into();
            app.dirty = true;
            Self {
                root,
                path,
                backup,
                source,
                previous,
                ctx,
                app,
            }
        }

        fn pending(&mut self) {
            assert!(!self.app.save(false));
            assert!(self.app.save_conflict.is_some());
            assert!(self.app.dirty);
            assert_eq!(self.app.project.name, "edited");
            assert_eq!(self.app.file_path.as_ref(), Some(&self.path));
            assert_eq!(self.app.file_source_bytes.as_ref(), Some(&self.source));
        }

        fn choose(&mut self, choice: Choice) {
            self.app.resolve_save_conflict(choice, &self.ctx);
        }
    }

    #[test]
    fn changed_deleted_and_atomically_replaced_sources_cancel_without_writes() {
        for operation in 0..3 {
            let mut f = Fixture::new();
            match operation {
                0 => {
                    let bytes = persistence::encode_normal_copy(&project("outside")).unwrap();
                    assert_eq!(bytes.len(), f.source.len());
                    fs::write(&f.path, bytes).unwrap();
                }
                1 => fs::remove_file(&f.path).unwrap(),
                _ => persistence::save(&f.path, &project("replacement")).unwrap(),
            }
            let external = fs::read(&f.path).ok();
            f.pending();
            // A repeated Ctrl+S cannot bypass the still-pending confirmation.
            assert!(!f.app.save(false));
            f.app.after_save = Some(PendingAction::New);
            f.choose(Choice::Cancel);
            assert!(f.app.save_conflict.is_none());
            assert!(f.app.after_save.is_none());
            assert!(f.app.dirty);
            assert_eq!(f.app.project.name, "edited");
            assert_eq!(f.app.file_path.as_ref(), Some(&f.path));
            assert_eq!(fs::read(&f.path).ok(), external);
            assert_eq!(fs::read(&f.backup).unwrap(), f.previous);
            f.pending();
        }
    }

    #[test]
    fn confirmation_applies_only_to_observed_revision_and_updates_baseline() {
        let mut f = Fixture::new();
        persistence::save(&f.path, &project("external one")).unwrap();
        f.pending();
        persistence::save(&f.path, &project("external two")).unwrap();
        let latest = fs::read(&f.path).unwrap();
        f.choose(Choice::Overwrite);
        assert!(f.app.save_conflict.is_some());
        assert_eq!(fs::read(&f.path).unwrap(), latest);
        assert_eq!(fs::read(&f.backup).unwrap(), f.previous);
        f.choose(Choice::Overwrite);
        assert!(f.app.save_conflict.is_none());
        assert!(!f.app.dirty);
        assert_eq!(persistence::load(&f.path).unwrap().name, "edited");
        assert_eq!(fs::read(&f.backup).unwrap(), latest);
        assert_eq!(
            f.app.file_source_bytes.as_ref(),
            Some(&fs::read(&f.path).unwrap())
        );
        f.app.project.name = "next".into();
        f.app.dirty = true;
        assert!(f.app.save(false));
        assert_eq!(persistence::load(&f.path).unwrap().name, "next");
    }

    #[test]
    fn deletion_requires_explicit_recreation_and_resumes_departure_only_on_success() {
        let mut f = Fixture::new();
        fs::remove_file(&f.path).unwrap();
        f.pending();
        assert!(!f.path.exists());
        f.app.after_save = Some(PendingAction::New);
        f.choose(Choice::Overwrite);
        assert_eq!(persistence::load(&f.path).unwrap().name, "edited");
        assert_eq!(fs::read(&f.backup).unwrap(), f.previous);
        assert!(f.app.file_path.is_none());
        assert!(f.app.file_source_bytes.is_none());
        assert!(f.app.after_save.is_none());
        assert!(!f.app.dirty);
    }

    #[test]
    fn invalid_replacement_can_only_be_kept_or_saved_under_another_name() {
        let mut f = Fixture::new();
        let external = b"not a valid .morph project";
        fs::write(&f.path, external).unwrap();
        f.pending();
        assert!(matches!(
            f.app.save_conflict.as_ref().map(|c| &c.observed),
            Some(Destination::Unavailable(_))
        ));
        f.choose(Choice::Overwrite);
        assert_eq!(fs::read(&f.path).unwrap(), external);
        assert!(f.app.dirty);
        f.pending();
        f.choose(Choice::SaveAs);
        assert!(f.app.file_picker.take().is_some());
        let copy = f.root.0.join("別名.morph");
        assert!(f.app.save_to(copy.clone()));
        assert_eq!(persistence::load(&copy).unwrap().name, "edited");
        assert_eq!(f.app.file_path.as_ref(), Some(&copy));
        assert_eq!(fs::read(&f.path).unwrap(), external);
        assert_eq!(fs::read(&f.backup).unwrap(), f.previous);
    }

    fn button_position(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(printed) if printed.galley.job.text == text => {
                Some(printed.pos + printed.galley.size() / 2.0)
            }
            egui::Shape::Vec(shapes) => {
                shapes.iter().find_map(|shape| button_position(shape, text))
            }
            _ => None,
        }
    }

    #[test]
    fn modal_cancel_button_and_escape_keep_external_revision() {
        for escape in [false, true] {
            let mut f = Fixture::new();
            persistence::save(&f.path, &project("external")).unwrap();
            let external = fs::read(&f.path).unwrap();
            f.pending();
            f.app.after_save = Some(PendingAction::New);
            let context = f.ctx.clone();
            let frame = |app: &mut NodesApp, time, events| {
                context.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800.0, 600.0),
                        )),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ctx| app.save_conflict_dialog(ctx),
                )
            };
            frame(&mut f.app, 0.0, vec![]);
            let output = frame(&mut f.app, 0.1, vec![]);
            assert!(f.app.save_conflict.is_some());
            if escape {
                frame(
                    &mut f.app,
                    0.2,
                    vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: Some(egui::Key::Escape),
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            } else {
                let pos = output
                    .shapes
                    .iter()
                    .find_map(|shape| button_position(&shape.shape, "取消"))
                    .expect("visible Cancel button");
                let click = |pressed| egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                };
                frame(
                    &mut f.app,
                    0.2,
                    vec![egui::Event::PointerMoved(pos), click(true)],
                );
                assert!(f.app.save_conflict.is_some());
                frame(&mut f.app, 0.3, vec![click(false)]);
            }
            assert!(f.app.save_conflict.is_none());
            assert!(f.app.after_save.is_none());
            assert!(f.app.dirty);
            assert_eq!(f.app.project.name, "edited");
            assert_eq!(fs::read(&f.path).unwrap(), external);
            assert_eq!(fs::read(&f.backup).unwrap(), f.previous);
        }
    }

    #[test]
    fn save_as_to_the_same_path_cannot_skip_current_revision_check() {
        let mut f = Fixture::new();
        persistence::save(&f.path, &project("other")).unwrap();
        let external = fs::read(&f.path).unwrap();
        assert!(!f.app.save_to(f.path.clone()));
        assert!(f.app.save_conflict.is_some());
        f.choose(Choice::SaveAs);
        assert!(f.app.file_picker.take().is_some());
        assert!(!f.app.save_to(f.path.clone()));
        assert!(f.app.save_conflict.is_some());
        assert_eq!(fs::read(&f.path).unwrap(), external);
    }

    #[test]
    fn deleted_source_alias_requires_explicit_recreation_even_via_save_as() {
        let mut f = Fixture::new();
        let subdirectory = f.root.0.join("sub");
        fs::create_dir(&subdirectory).unwrap();
        let alias = subdirectory.join("..").join(f.path.file_name().unwrap());
        assert_ne!(alias, f.path);
        assert_eq!(fs::read(&alias).unwrap(), f.source);

        fs::remove_file(&f.path).unwrap();
        assert!(!alias.exists());
        assert!(!f.app.save_to(alias.clone()));
        assert!(matches!(
            f.app.save_conflict.as_ref().map(|c| &c.observed),
            Some(Destination::Missing)
        ));
        f.choose(Choice::Cancel);
        assert!(!f.path.exists());
        assert!(f.app.dirty);
        assert_eq!(f.app.file_path.as_ref(), Some(&f.path));
        assert_eq!(fs::read(&f.backup).unwrap(), f.previous);

        assert!(!f.app.save_to(alias));
        f.choose(Choice::Overwrite);
        assert!(f.app.save_conflict.is_none());
        assert!(!f.app.dirty);
        assert_eq!(persistence::load(&f.path).unwrap().name, "edited");
        assert_eq!(fs::read(&f.backup).unwrap(), f.previous);
    }
}
