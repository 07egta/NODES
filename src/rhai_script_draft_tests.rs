//! Real-update coverage for focused Rhai Script drafts.
use super::*;
use egui::{Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};

const BEFORE: &str = "a * 2";
const AFTER: &str = "a * 3";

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
        self.app.last_autosave = Instant::now();
        let mut input = RawInput {
            focused: true,
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(2200., 1400.),
            )),
            events,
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
        &self.app.project.graph.node(self.id).unwrap().script
    }

    fn focus_editor(&mut self) {
        let widget = match self.kind {
            NodeKind::Script => crate::script_ui::rendered_script_widget_id(&self.ctx, self.id),
            _ => crate::gcode_ui::rendered_script_widget_id(&self.ctx, self.id),
        }
        .expect("the script editor must be rendered");
        self.ctx.memory_mut(|memory| memory.request_focus(widget));
        self.run(vec![], false);
        assert_eq!(self.ctx.memory(|memory| memory.focused()), Some(widget));
    }

    fn draft_text(&self) -> Option<String> {
        match self.kind {
            NodeKind::Script => crate::script_ui::draft_text(&self.ctx, self.id),
            _ => crate::gcode_ui::draft_text(&self.ctx, self.id),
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
        self.run(vec![button(false)], false)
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
        f.focus_editor();
        let oversized = "あ".repeat(3000);
        f.paste(&oversized);
        let before_file = std::fs::read(&f.path).unwrap();

        f.run(vec![save_key()], false);
        assert!(f.app.oversized_pending.is_some());
        f.click_text("未適用の下書きを破棄して続行");
        assert!(f.app.oversized_pending.is_none());
        assert!(f.draft_text().is_none());
        assert_eq!(f.script(), BEFORE);
        assert_eq!(std::fs::read(&f.path).unwrap(), before_file);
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
