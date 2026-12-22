//! Real-update coverage for focused Rhai Script drafts.
use super::*;
use egui::{Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};

const BEFORE: &str = "a * 2";
const AFTER: &str = "a * 3";
const OUTSIDE: &str = "a * 9";

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("nodes-{label}-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Fixture {
    ctx: egui::Context,
    app: NodesApp,
    scratch: Scratch,
    path: PathBuf,
    id: NodeId,
    kind: NodeKind,
}

impl Fixture {
    fn new(label: &str) -> Self {
        Self::new_kind(label, NodeKind::Script)
    }

    fn new_kind(label: &str, kind: NodeKind) -> Self {
        let scratch = Scratch::new(label);
        let path = scratch.0.join("script.morph");
        let mut graph = Graph::default();
        let id = graph.add(kind, [0., 0.]).unwrap();
        graph.node_mut(id).unwrap().script = BEFORE.into();
        persistence::save(&path, &Project::new("Script draft", graph)).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(path.clone()), Some(scratch.0.join("unused.png")));
        app.show_workspace = true;
        app.show_inspector = true;
        app.canvas.select_only(id);
        let mut fixture = Self {
            ctx,
            app,
            scratch,
            path,
            id,
            kind,
        };
        fixture.run(vec![], false);
        fixture
    }

    fn run(&mut self, events: Vec<Event>, close: bool) -> FullOutput {
        self.run_with_drops(events, close, Vec::new())
    }

    fn run_with_drops(
        &mut self,
        events: Vec<Event>,
        close: bool,
        drops: Vec<PathBuf>,
    ) -> FullOutput {
        self.app.last_autosave = Instant::now();
        let mut input = RawInput {
            focused: true,
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(2200., 1400.),
            )),
            events,
            dropped_files: drops
                .into_iter()
                .map(|path| egui::DroppedFile {
                    path: Some(path),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        if close {
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .events
                .push(egui::ViewportEvent::Close);
        }
        let mut frame = eframe::Frame::_new_kittest();
        self.ctx.run(input, |ctx| {
            eframe::App::update(&mut self.app, ctx, &mut frame);
        })
    }

    fn script(&self) -> &str {
        self.script_at(self.id)
    }

    fn script_at(&self, id: NodeId) -> &str {
        &self.app.project.graph.node(id).unwrap().script
    }

    fn select(&mut self, id: NodeId) {
        self.app.canvas.select_only(id);
        self.run(vec![], false);
    }

    fn focus_editor(&mut self) {
        self.focus_editor_of(self.id);
    }

    fn focus_editor_of(&mut self, id: NodeId) {
        let widget = match self.kind {
            NodeKind::Script => crate::script_ui::rendered_script_widget_id(&self.ctx, id),
            _ => crate::gcode_ui::rendered_script_widget_id(&self.ctx, id),
        }
        .expect("the script editor must be rendered");
        self.ctx.memory_mut(|memory| memory.request_focus(widget));
        self.run(vec![], false);
        assert_eq!(self.ctx.memory(|memory| memory.focused()), Some(widget));
    }

    fn draft_text(&self) -> Option<String> {
        self.draft_text_at(self.id)
    }

    fn draft_text_at(&self, id: NodeId) -> Option<String> {
        match self.kind {
            NodeKind::Script => crate::script_ui::draft_text(&self.ctx, id),
            _ => crate::gcode_ui::draft_text(&self.ctx, id),
        }
    }

    fn add_script_node(&mut self, script: &str) -> NodeId {
        let id = self.app.project.graph.add(self.kind, [200., 0.]).unwrap();
        self.app.project.graph.node_mut(id).unwrap().script = script.into();
        // Fixture setup is not a user edit: keep the next frame from recording
        // this insertion as a stray history checkpoint ahead of the test's.
        self.app.edits = EditTracker::new(&self.app.project);
        id
    }

    fn write_same_id_copy(&self, file_name: &str, name: &str) -> PathBuf {
        let copy = self.scratch.0.join(file_name);
        let mut graph = Graph::default();
        let id = graph.add(self.kind, [0., 0.]).unwrap();
        assert_eq!(id, self.id);
        graph.node_mut(id).unwrap().script = BEFORE.into();
        persistence::save(&copy, &Project::new(name, graph)).unwrap();
        copy
    }

    fn assert_no_stale_draft_dialog(&mut self) {
        let painted = self.run(vec![], false);
        for title in [
            "上限を超えた未適用の下書きがあります",
            "未適用の下書きが残っています",
            "履歴を移動すると未適用の下書きが失われます",
            "削除すると未適用の下書きが失われます",
        ] {
            assert!(
                find_text(&painted, title).is_none(),
                "stale dialog after replacement: {title}"
            );
        }
    }

    /// A changed draft whose base no longer matches the saved source: it can
    /// never be applied, so a departure must not drop it without a decision.
    fn make_unappliable_draft(&mut self) {
        self.focus_editor();
        self.paste(AFTER);
        assert_eq!(self.draft_text().as_deref(), Some(AFTER));
        // Stop rendering the editor so it cannot retire the stale buffer the
        // way an in-view base change does.
        self.app.canvas.selected.clear();
        self.run(vec![], false);
        self.app.project.graph.node_mut(self.id).unwrap().script = OUTSIDE.into();
        // Keep the document itself clean so only the draft decision is tested:
        // fixture setup is not a user edit (see `add_script_node`).
        self.app.saved_document = Some(self.app.project.clone());
        self.app.edits = EditTracker::new(&self.app.project);
        self.run(vec![], false);
        assert_eq!(self.draft_text().as_deref(), Some(AFTER));
        assert_eq!(self.script(), OUTSIDE);
    }

    fn make_unappliable_and_oversized_drafts(&mut self) -> NodeId {
        let oversized_id = self.add_script_node(BEFORE);
        self.make_unappliable_draft();
        let oversized = "あ".repeat(3000);
        self.select(oversized_id);
        self.focus_editor_of(oversized_id);
        self.paste(&oversized);
        assert_eq!(self.draft_text_at(self.id).as_deref(), Some(AFTER));
        assert_eq!(
            self.draft_text_at(oversized_id).as_deref(),
            Some(oversized.as_str())
        );
        oversized_id
    }

    fn checkpoint_with_script(&mut self, id: NodeId, script: &str) {
        let mut previous = self.app.project.clone();
        previous.graph.node_mut(id).unwrap().script = script.into();
        self.app.history.checkpoint_owned(previous);
    }

    fn app_undo(&mut self) {
        let ctx = self.ctx.clone();
        let _ = ctx.run(RawInput::default(), |ctx| self.app.undo(ctx));
    }

    fn app_redo(&mut self) {
        let ctx = self.ctx.clone();
        let _ = ctx.run(RawInput::default(), |ctx| self.app.redo(ctx));
    }

    fn app_delete_selected(&mut self) {
        let ctx = self.ctx.clone();
        let _ = ctx.run(RawInput::default(), |ctx| self.app.delete_selected(ctx));
    }

    fn app_delete_node(&mut self, clicked: NodeId) {
        let ctx = self.ctx.clone();
        let _ = ctx.run(RawInput::default(), |ctx| {
            self.app.delete_nodes(Some(clicked), ctx)
        });
    }

    fn rendered_widget_id_at(&self, id: NodeId) -> Option<egui::Id> {
        match self.kind {
            NodeKind::Script => crate::script_ui::rendered_script_widget_id(&self.ctx, id),
            _ => crate::gcode_ui::rendered_script_widget_id(&self.ctx, id),
        }
    }

    fn paste(&mut self, text: &str) {
        let key = |key, modifiers| Event::Key {
            key,
            physical_key: Some(key),
            modifiers,
            pressed: true,
            repeat: false,
        };
        self.run(
            vec![
                key(egui::Key::A, Modifiers::COMMAND | Modifiers::CTRL),
                Event::Paste(text.into()),
            ],
            false,
        );
    }

    fn click_text(&mut self, label: &str) -> FullOutput {
        self.click_text_with_drops(label, Vec::new())
    }

    fn click_text_with_drops(&mut self, label: &str, drops: Vec<PathBuf>) -> FullOutput {
        self.run(vec![], false);
        let painted = self.run(vec![], false);
        let pos = find_text(&painted, label).expect("visible confirmation button");
        self.run(vec![Event::PointerMoved(pos)], false);
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
            pressed,
        };
        self.run(vec![button(true)], false);
        self.run_with_drops(vec![button(false)], false, drops)
    }
}

fn same_pending_action(actual: &PendingAction, expected: &PendingAction) -> bool {
    match (actual, expected) {
        (PendingAction::New, PendingAction::New) | (PendingAction::Exit, PendingAction::Exit) => {
            true
        }
        (PendingAction::Open(actual), PendingAction::Open(expected)) => actual == expected,
        _ => false,
    }
}

fn save_key() -> Event {
    Event::Key {
        key: egui::Key::S,
        physical_key: Some(egui::Key::S),
        modifiers: Modifiers::COMMAND,
        pressed: true,
        repeat: false,
    }
}

fn undo_key() -> Event {
    Event::Key {
        key: egui::Key::Z,
        physical_key: Some(egui::Key::Z),
        modifiers: Modifiers::COMMAND | Modifiers::CTRL,
        pressed: true,
        repeat: false,
    }
}

fn saved_script(f: &Fixture) -> String {
    persistence::load(&f.path)
        .unwrap()
        .graph
        .node(f.id)
        .unwrap()
        .script
        .clone()
}

fn find_text(output: &FullOutput, label: &str) -> Option<Pos2> {
    fn find(shape: &Shape, clip: Rect, label: &str) -> Option<Pos2> {
        match shape {
            Shape::Text(text) if text.galley.text() == label => {
                let point = text.visual_bounding_rect().center();
                clip.contains(point).then_some(point)
            }
            Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, clip, label)),
            _ => None,
        }
    }
    output
        .shapes
        .iter()
        .rev()
        .find_map(|shape| find(&shape.shape, shape.clip_rect, label))
}

fn has_command(output: &FullOutput, cancel: bool) -> bool {
    output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .is_some_and(|viewport| {
            viewport.commands.iter().any(|command| {
                if cancel {
                    matches!(command, egui::ViewportCommand::CancelClose)
                } else {
                    matches!(command, egui::ViewportCommand::Close)
                }
            })
        })
}

#[test]
fn focused_script_save_writes_draft_and_disk_reopen_sees_it() {
    let mut f = Fixture::new("nodes-rhai-save");
    f.focus_editor();
    f.paste(AFTER);
    assert_eq!(f.script(), BEFORE);
    assert_eq!(
        crate::script_ui::draft_text(&f.ctx, f.id).as_deref(),
        Some(AFTER)
    );

    f.run(
        vec![Event::Key {
            key: egui::Key::S,
            physical_key: Some(egui::Key::S),
            modifiers: Modifiers::COMMAND,
            pressed: true,
            repeat: false,
        }],
        false,
    );
    assert_eq!(f.script(), AFTER);
    assert!(!f.app.dirty);
    assert!(f.app.history.can_undo());
    assert!(crate::script_ui::draft_text(&f.ctx, f.id).is_none());
    assert_eq!(
        persistence::load(&f.path)
            .unwrap()
            .graph
            .node(f.id)
            .unwrap()
            .script,
        AFTER
    );

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx);
    let reopened = NodesApp::new(
        &cc,
        Some(f.path.clone()),
        Some(f.scratch.0.join("unused2.png")),
    );
    assert_eq!(reopened.project.graph.node(f.id).unwrap().script, AFTER);
}

#[test]
fn focused_script_menu_save_writes_draft() {
    let mut f = Fixture::new("nodes-rhai-menu-save");
    f.focus_editor();
    f.paste(AFTER);
    assert_eq!(f.script(), BEFORE);

    assert!(f.app.save_with_drafts(false, &f.ctx));
    assert_eq!(f.script(), AFTER);
    assert!(!f.app.dirty);
    assert!(crate::script_ui::draft_text(&f.ctx, f.id).is_none());
    assert_eq!(
        persistence::load(&f.path)
            .unwrap()
            .graph
            .node(f.id)
            .unwrap()
            .script,
        AFTER
    );
}

#[test]
fn focused_script_close_confirms_saves_and_disk_reopen_sees_it() {
    let mut f = Fixture::new("nodes-rhai-close");
    f.focus_editor();
    f.paste(AFTER);

    let output = f.run(vec![], true);
    assert!(has_command(&output, true));
    assert_eq!(f.script(), AFTER);
    assert!(f.app.dirty);
    assert!(matches!(
        f.app.confirm_action.as_ref(),
        Some(PendingAction::Exit)
    ));

    let clicked = f.click_text("保存して進む");
    assert!(has_command(&clicked, false));
    assert!(!f.app.dirty);
    assert_eq!(
        persistence::load(&f.path)
            .unwrap()
            .graph
            .node(f.id)
            .unwrap()
            .script,
        AFTER
    );

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx);
    let reopened = NodesApp::new(
        &cc,
        Some(f.path.clone()),
        Some(f.scratch.0.join("unused2.png")),
    );
    assert_eq!(reopened.project.graph.node(f.id).unwrap().script, AFTER);
}

#[test]
fn focused_script_draft_is_applied_before_new_or_open() {
    for open in [false, true] {
        let mut f = Fixture::new("nodes-rhai-departure");
        f.focus_editor();
        f.paste(AFTER);
        assert_eq!(f.script(), BEFORE);

        let other = f.scratch.0.join("other.morph");
        persistence::save(&other, &Project::new("Other", Graph::default())).unwrap();
        let other_path = other.clone();
        let ctx = f.ctx.clone();
        let action = if open {
            PendingAction::Open(other)
        } else {
            PendingAction::New
        };
        let _ = ctx.run(RawInput::default(), |ctx| {
            f.app.request(action.clone(), ctx)
        });

        assert_eq!(f.script(), AFTER);
        assert!(f.app.dirty);
        if open {
            assert!(matches!(
                f.app.confirm_action.as_ref(),
                Some(PendingAction::Open(path)) if path == &other_path
            ));
        } else {
            assert!(matches!(
                f.app.confirm_action.as_ref(),
                Some(PendingAction::New)
            ));
        }
    }
}

#[test]
fn same_id_replacement_drops_the_focused_script_draft() {
    let mut f = Fixture::new("nodes-rhai-replacement");
    f.focus_editor();
    f.paste(AFTER);
    assert!(crate::script_ui::draft_text(&f.ctx, f.id).is_some());

    let copy = f.scratch.0.join("copy.morph");
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Script, [0., 0.]).unwrap();
    assert_eq!(id, f.id);
    graph.node_mut(id).unwrap().script = BEFORE.into();
    persistence::save(&copy, &Project::new("Copy", graph)).unwrap();

    let ctx = f.ctx.clone();
    f.app.perform(PendingAction::Open(copy), &ctx);
    assert_eq!(f.app.project.name, "Copy");
    assert_eq!(f.script(), BEFORE);
    assert!(crate::script_ui::draft_text(&f.ctx, f.id).is_none());
    assert!(crate::script_ui::rendered_script_widget_id(&f.ctx, f.id).is_none());

    f.app.canvas.select_only(f.id);
    f.run(vec![], false);
    assert_eq!(f.script(), BEFORE);
    f.focus_editor();
    f.run(vec![], false);
    assert_eq!(f.script(), BEFORE);
    let mut graph = f.app.project.graph.clone();
    assert!(!crate::script_ui::apply_valid_script_drafts(
        &f.ctx, &mut graph
    ));
    assert_eq!(graph.node(f.id).unwrap().script, BEFORE);
}

#[test]
fn same_id_replacement_clears_pending_delete_intent_and_preserves_new_node() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-replacement-delete"),
        (NodeKind::GcodeStart, "nodes-gcode-replacement-delete"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        f.focus_editor();
        f.paste(AFTER);
        f.app_delete_selected();
        let intent = f
            .app
            .delete_drafts_pending
            .as_ref()
            .expect("changed draft must arm the delete confirmation");
        assert!(intent.targets.contains(&f.id));

        let copy = f.write_same_id_copy("copy.morph", "Copy");
        let copy_path = copy.clone();
        let ctx = f.ctx.clone();
        f.app.perform(PendingAction::Open(copy), &ctx);

        assert!(f.app.delete_drafts_pending.is_none());
        assert!(f.app.oversized_pending.is_none());
        assert!(f.app.history_drafts_pending.is_none());
        assert_eq!(f.app.project.name, "Copy");
        assert_eq!(f.script(), BEFORE);
        assert!(f.app.project.graph.node(f.id).is_some());
        assert!(f.draft_text().is_none());
        assert!(f.rendered_widget_id_at(f.id).is_none());

        f.assert_no_stale_draft_dialog();
        assert!(f.app.project.graph.node(f.id).is_some());
        assert_eq!(f.script(), BEFORE);
        assert!(f.app.save_with_drafts(false, &f.ctx));
        assert_eq!(
            persistence::load(&copy_path)
                .unwrap()
                .graph
                .node(f.id)
                .unwrap()
                .script,
            BEFORE
        );

        // The cleared intent must not block a normal cross-document departure.
        let next = f.write_same_id_copy("next.morph", "Next");
        let next_path = next.clone();
        let ctx = f.ctx.clone();
        let _ = ctx.run(RawInput::default(), |ctx| {
            f.app.request(PendingAction::Open(next.clone()), ctx)
        });
        assert_eq!(f.app.project.name, "Next");
        assert_eq!(f.app.file_path.as_ref(), Some(&next_path));
    }
}

#[test]
fn same_id_replacement_clears_pending_oversized_and_history_intents() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-replacement-oversized"),
        (NodeKind::GcodeStart, "nodes-gcode-replacement-oversized"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        f.focus_editor();
        let oversized = "あ".repeat(3000);
        f.paste(&oversized);
        f.run(vec![save_key()], false);
        assert!(f.app.oversized_pending.is_some());

        let copy = f.write_same_id_copy("oversized-copy.morph", "Copy oversized");
        let copy_path = copy.clone();
        let ctx = f.ctx.clone();
        f.app.perform(PendingAction::Open(copy), &ctx);

        assert!(f.app.oversized_pending.is_none());
        assert!(f.app.delete_drafts_pending.is_none());
        assert!(f.app.history_drafts_pending.is_none());
        assert_eq!(f.app.project.name, "Copy oversized");
        assert_eq!(f.script(), BEFORE);
        assert!(f.app.project.graph.node(f.id).is_some());
        assert!(f.draft_text().is_none());
        assert!(f.rendered_widget_id_at(f.id).is_none());

        f.assert_no_stale_draft_dialog();
        assert!(f.app.project.graph.node(f.id).is_some());
        assert_eq!(f.script(), BEFORE);
        assert!(f.app.save_with_drafts(false, &f.ctx));
        assert_eq!(
            persistence::load(&copy_path)
                .unwrap()
                .graph
                .node(f.id)
                .unwrap()
                .script,
            BEFORE
        );
    }

    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-replacement-history"),
        (NodeKind::GcodeStart, "nodes-gcode-replacement-history"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        f.checkpoint_with_script(f.id, "a * 1");
        f.focus_editor();
        f.paste(AFTER);
        f.app_undo();
        assert_eq!(f.app.history_drafts_pending, Some(HistoryNavigation::Undo));

        let copy = f.write_same_id_copy("history-copy.morph", "Copy history");
        let copy_path = copy.clone();
        let ctx = f.ctx.clone();
        f.app.perform(PendingAction::Open(copy), &ctx);

        assert!(f.app.oversized_pending.is_none());
        assert!(f.app.delete_drafts_pending.is_none());
        assert!(f.app.history_drafts_pending.is_none());
        assert_eq!(f.app.project.name, "Copy history");
        assert_eq!(f.script(), BEFORE);
        assert!(f.app.project.graph.node(f.id).is_some());
        assert!(f.draft_text().is_none());
        assert!(f.rendered_widget_id_at(f.id).is_none());
        assert!(!f.app.history.can_undo());
        assert!(!f.app.history.can_redo());

        f.assert_no_stale_draft_dialog();
        assert!(f.app.project.graph.node(f.id).is_some());
        assert_eq!(f.script(), BEFORE);
        assert!(f.app.save_with_drafts(false, &f.ctx));
        assert_eq!(
            persistence::load(&copy_path)
                .unwrap()
                .graph
                .node(f.id)
                .unwrap()
                .script,
            BEFORE
        );
    }
}

#[test]
fn utf8_oversized_draft_blocks_save_preserves_cancel_and_corrects() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-utf8-save"),
        (NodeKind::GcodeStart, "nodes-gcode-utf8-save"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        f.focus_editor();
        let oversized = "あ".repeat(3000);
        assert!(oversized.chars().count() < nodes::script::MAX_SCRIPT_BYTES);
        assert!(oversized.len() > nodes::script::MAX_SCRIPT_BYTES);
        f.paste(&oversized);
        assert_eq!(f.script(), BEFORE);
        assert_eq!(f.draft_text().as_deref(), Some(oversized.as_str()));
        let before_file = std::fs::read(&f.path).unwrap();

        f.run(vec![save_key()], false);
        assert!(f.app.oversized_pending.is_some());
        assert_eq!(f.script(), BEFORE);
        assert_eq!(std::fs::read(&f.path).unwrap(), before_file);
        assert_eq!(f.draft_text().as_deref(), Some(oversized.as_str()));

        f.click_text("編集に戻る（下書きを保持）");
        assert!(f.app.oversized_pending.is_none());
        assert_eq!(f.draft_text().as_deref(), Some(oversized.as_str()));
        assert_eq!(std::fs::read(&f.path).unwrap(), before_file);

        // Let egui retire the closed modal layer before refocusing the editor.
        f.run(vec![], false);
        f.focus_editor();
        f.paste(AFTER);
        f.run(vec![save_key()], false);
        assert!(f.app.oversized_pending.is_none());
        assert_eq!(f.script(), AFTER);
        assert!(f.draft_text().is_none());
        assert_eq!(saved_script(&f), AFTER);
    }
}

#[test]
fn oversized_save_can_be_explicitly_discarded_and_resumed() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-discard-save"),
        (NodeKind::GcodeStart, "nodes-gcode-discard-save"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        let before_graph = f.app.project.graph.clone();
        f.focus_editor();
        let oversized = "あ".repeat(3000);
        f.paste(&oversized);

        f.run(vec![save_key()], false);
        assert!(f.app.oversized_pending.is_some());
        f.click_text("未適用の下書きを破棄して続行");
        assert!(f.app.oversized_pending.is_none());
        assert!(f.draft_text().is_none());
        assert_eq!(f.script(), BEFORE);
        // The resumed save legitimately writes the current canvas pan/zoom;
        // the persisted graph, including the script, must match the baseline.
        assert_eq!(persistence::load(&f.path).unwrap().graph, before_graph);
        assert!(!f.app.dirty);
    }
}

#[test]
fn oversized_new_or_open_can_be_cancelled_or_explicitly_discarded() {
    for new in [false, true] {
        let mut f = Fixture::new("nodes-rhai-oversized-departure");
        f.focus_editor();
        let oversized = "あ".repeat(3000);
        f.paste(&oversized);
        let other = f.scratch.0.join("other.morph");
        persistence::save(&other, &Project::new("Other", Graph::default())).unwrap();
        let other_path = other.clone();

        let ctx = f.ctx.clone();
        let action = if new {
            PendingAction::New
        } else {
            PendingAction::Open(other)
        };
        let _ = ctx.run(RawInput::default(), |ctx| {
            f.app.request(action.clone(), ctx)
        });
        assert!(f.app.oversized_pending.is_some());
        assert_eq!(f.script(), BEFORE);
        assert_eq!(f.draft_text().as_deref(), Some(oversized.as_str()));

        f.click_text("編集に戻る（下書きを保持）");
        assert!(f.app.oversized_pending.is_none());
        assert_eq!(f.script(), BEFORE);
        assert_eq!(f.draft_text().as_deref(), Some(oversized.as_str()));

        let ctx = f.ctx.clone();
        let action = if new {
            PendingAction::New
        } else {
            PendingAction::Open(other_path.clone())
        };
        let _ = ctx.run(RawInput::default(), |ctx| {
            f.app.request(action.clone(), ctx)
        });
        assert!(f.app.oversized_pending.is_some());
        f.click_text("未適用の下書きを破棄して続行");
        assert!(f.app.oversized_pending.is_none());
        assert!(f.draft_text().is_none());
        if new {
            assert_eq!(f.app.project.name, "新しい作品");
            assert!(f.app.file_path.is_none());
            assert!(f.app.project.graph.nodes.is_empty());
        } else {
            assert_eq!(f.app.project.name, "Other");
            assert_eq!(f.app.file_path.as_ref(), Some(&other_path));
        }
    }
}

#[test]
fn oversized_close_can_be_cancelled_or_explicitly_discarded() {
    let mut f = Fixture::new("nodes-rhai-oversized-close");
    f.focus_editor();
    let oversized = "あ".repeat(3000);
    f.paste(&oversized);
    let before_file = std::fs::read(&f.path).unwrap();

    let output = f.run(vec![], true);
    assert!(has_command(&output, true));
    assert!(f.app.oversized_pending.is_some());
    assert_eq!(f.script(), BEFORE);
    assert_eq!(f.draft_text().as_deref(), Some(oversized.as_str()));

    f.click_text("編集に戻る（下書きを保持）");
    assert!(f.app.oversized_pending.is_none());
    assert_eq!(f.draft_text().as_deref(), Some(oversized.as_str()));
    assert_eq!(std::fs::read(&f.path).unwrap(), before_file);

    let output = f.run(vec![], true);
    assert!(has_command(&output, true));
    assert!(f.app.oversized_pending.is_some());
    let output = f.click_text("未適用の下書きを破棄して続行");
    assert!(f.app.oversized_pending.is_none());
    assert!(f.draft_text().is_none());
    assert!(f.app.allow_close);
    assert!(has_command(&output, false));
    assert_eq!(std::fs::read(&f.path).unwrap(), before_file);
}

#[test]
fn unappliable_changed_draft_blocks_new_or_open_until_explicit_discard() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-unappliable-departure"),
        (NodeKind::GcodeStart, "nodes-gcode-unappliable-departure"),
    ] {
        for open in [false, true] {
            let mut f = Fixture::new_kind(&format!("{label}-{open}"), kind);
            f.make_unappliable_draft();
            let other = f.scratch.0.join("other.morph");
            persistence::save(&other, &Project::new("Other", Graph::default())).unwrap();
            let other_path = other.clone();
            let action = if open {
                PendingAction::Open(other)
            } else {
                PendingAction::New
            };

            let ctx = f.ctx.clone();
            let _ = ctx.run(RawInput::default(), |ctx| {
                f.app.request(action.clone(), ctx)
            });
            assert!(
                matches!(
                    f.app.changed_drafts_pending.as_ref(),
                    Some(DraftIntent::Departure(_))
                ),
                "the departure must wait for an explicit draft decision"
            );
            assert_eq!(f.draft_text().as_deref(), Some(AFTER));
            assert_eq!(f.app.project.name, "Script draft");
            assert!(f.app.file_path.is_some());

            f.click_text("編集に戻る（下書きを保持）");
            assert!(f.app.changed_drafts_pending.is_none());
            assert_eq!(f.draft_text().as_deref(), Some(AFTER));
            assert_eq!(f.app.project.name, "Script draft");
            assert!(f.app.file_path.is_some());

            let ctx = f.ctx.clone();
            let _ = ctx.run(RawInput::default(), |ctx| {
                f.app.request(action.clone(), ctx)
            });
            assert!(f.app.changed_drafts_pending.is_some());
            f.click_text("未適用の下書きを破棄して続行");
            assert!(f.app.changed_drafts_pending.is_none());
            assert!(f.draft_text().is_none());
            if open {
                assert_eq!(f.app.project.name, "Other");
                assert_eq!(f.app.file_path.as_ref(), Some(&other_path));
            } else {
                assert_eq!(f.app.project.name, "新しい作品");
                assert!(f.app.file_path.is_none());
            }
        }
    }
}

#[test]
fn unappliable_changed_draft_blocks_close_until_explicit_discard() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-unappliable-close"),
        (NodeKind::GcodeStart, "nodes-gcode-unappliable-close"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        f.make_unappliable_draft();

        let output = f.run(vec![], true);
        assert!(has_command(&output, true));
        assert!(matches!(
            f.app.changed_drafts_pending.as_ref(),
            Some(DraftIntent::Departure(PendingAction::Exit))
        ));
        assert_eq!(f.draft_text().as_deref(), Some(AFTER));
        assert!(!f.app.allow_close);

        f.click_text("編集に戻る（下書きを保持）");
        assert!(f.app.changed_drafts_pending.is_none());
        assert_eq!(f.draft_text().as_deref(), Some(AFTER));
        assert!(!f.app.allow_close);

        let output = f.run(vec![], true);
        assert!(has_command(&output, true));
        assert!(f.app.changed_drafts_pending.is_some());
        let output = f.click_text("未適用の下書きを破棄して続行");
        assert!(f.app.changed_drafts_pending.is_none());
        assert!(f.draft_text().is_none());
        assert!(f.app.allow_close);
        assert!(has_command(&output, false));
        assert_eq!(f.script(), OUTSIDE);
    }
}

#[test]
fn oversized_dialog_yields_to_an_earlier_confirmation() {
    let mut f = Fixture::new("nodes-rhai-oversized-yield");
    f.focus_editor();
    let oversized = "あ".repeat(3000);
    f.paste(&oversized);
    f.run(vec![save_key()], false);
    assert!(f.app.oversized_pending.is_some());

    // Let the oversized dialog paint once first: egui gives a newly shown area
    // an invisible sizing pass, so only the following paint has the text. The
    // absence assertion below is only meaningful for a dialog that was visible.
    f.run(vec![], false);
    let painted = f.run(vec![], false);
    assert!(find_text(&painted, "上限を超えた未適用の下書きがあります").is_some());

    // An unsaved-changes confirmation owns the frame; the oversized dialog waits.
    f.app.confirm_action = Some(PendingAction::Exit);
    f.run(vec![], false);
    let painted = f.run(vec![], false);
    assert!(find_text(&painted, "上限を超えた未適用の下書きがあります").is_none());
    assert!(
        find_text(&painted, "作品に未保存の変更があります").is_some(),
        "the earlier confirmation must own the frame"
    );
    assert!(
        f.app.oversized_pending.is_some(),
        "yielding the frame must not dismiss the oversized decision"
    );

    f.app.confirm_action = None;
    f.run(vec![], false);
    let painted = f.run(vec![], false);
    assert!(find_text(&painted, "上限を超えた未適用の下書きがあります").is_some());
}

#[test]
fn destructive_history_draft_requires_decision_and_keeps_unaffected_draft() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-history-decision"),
        (NodeKind::GcodeStart, "nodes-gcode-history-decision"),
    ] {
        for oversized in [false, true] {
            let mut f = Fixture::new_kind(&format!("{label}-{oversized}"), kind);
            let other = f.add_script_node("other * 2");
            f.checkpoint_with_script(f.id, "a * 1");
            let draft = if oversized {
                "あ".repeat(3000)
            } else {
                AFTER.to_string()
            };

            f.select(f.id);
            f.focus_editor();
            f.paste(&draft);
            f.select(other);
            f.focus_editor_of(other);
            f.paste("other * 3");
            assert_eq!(f.draft_text_at(f.id).as_deref(), Some(draft.as_str()));
            assert_eq!(f.draft_text_at(other).as_deref(), Some("other * 3"));

            f.app_undo();
            assert_eq!(f.app.history_drafts_pending, Some(HistoryNavigation::Undo));
            assert_eq!(f.script(), BEFORE);
            assert_eq!(f.script_at(other), "other * 2");
            assert!(f.app.history.can_undo());
            assert!(!f.app.history.can_redo());
            assert_eq!(f.draft_text_at(f.id).as_deref(), Some(draft.as_str()));
            assert_eq!(f.draft_text_at(other).as_deref(), Some("other * 3"));

            f.click_text("履歴移動を中止（下書きを保持）");
            assert!(f.app.history_drafts_pending.is_none());
            assert_eq!(f.script(), BEFORE);
            assert_eq!(f.draft_text_at(f.id).as_deref(), Some(draft.as_str()));
            assert_eq!(f.draft_text_at(other).as_deref(), Some("other * 3"));
            assert!(f.app.history.can_undo());
            assert!(!f.app.history.can_redo());

            f.app_undo();
            assert_eq!(f.app.history_drafts_pending, Some(HistoryNavigation::Undo));
            f.click_text("対象の下書きを破棄して履歴移動");
            assert!(f.app.history_drafts_pending.is_none());
            assert_eq!(f.script(), "a * 1");
            assert_eq!(f.script_at(other), "other * 2");
            assert!(f.draft_text_at(f.id).is_none());
            assert_eq!(f.draft_text_at(other).as_deref(), Some("other * 3"));
            assert!(f.app.history.can_redo());

            assert!(f.app.save_with_drafts(false, &f.ctx));
            assert_eq!(f.script(), "a * 1");
            assert_eq!(f.script_at(other), "other * 3");
            assert!(f.draft_text_at(other).is_none());
        }
    }
}

#[test]
fn unrelated_undo_and_redo_keep_changed_draft_without_modal() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-history-unrelated"),
        (NodeKind::GcodeStart, "nodes-gcode-history-unrelated"),
    ] {
        for oversized in [false, true] {
            let mut f = Fixture::new_kind(&format!("{label}-{oversized}"), kind);
            let other = f.add_script_node("other * 2");
            f.checkpoint_with_script(other, "other * 1");
            let draft = if oversized {
                "あ".repeat(3000)
            } else {
                AFTER.to_string()
            };

            f.select(f.id);
            f.focus_editor();
            f.paste(&draft);

            f.app_undo();
            assert!(f.app.history_drafts_pending.is_none());
            assert_eq!(f.script(), BEFORE);
            assert_eq!(f.script_at(other), "other * 1");
            assert_eq!(f.draft_text_at(f.id).as_deref(), Some(draft.as_str()));
            assert!(f.app.history.can_redo());
            f.run(vec![], false);
            assert!(f.app.history_drafts_pending.is_none());

            f.app_redo();
            assert!(f.app.history_drafts_pending.is_none());
            assert_eq!(f.script(), BEFORE);
            assert_eq!(f.script_at(other), "other * 2");
            assert_eq!(f.draft_text_at(f.id).as_deref(), Some(draft.as_str()));
            assert!(f.app.history.can_undo());
        }
    }
}

#[test]
fn destructive_redo_draft_requires_decision_and_cancel_keeps_history() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-history-redo"),
        (NodeKind::GcodeStart, "nodes-gcode-history-redo"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        f.checkpoint_with_script(f.id, "a * 1");
        f.app_undo();
        assert_eq!(f.script(), "a * 1");
        assert!(f.app.history.can_redo());

        f.select(f.id);
        f.focus_editor();
        f.paste(AFTER);
        assert_eq!(f.draft_text().as_deref(), Some(AFTER));

        f.app_redo();
        assert_eq!(f.app.history_drafts_pending, Some(HistoryNavigation::Redo));
        assert_eq!(f.script(), "a * 1");
        assert_eq!(f.draft_text().as_deref(), Some(AFTER));
        assert!(f.app.history.can_redo());

        f.click_text("履歴移動を中止（下書きを保持）");
        assert!(f.app.history_drafts_pending.is_none());
        assert_eq!(f.script(), "a * 1");
        assert_eq!(f.draft_text().as_deref(), Some(AFTER));
        assert!(f.app.history.can_redo());

        f.app_redo();
        assert_eq!(f.app.history_drafts_pending, Some(HistoryNavigation::Redo));
        f.click_text("対象の下書きを破棄して履歴移動");
        assert!(f.app.history_drafts_pending.is_none());
        assert_eq!(f.script(), BEFORE);
        assert!(f.draft_text().is_none());
        assert!(f.app.history.can_undo());
        assert!(!f.app.history.can_redo());
    }
}

#[test]
fn history_move_removing_draft_node_requires_decision() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-history-remove"),
        (NodeKind::GcodeStart, "nodes-gcode-history-remove"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        let mut previous = f.app.project.clone();
        previous.graph.remove(f.id);
        f.app.history.checkpoint_owned(previous);
        f.focus_editor();
        let oversized = "あ".repeat(3000);
        f.paste(&oversized);

        f.app_undo();
        assert_eq!(f.app.history_drafts_pending, Some(HistoryNavigation::Undo));
        assert!(f.app.project.graph.node(f.id).is_some());
        assert_eq!(f.draft_text().as_deref(), Some(oversized.as_str()));
        assert!(f.app.history.can_undo());

        f.click_text("履歴移動を中止（下書きを保持）");
        assert!(f.app.history_drafts_pending.is_none());
        assert!(f.app.project.graph.node(f.id).is_some());
        assert_eq!(f.draft_text().as_deref(), Some(oversized.as_str()));
        assert!(f.app.history.can_undo());

        f.app_undo();
        f.click_text("対象の下書きを破棄して履歴移動");
        assert!(f.app.history_drafts_pending.is_none());
        assert!(f.app.project.graph.node(f.id).is_none());
        assert!(f.draft_text().is_none());
        assert!(f.app.history.can_redo());
    }
}

#[test]
fn editor_local_undo_is_not_treated_as_destructive_history() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-history-local-undo"),
        (NodeKind::GcodeStart, "nodes-gcode-history-local-undo"),
    ] {
        for oversized in [false, true] {
            let mut f = Fixture::new_kind(&format!("{label}-{oversized}"), kind);
            f.checkpoint_with_script(f.id, "a * 1");
            f.focus_editor();
            let draft = if oversized {
                "あ".repeat(3000)
            } else {
                AFTER.to_string()
            };
            f.paste(&draft);
            assert_eq!(f.draft_text().as_deref(), Some(draft.as_str()));

            f.run(vec![undo_key()], false);
            assert!(f.app.history_drafts_pending.is_none());
            assert_eq!(f.script(), BEFORE);
            assert!(f.draft_text().is_none());
            assert!(f.app.history.can_undo());
            assert!(!f.app.history.can_redo());
        }
    }
}

#[test]
fn existing_oversized_modal_keeps_precedence_over_history_decision() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-history-modal-order"),
        (NodeKind::GcodeStart, "nodes-gcode-history-modal-order"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        f.checkpoint_with_script(f.id, "a * 1");
        f.focus_editor();
        let oversized = "あ".repeat(3000);
        f.paste(&oversized);
        f.run(vec![save_key()], false);
        assert!(f.app.oversized_pending.is_some());

        f.app_undo();
        assert!(f.app.oversized_pending.is_some());
        assert!(f.app.history_drafts_pending.is_none());
        assert_eq!(f.script(), BEFORE);
        assert_eq!(f.draft_text().as_deref(), Some(oversized.as_str()));
        assert!(f.app.history.can_undo());
        assert!(!f.app.history.can_redo());

        f.click_text("編集に戻る（下書きを保持）");
        assert!(f.app.oversized_pending.is_none());
        assert_eq!(f.draft_text().as_deref(), Some(oversized.as_str()));
    }
}

#[test]
fn direct_delete_with_changed_draft_requires_decision_and_uses_frozen_targets() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-delete-direct"),
        (NodeKind::GcodeStart, "nodes-gcode-delete-direct"),
    ] {
        for oversized in [false, true] {
            let mut f = Fixture::new_kind(&format!("{label}-{oversized}"), kind);
            let other = f.add_script_node("other * 2");
            let draft = if oversized {
                "あ".repeat(3000)
            } else {
                AFTER.to_string()
            };
            let (expected_gcode, expected_script) = match kind {
                NodeKind::Script => (0, 1),
                _ => (1, 0),
            };

            f.select(f.id);
            f.focus_editor();
            f.paste(&draft);
            f.select(other);
            f.focus_editor_of(other);
            f.paste("other * 3");
            f.select(f.id);
            let primary_widget = f
                .rendered_widget_id_at(f.id)
                .expect("primary script editor must be rendered");

            // Delete key, menu, inspector, and 3D preview all share this path.
            f.app_delete_selected();
            let intent = f
                .app
                .delete_drafts_pending
                .as_ref()
                .expect("changed draft must block direct delete");
            assert_eq!(intent.targets, std::collections::BTreeSet::from([f.id]));
            assert_eq!(
                (intent.gcode, intent.script),
                (expected_gcode, expected_script)
            );
            assert!(f.app.project.graph.node(f.id).is_some());
            assert!(f.app.project.graph.node(other).is_some());
            assert_eq!(f.draft_text_at(f.id).as_deref(), Some(draft.as_str()));
            assert_eq!(f.draft_text_at(other).as_deref(), Some("other * 3"));

            f.click_text("削除を中止（下書きを保持）");
            assert!(f.app.delete_drafts_pending.is_none());
            assert!(f.app.project.graph.node(f.id).is_some());
            assert!(f.app.canvas.selected.contains(&f.id));
            assert_eq!(f.draft_text_at(f.id).as_deref(), Some(draft.as_str()));
            assert_eq!(f.draft_text_at(other).as_deref(), Some("other * 3"));
            assert_eq!(f.rendered_widget_id_at(f.id), Some(primary_widget));

            f.app_delete_selected();
            assert!(f.app.delete_drafts_pending.is_some());
            // The confirmation must keep the targets frozen at request time.
            f.app.canvas.select_only(other);
            f.click_text("対象の下書きを破棄して削除");
            assert!(f.app.delete_drafts_pending.is_none());
            assert!(f.app.project.graph.node(f.id).is_none());
            assert!(f.app.project.graph.node(other).is_some());
            assert!(f.app.canvas.selected.contains(&other));
            assert!(f.draft_text_at(f.id).is_none());
            assert_eq!(f.draft_text_at(other).as_deref(), Some("other * 3"));
            assert_eq!(f.script_at(other), "other * 2");
            assert!(f.rendered_widget_id_at(f.id).is_none());

            assert!(f.app.save_with_drafts(false, &f.ctx));
            assert_eq!(f.script_at(other), "other * 3");
        }
    }
}

#[test]
fn context_delete_protects_only_clicked_draft_and_keeps_selected_unrelated_draft() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-delete-context"),
        (NodeKind::GcodeStart, "nodes-gcode-delete-context"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        let other = f.add_script_node("other * 2");
        f.select(f.id);
        f.focus_editor();
        f.paste(AFTER);
        f.select(other);
        f.focus_editor_of(other);
        f.paste("other * 3");

        // Canvas and 3D context menus request deletion of the clicked node.
        f.app_delete_node(f.id);
        let intent = f
            .app
            .delete_drafts_pending
            .as_ref()
            .expect("clicked node draft must block context delete");
        assert_eq!(intent.targets, std::collections::BTreeSet::from([f.id]));
        assert_eq!(
            (intent.gcode, intent.script),
            match kind {
                NodeKind::Script => (0, 1),
                _ => (1, 0),
            }
        );
        assert!(f.app.canvas.selected.contains(&other));
        assert_eq!(f.draft_text_at(other).as_deref(), Some("other * 3"));

        f.click_text("削除を中止（下書きを保持）");
        assert!(f.app.delete_drafts_pending.is_none());
        assert!(f.app.project.graph.node(f.id).is_some());
        assert!(f.app.project.graph.node(other).is_some());
        assert_eq!(f.draft_text_at(f.id).as_deref(), Some(AFTER));
        assert_eq!(f.draft_text_at(other).as_deref(), Some("other * 3"));

        f.app_delete_node(f.id);
        f.click_text("対象の下書きを破棄して削除");
        assert!(f.app.delete_drafts_pending.is_none());
        assert!(f.app.project.graph.node(f.id).is_none());
        assert!(f.app.project.graph.node(other).is_some());
        assert!(f.app.canvas.selected.contains(&other));
        assert!(f.draft_text_at(f.id).is_none());
        assert_eq!(f.draft_text_at(other).as_deref(), Some("other * 3"));
    }
}

#[test]
fn ordinary_delete_without_changed_draft_needs_no_decision_and_retires_editor_state() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-delete-ordinary"),
        (NodeKind::GcodeStart, "nodes-gcode-delete-ordinary"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        f.focus_editor();
        let widget = f
            .rendered_widget_id_at(f.id)
            .expect("script editor must be rendered");
        assert!(f.draft_text().is_none());

        f.app_delete_selected();
        assert!(f.app.delete_drafts_pending.is_none());
        assert!(f.app.project.graph.node(f.id).is_none());
        assert!(f.rendered_widget_id_at(f.id).is_none());
        assert_ne!(f.ctx.memory(|memory| memory.focused()), Some(widget));
    }
}

#[test]
fn refused_delete_keeps_project_and_changed_draft() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-delete-refused"),
        (NodeKind::GcodeStart, "nodes-gcode-delete-refused"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        let sender = f
            .app
            .project
            .graph
            .add(NodeKind::RemoteSend, [400., 0.])
            .unwrap();
        let clicked = f
            .app
            .project
            .graph
            .add(NodeKind::RemoteSend, [400., 100.])
            .unwrap();
        let receiver = f
            .app
            .project
            .graph
            .add(NodeKind::RemoteReceive, [600., 0.])
            .unwrap();
        let add = f
            .app
            .project
            .graph
            .add(NodeKind::Add, [600., 100.])
            .unwrap();
        for id in [sender, clicked, receiver] {
            f.app.project.graph.node_mut(id).unwrap().script = "remote".into();
        }
        f.app.project.graph.connect(receiver, add, "a").unwrap();
        f.app.project.graph.connect(add, sender, "value").unwrap();

        f.select(f.id);
        f.focus_editor();
        f.paste(AFTER);
        f.app.canvas.selected.insert(clicked);
        let before = f.app.project.graph.clone();
        let widget = f
            .rendered_widget_id_at(f.id)
            .expect("script editor must be rendered");

        f.app_delete_selected();
        let intent = f
            .app
            .delete_drafts_pending
            .as_ref()
            .expect("changed draft must block direct delete");
        assert!(intent.targets.contains(&f.id));
        assert!(intent.targets.contains(&clicked));
        assert!(f.app.project.graph.node(f.id).is_some());
        assert!(f.app.project.graph.node(clicked).is_some());

        f.click_text("対象の下書きを破棄して削除");
        assert!(f.app.delete_drafts_pending.is_none());
        assert_eq!(f.app.project.graph, before);
        assert!(f.app.project.graph.node(f.id).is_some());
        assert!(f.app.project.graph.node(clicked).is_some());
        assert_eq!(f.draft_text().as_deref(), Some(AFTER));
        assert_eq!(f.rendered_widget_id_at(f.id), Some(widget));
    }
}

const GATED_DROP_TOAST: &str = "確認画面を閉じてから、もう一度ファイルをドロップしてください。";
const SAVE_CONFLICT_TOAST: &str =
    "保存競合: 作品が別のプロセスで変更されました。再読込または別名保存してください。";

#[test]
fn changed_draft_modal_gates_os_drops_with_exact_toast() {
    let stl = b"solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n";
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-changed-drop-gate"),
        (NodeKind::GcodeStart, "nodes-gcode-changed-drop-gate"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        f.make_unappliable_draft();
        let other = f.scratch.0.join("other.morph");
        persistence::save(&other, &Project::new("Other", Graph::default())).unwrap();
        let other_path = other.clone();
        let ctx = f.ctx.clone();
        let _ = ctx.run(RawInput::default(), |ctx| {
            f.app.request(PendingAction::Open(other_path.clone()), ctx)
        });
        assert!(matches!(
            f.app.changed_drafts_pending.as_ref(),
            Some(DraftIntent::Departure(PendingAction::Open(path))) if path == &other_path
        ));
        let before_graph = f.app.project.graph.clone();
        let before_file = std::fs::read(&f.path).unwrap();
        let before_draft = f.draft_text();
        assert_eq!(before_draft.as_deref(), Some(AFTER));

        // The request above only installed the pending intent. Paint the modal
        // before delivering the drop: egui gives a newly shown area an
        // invisible sizing pass, so a first-frame drop frame would miss the
        // heading even though the guard is active.
        f.run(vec![], false);
        let painted = f.run(vec![], false);
        assert!(find_text(&painted, "未適用の下書きが残っています").is_some());

        let dropped = f.scratch.0.join("dropped.morph");
        let mut dropped_graph = Graph::default();
        dropped_graph.add(NodeKind::Number, [10., 10.]).unwrap();
        persistence::save(&dropped, &Project::new("Dropped", dropped_graph)).unwrap();
        let dropped_bytes = std::fs::read(&dropped).unwrap();
        let output = f.run_with_drops(vec![], false, vec![dropped.clone()]);
        assert_eq!(f.app.project.name, "Script draft");
        assert_eq!(f.app.project.graph, before_graph);
        assert_eq!(f.app.file_path.as_ref(), Some(&f.path));
        assert_eq!(f.draft_text(), before_draft);
        assert_eq!(f.script(), OUTSIDE);
        assert!(
            matches!(
                f.app.changed_drafts_pending.as_ref(),
                Some(DraftIntent::Departure(PendingAction::Open(path))) if path == &other_path
            ),
            "the changed-draft modal must keep its pending destination"
        );
        assert!(
            find_text(&output, "未適用の下書きが残っています").is_some(),
            "the changed-draft modal must stay visible"
        );
        assert!(
            f.app
                .toast
                .active()
                .is_some_and(|toast| { toast.message == GATED_DROP_TOAST && !toast.error }),
            "a project drop behind the changed-draft modal needs the retry toast"
        );
        assert_eq!(std::fs::read(&f.path).unwrap(), before_file);
        assert_eq!(std::fs::read(&dropped).unwrap(), dropped_bytes);

        // Clear the first drop's still-active toast so the STL drop must
        // produce a notification of its own.
        f.app.toast = Default::default();
        assert!(f.app.toast.active().is_none());

        let mesh = f.scratch.0.join("part.stl");
        std::fs::write(&mesh, stl).unwrap();
        let mesh_bytes = std::fs::read(&mesh).unwrap();
        let output = f.run_with_drops(vec![], false, vec![mesh.clone()]);
        assert_eq!(f.app.project.graph, before_graph);
        assert_eq!(f.app.file_path.as_ref(), Some(&f.path));
        assert_eq!(f.draft_text(), before_draft);
        assert!(matches!(
            f.app.changed_drafts_pending.as_ref(),
            Some(DraftIntent::Departure(PendingAction::Open(path))) if path == &other_path
        ));
        assert!(find_text(&output, "未適用の下書きが残っています").is_some());
        assert!(
            f.app
                .toast
                .active()
                .is_some_and(|toast| { toast.message == GATED_DROP_TOAST && !toast.error }),
            "an STL drop behind the changed-draft modal needs its own retry toast"
        );
        assert_eq!(std::fs::read(&f.path).unwrap(), before_file);
        assert_eq!(std::fs::read(&mesh).unwrap(), mesh_bytes);
    }
}

#[test]
fn changed_draft_discard_with_same_frame_drop_keeps_destination_and_toast() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-changed-same-frame-drop"),
        (NodeKind::GcodeStart, "nodes-gcode-changed-same-frame-drop"),
    ] {
        let mut f = Fixture::new_kind(label, kind);
        f.make_unappliable_draft();
        let other = f.scratch.0.join("other.morph");
        persistence::save(&other, &Project::new("Other", Graph::default())).unwrap();
        let other_path = other.clone();
        let other_bytes = std::fs::read(&other).unwrap();
        let ctx = f.ctx.clone();
        let _ = ctx.run(RawInput::default(), |ctx| {
            f.app.request(PendingAction::Open(other_path.clone()), ctx)
        });
        let third = f.scratch.0.join("third.morph");
        let mut third_graph = Graph::default();
        third_graph.add(NodeKind::Number, [20., 30.]).unwrap();
        persistence::save(&third, &Project::new("Third", third_graph)).unwrap();
        let third_bytes = std::fs::read(&third).unwrap();

        let output = f.click_text_with_drops("未適用の下書きを破棄して続行", vec![third.clone()]);
        assert_eq!(f.app.project.name, "Other");
        assert_eq!(f.app.file_path.as_ref(), Some(&other_path));
        assert_eq!(
            f.app.project.graph,
            persistence::load(&other_path).unwrap().graph
        );
        assert!(f.app.changed_drafts_pending.is_none());
        assert!(f.app.confirm_action.is_none());
        assert!(f.draft_text().is_none());
        assert!(!has_command(&output, false));
        assert!(
            f.app
                .toast
                .active()
                .is_some_and(|toast| { toast.message == GATED_DROP_TOAST && !toast.error }),
            "a same-frame drop after discarding drafts must be gated"
        );
        assert_eq!(std::fs::read(&third).unwrap(), third_bytes);
        assert_eq!(std::fs::read(&other).unwrap(), other_bytes);
    }
}

#[test]
fn changed_draft_discard_then_failed_save_restores_confirmation_and_document() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-discard-save-failure"),
        (NodeKind::GcodeStart, "nodes-gcode-discard-save-failure"),
    ] {
        for destination in 0..3 {
            let mut f = Fixture::new_kind(&format!("{label}-{destination}"), kind);
            f.make_unappliable_draft();
            let save_dir = f.scratch.0.join(format!("save-dir-{destination}"));
            std::fs::create_dir(&save_dir).unwrap();
            let save_path = save_dir.join("script.morph");
            std::fs::rename(&f.path, &save_path).unwrap();
            let moved_dir = f.scratch.0.join(format!("moved-dir-{destination}"));
            f.path = save_path.clone();
            f.app.file_path = Some(save_path.clone());
            let before_file = std::fs::read(&save_path).unwrap();
            let before_name = f.app.project.name.clone();
            let before_graph = f.app.project.graph.clone();
            let before_saved_document = f.app.saved_document.clone();
            let before_source_bytes = f.app.file_source_bytes.clone();
            assert!(before_source_bytes.is_some());

            let other = f.scratch.0.join("other.morph");
            persistence::save(&other, &Project::new("Other", Graph::default())).unwrap();
            let action = match destination {
                0 => PendingAction::New,
                1 => PendingAction::Open(other),
                _ => PendingAction::Exit,
            };
            f.app.confirm_action = Some(action.clone());
            f.click_text("保存して進む");
            assert!(matches!(
                f.app.changed_drafts_pending.as_ref(),
                Some(DraftIntent::Save {
                    save_as: false,
                    then: Some(pending),
                }) if same_pending_action(pending, &action)
            ));
            assert!(f.app.confirm_action.is_none());
            assert_eq!(f.draft_text().as_deref(), Some(AFTER));
            assert_eq!(f.app.project.graph, before_graph);

            std::fs::rename(&save_dir, &moved_dir).unwrap();
            let output = f.click_text("未適用の下書きを破棄して続行");
            assert!(matches!(
                f.app.confirm_action.as_ref(),
                Some(pending) if same_pending_action(pending, &action)
            ));
            assert!(f.app.changed_drafts_pending.is_none());
            assert!(f.app.oversized_pending.is_none());
            assert!(f.app.after_save.is_none());
            assert!(!f.app.allow_close);
            assert!(!has_command(&output, false));
            assert!(f.draft_text().is_none());
            assert_eq!(f.app.project.name, before_name);
            assert_eq!(f.app.project.graph, before_graph);
            assert_eq!(f.app.file_path.as_ref(), Some(&save_path));
            assert_eq!(f.app.saved_document, before_saved_document);
            assert_eq!(f.app.file_source_bytes, before_source_bytes);
            assert!(!f.app.dirty);
            assert_eq!(
                f.app
                    .toast
                    .active()
                    .map(|toast| (toast.message.as_str(), toast.error)),
                Some((SAVE_CONFLICT_TOAST, true)),
                "the failed save must report the exact source-conflict error"
            );
            assert_eq!(
                std::fs::read(moved_dir.join("script.morph")).unwrap(),
                before_file
            );
            assert!(!save_path.exists());
        }
    }
}

#[test]
fn oversized_then_changed_drafts_chain_for_departure() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-chain-departure"),
        (NodeKind::GcodeStart, "nodes-gcode-chain-departure"),
    ] {
        for destination in 0..3 {
            let mut f = Fixture::new_kind(&format!("{label}-{destination}"), kind);
            let oversized_id = f.make_unappliable_and_oversized_drafts();
            let other = f.scratch.0.join("other.morph");
            persistence::save(&other, &Project::new("Other", Graph::default())).unwrap();
            let other_path = other.clone();
            let action = match destination {
                0 => PendingAction::New,
                1 => PendingAction::Open(other),
                _ => PendingAction::Exit,
            };
            let before_graph = f.app.project.graph.clone();
            let before_file = std::fs::read(&f.path).unwrap();
            let before_path = f.path.clone();

            if destination == 2 {
                let output = f.run(vec![], true);
                assert!(has_command(&output, true));
            } else {
                let ctx = f.ctx.clone();
                let _ = ctx.run(RawInput::default(), |ctx| {
                    f.app.request(action.clone(), ctx)
                });
            }
            assert!(matches!(
                f.app.oversized_pending.as_ref(),
                Some(DraftIntent::Departure(pending)) if same_pending_action(pending, &action)
            ));
            assert!(f.app.changed_drafts_pending.is_none());
            assert!(f.draft_text_at(oversized_id).is_some());
            assert_eq!(f.draft_text_at(f.id).as_deref(), Some(AFTER));
            assert_eq!(f.app.project.graph, before_graph);
            assert_eq!(f.app.file_path.as_ref(), Some(&before_path));
            assert!(!f.app.allow_close);

            f.click_text("未適用の下書きを破棄して続行");
            assert!(f.app.oversized_pending.is_none());
            assert!(matches!(
                f.app.changed_drafts_pending.as_ref(),
                Some(DraftIntent::Departure(pending)) if same_pending_action(pending, &action)
            ));
            assert!(f.draft_text_at(oversized_id).is_none());
            assert_eq!(f.draft_text_at(f.id).as_deref(), Some(AFTER));
            assert_eq!(f.app.project.graph, before_graph);
            assert_eq!(f.app.file_path.as_ref(), Some(&before_path));
            assert_eq!(std::fs::read(&f.path).unwrap(), before_file);
            assert!(!f.app.allow_close);

            f.click_text("編集に戻る（下書きを保持）");
            assert!(f.app.changed_drafts_pending.is_none());
            assert_eq!(f.draft_text_at(f.id).as_deref(), Some(AFTER));
            assert_eq!(f.app.project.graph, before_graph);
            assert_eq!(f.app.file_path.as_ref(), Some(&before_path));
            assert!(!f.app.allow_close);

            if destination == 2 {
                let output = f.run(vec![], true);
                assert!(has_command(&output, true));
            } else {
                let ctx = f.ctx.clone();
                let _ = ctx.run(RawInput::default(), |ctx| {
                    f.app.request(action.clone(), ctx)
                });
            }
            assert!(f.app.oversized_pending.is_none());
            assert!(matches!(
                f.app.changed_drafts_pending.as_ref(),
                Some(DraftIntent::Departure(pending)) if same_pending_action(pending, &action)
            ));
            let output = f.click_text("未適用の下書きを破棄して続行");
            assert!(f.app.changed_drafts_pending.is_none());
            assert!(f.draft_text_at(f.id).is_none());
            assert!(f.draft_text_at(oversized_id).is_none());
            match destination {
                0 => {
                    assert_eq!(f.app.project.name, "新しい作品");
                    assert!(f.app.file_path.is_none());
                    assert!(f.app.project.graph.nodes.is_empty());
                    assert!(!f.app.allow_close);
                    assert!(!has_command(&output, false));
                }
                1 => {
                    assert_eq!(f.app.project.name, "Other");
                    assert_eq!(f.app.file_path.as_ref(), Some(&other_path));
                    assert_eq!(
                        f.app.project.graph,
                        persistence::load(&other_path).unwrap().graph
                    );
                    assert!(!f.app.allow_close);
                    assert!(!has_command(&output, false));
                }
                _ => {
                    assert!(f.app.allow_close);
                    assert!(has_command(&output, false));
                    assert_eq!(f.app.project.graph, before_graph);
                    assert_eq!(f.app.file_path.as_ref(), Some(&before_path));
                }
            }
            assert_eq!(std::fs::read(&f.path).unwrap(), before_file);
        }
    }
}

#[test]
fn oversized_then_changed_drafts_chain_for_save_then_action() {
    for (kind, label) in [
        (NodeKind::Script, "nodes-rhai-chain-save"),
        (NodeKind::GcodeStart, "nodes-gcode-chain-save"),
    ] {
        for destination in 0..3 {
            let mut f = Fixture::new_kind(&format!("{label}-{destination}"), kind);
            let oversized_id = f.make_unappliable_and_oversized_drafts();
            let other = f.scratch.0.join("other.morph");
            let mut other_graph = Graph::default();
            other_graph.add(NodeKind::Number, [12., 34.]).unwrap();
            persistence::save(&other, &Project::new("Other", other_graph)).unwrap();
            let other_path = other.clone();
            let action = match destination {
                0 => PendingAction::New,
                1 => PendingAction::Open(other),
                _ => PendingAction::Exit,
            };
            let before_graph = f.app.project.graph.clone();
            let before_file = std::fs::read(&f.path).unwrap();
            let before_path = f.path.clone();

            f.app.confirm_action = Some(action.clone());
            f.click_text("保存して進む");
            assert!(f.app.confirm_action.is_none());
            assert!(matches!(
                f.app.oversized_pending.as_ref(),
                Some(DraftIntent::Save {
                    save_as: false,
                    then: Some(pending),
                }) if same_pending_action(pending, &action)
            ));
            assert!(f.app.changed_drafts_pending.is_none());
            assert!(f.draft_text_at(oversized_id).is_some());
            assert_eq!(f.draft_text_at(f.id).as_deref(), Some(AFTER));
            assert_eq!(f.app.project.graph, before_graph);
            assert_eq!(std::fs::read(&f.path).unwrap(), before_file);

            f.click_text("未適用の下書きを破棄して続行");
            assert!(f.app.oversized_pending.is_none());
            assert!(matches!(
                f.app.changed_drafts_pending.as_ref(),
                Some(DraftIntent::Save {
                    save_as: false,
                    then: Some(pending),
                }) if same_pending_action(pending, &action)
            ));
            assert!(f.draft_text_at(oversized_id).is_none());
            assert_eq!(f.draft_text_at(f.id).as_deref(), Some(AFTER));
            assert_eq!(f.app.project.graph, before_graph);
            assert_eq!(std::fs::read(&f.path).unwrap(), before_file);

            let output = f.click_text("未適用の下書きを破棄して続行");
            assert!(f.app.oversized_pending.is_none());
            assert!(f.app.changed_drafts_pending.is_none());
            assert!(f.draft_text_at(f.id).is_none());
            assert!(f.draft_text_at(oversized_id).is_none());
            assert!(!f.app.dirty);
            assert_eq!(persistence::load(&f.path).unwrap().graph, before_graph);
            match destination {
                0 => {
                    assert_eq!(f.app.project.name, "新しい作品");
                    assert!(f.app.file_path.is_none());
                    assert!(f.app.project.graph.nodes.is_empty());
                    assert!(!f.app.allow_close);
                    assert!(!has_command(&output, false));
                }
                1 => {
                    assert_eq!(f.app.project.name, "Other");
                    assert_eq!(f.app.file_path.as_ref(), Some(&other_path));
                    assert_eq!(
                        f.app.project.graph,
                        persistence::load(&other_path).unwrap().graph
                    );
                    assert!(!f.app.allow_close);
                    assert!(!has_command(&output, false));
                }
                _ => {
                    assert!(f.app.allow_close);
                    assert!(has_command(&output, false));
                    assert_eq!(f.app.project.graph, before_graph);
                    assert_eq!(f.app.file_path.as_ref(), Some(&before_path));
                }
            }
        }
    }
}
