//! New-document entry point; creation and departure remain owned by NodesApp.
use super::{NodesApp, PendingAction, WorkspaceMode, egui, theme};

const STARTS: [(&str, &str, Option<WorkspaceMode>); 3] = [
    (
        "空作品で開始",
        "現在の操作モードのまま、何もない作品を作成します。",
        None,
    ),
    (
        "通常CADで開始",
        "3Dビューを中心に開始します。独立した形状作成コマンドは統合待ちです。",
        Some(WorkspaceMode::Cad),
    ),
    (
        "ノードCADで開始",
        "ノードを配置・接続して形状を組み立てるキャンバスを開きます。",
        Some(WorkspaceMode::Nodes),
    ),
];

impl NodesApp {
    pub(super) fn open_new_project_dialog(&mut self) {
        self.palette_open = false;
        self.command_palette.close();
        self.template_open = false;
        self.new_project_open = true;
    }

    pub(super) fn new_project_dialog(&mut self, ctx: &egui::Context) {
        if !self.new_project_open {
            return;
        }
        // A competing file or native-window action retains its existing priority.
        if self.confirm_action.is_some()
            || !self.recovery.is_empty()
            || self.external_open_failure.is_some()
            || self.file_picker.is_some()
            || ctx.input(|i| i.viewport().close_requested() || !i.raw.dropped_files.is_empty())
        {
            self.new_project_open = false;
            return;
        }

        let viewport = ctx.content_rect();
        let width = (viewport.width() - 48.).clamp(160., 440.);
        let modal = egui::Modal::new(egui::Id::new("new_project_chooser")).show(ctx, |ui| {
            ui.set_width(width);
            ui.heading("新規作品を作成");
            ui.label("開始方法を選んでください。後から操作モードを切り替えられます。");
            ui.add_space(8.);
            let chosen = egui::ScrollArea::vertical()
                .id_salt("new_project_choices")
                .max_height((viewport.height() - 150.).max(64.))
                .show(ui, |ui| {
                    let mut choice = None;
                    for (label, description, mode) in STARTS {
                        let available = ui.available_width();
                        if ui
                            .add_sized([available, 32.], egui::Button::new(label))
                            .clicked()
                        {
                            choice = Some(match mode {
                                Some(mode) => PendingAction::NewInWorkspace(mode),
                                None => PendingAction::New,
                            });
                        }
                        ui.label(theme::small(description));
                        ui.add_space(8.);
                    }
                    choice
                })
                .inner;
            ui.separator();
            let cancel = ui.button("キャンセル").clicked();
            (chosen, cancel)
        });
        let (choice, cancel) = modal.inner;
        let escape = modal.is_top_modal
            && !modal.any_popup_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if cancel || escape {
            self.new_project_open = false;
        } else if let Some(action) = choice {
            // Keep the requested mode in PendingAction across Save As / Discard.
            // Merely choosing or cancelling never changes the old document's mode.
            self.request(action, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{EditTracker, document_changed};
    use crate::command_palette::CommandAction;
    use nodes::{
        model::{Graph, NodeKind},
        persistence::{self, Project},
    };
    use std::path::PathBuf;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    struct Harness {
        app: NodesApp,
        ctx: egui::Context,
        frame: eframe::Frame,
    }

    fn text_point(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(shape) if shape.galley.text() == text => {
                Some(shape.pos + shape.galley.size() * 0.5)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| text_point(shape, text)),
            _ => None,
        }
    }

    impl Harness {
        fn new() -> Self {
            let ctx = egui::Context::default();
            let cc = eframe::CreationContext::_new_kittest(ctx.clone());
            let app = NodesApp::new(&cc, None, Some(PathBuf::from("unused-new-project.png")));
            Self {
                app,
                ctx,
                frame: eframe::Frame::_new_kittest(),
            }
        }

        fn run(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            let Self { app, ctx, frame } = self;
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400., 900.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, frame),
            )
        }

        fn click(&mut self, label: &str) {
            let output = self.run(vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|s| text_point(&s.shape, label))
                .unwrap_or_else(|| panic!("missing button: {label}"));
            self.run(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.run(vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
        }

        fn escape(&mut self) {
            self.run(vec![]);
            for pressed in [true, false] {
                self.run(vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: Some(egui::Key::Escape),
                    modifiers: egui::Modifiers::NONE,
                    pressed,
                    repeat: false,
                }]);
            }
        }

        fn open_command(&mut self) {
            self.app
                .execute_command(CommandAction::NewProject, &self.ctx);
            self.run(vec![]);
            assert!(self.app.new_project_open);
        }

        fn edit(&mut self, dirty: bool) {
            self.app.history.checkpoint(&self.app.project);
            let id = self
                .app
                .project
                .graph
                .add(NodeKind::Number, [80., 80.])
                .unwrap();
            self.app.canvas.select_only(id);
            self.app.edits = EditTracker::new(&self.app.project);
            if !dirty {
                // Dirty state is derived from the saved baseline (#1590).
                self.app.saved_document = Some(self.app.project.clone());
            }
            self.app.dirty = dirty;
            self.app.last_autosave = Instant::now();
        }

        fn assert_new(&mut self, mode: WorkspaceMode) {
            self.run(vec![]);
            assert_eq!(self.app.workspace_mode, mode);
            assert_eq!(self.app.project.name, "新しい作品");
            assert_eq!(self.app.project.graph, Graph::default());
            assert!(self.app.file_path.is_none());
            assert!(self.app.canvas.selected.is_empty());
            assert!(!self.app.dirty);
            assert!(!self.app.history.can_undo());
            assert!(!self.app.history.can_redo());
            assert!(!self.app.new_project_open);
            assert!(self.app.confirm_action.is_none());
        }
    }

    #[test]
    fn all_three_choices_use_existing_new_document_path() {
        let mut h = Harness::new();
        h.app.switch_workspace(WorkspaceMode::Mixed);
        h.run(vec![]);
        // The visible File menu is an actual entry point, not a direct New call.
        h.edit(false);
        h.click("ファイル");
        h.click("新規作品…");
        assert!(h.app.new_project_open);
        h.click("空作品で開始");
        h.assert_new(WorkspaceMode::Mixed);

        for (label, mode) in [
            ("通常CADで開始", WorkspaceMode::Cad),
            ("ノードCADで開始", WorkspaceMode::Nodes),
        ] {
            h.edit(false);
            h.open_command();
            h.click(label);
            h.assert_new(mode);
        }
    }

    #[test]
    fn chooser_cancel_and_departure_cancel_preserve_current_document() {
        let mut h = Harness::new();
        h.app.switch_workspace(WorkspaceMode::Mixed);
        h.edit(true);
        let before = h.app.project.clone();
        let selected = h.app.canvas.selected.clone();
        h.open_command();
        h.click("キャンセル");
        assert!(!h.app.new_project_open);
        h.open_command();
        h.escape();
        assert!(!h.app.new_project_open);
        h.open_command();
        h.click("通常CADで開始");
        assert!(matches!(
            h.app.confirm_action.as_ref(),
            Some(PendingAction::NewInWorkspace(WorkspaceMode::Cad))
        ));
        assert_eq!(h.app.workspace_mode, WorkspaceMode::Mixed);
        h.click("戻る");
        assert!(h.app.confirm_action.is_none());
        assert!(!document_changed(&before, &h.app.project));
        assert_eq!(h.app.canvas.selected, selected);
        assert_eq!(h.app.workspace_mode, WorkspaceMode::Mixed);
        assert!(h.app.dirty && h.app.history.can_undo());

        h.open_command();
        h.click("通常CADで開始");
        h.click("保存せず進む");
        h.assert_new(WorkspaceMode::Cad);
    }

    #[test]
    fn save_then_start_nodes_saves_old_document_before_switching() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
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
        let root = Scratch(
            std::env::temp_dir().join(format!("nodes-new-project-{}-{nonce}", std::process::id())),
        );
        std::fs::create_dir(&root.0).unwrap();
        let path = root.0.join("編集中.morph");
        let mut h = Harness::new();
        h.app.switch_workspace(WorkspaceMode::Mixed);
        persistence::save(&path, &Project::new("旧作品", Graph::default())).unwrap();
        h.app.file_path = Some(path.clone());
        // Saving over the open file checks its source bytes (#1468).
        h.app.file_source_bytes = Some(persistence::load_with_bytes(&path).unwrap().1);
        h.edit(true);
        let before = h.app.project.clone();
        h.open_command();
        h.click("ノードCADで開始");
        assert_eq!(h.app.workspace_mode, WorkspaceMode::Mixed);
        h.click("保存して進む");
        h.assert_new(WorkspaceMode::Nodes);
        let saved = persistence::load(&path).unwrap();
        assert!(!document_changed(&before, &saved));
    }
}
