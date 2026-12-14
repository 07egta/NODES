//! Transactional inspector editor for the text panel. Only Apply changes Node::script.

use crate::theme;
use eframe::egui::{self, RichText};
use nodes::model::{Graph, NodeId, NodeKind};
use nodes::text_nodes::MAX_TEXT_BYTES;

#[derive(Clone)]
struct Draft {
    node: NodeId,
    revision: u64,
    frame: u64,
    original: String,
    text: String,
    // egui displays the provisional IME text in its buffer. Keep the
    // pre-composition text separately so focus loss cannot publish preedit.
    preedit_base: Option<String>,
}

impl Draft {
    fn new(node: NodeId, revision: u64, frame: u64, text: &str) -> Self {
        Self {
            node,
            revision,
            frame,
            original: text.to_owned(),
            text: text.to_owned(),
            preedit_base: None,
        }
    }

    fn belongs_to(&self, node: NodeId, revision: u64, frame: u64, text: &str) -> bool {
        self.node == node
            && self.revision == revision
            && (self.frame == frame || self.frame.wrapping_add(1) == frame)
            && self.original == text
    }

    fn changed(&self) -> bool {
        self.text != self.original
    }

    fn valid(&self) -> bool {
        self.text.len() <= MAX_TEXT_BYTES
    }

    fn restore_preedit(&mut self) -> bool {
        if let Some(base) = self.preedit_base.take() {
            self.text = base;
            true
        } else {
            false
        }
    }

    fn cancel(&mut self) {
        self.text.clone_from(&self.original);
        self.preedit_base = None;
    }
}

fn draft_id() -> egui::Id {
    egui::Id::new("text_panel_draft")
}

fn reset_editor(ctx: &egui::Context, id: egui::Id) {
    egui::text_edit::TextEditState::default().store(ctx, id);
}

pub fn panel_editor(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId, revision: u64) {
    let _ = panel_editor_impl(ui, graph, id, revision);
}

fn panel_editor_impl(
    ui: &mut egui::Ui,
    graph: &mut Graph,
    id: NodeId,
    revision: u64,
) -> Option<[egui::Response; 3]> {
    let node = graph.node_mut(id)?;
    if node.kind != NodeKind::TextPanel {
        return None;
    }

    let frame = ui.ctx().cumulative_frame_nr();
    let editor_id = ui.make_persistent_id(("text_panel_input", id));
    let stored = ui.data_mut(|d| d.get_temp::<Draft>(draft_id()));
    let mut draft = match stored {
        Some(draft) if draft.belongs_to(id, revision, frame, &node.script) => draft,
        _ => {
            reset_editor(ui.ctx(), editor_id);
            Draft::new(id, revision, frame, &node.script)
        }
    };
    draft.frame = frame;

    let focused = ui.memory(|m| m.has_focus(editor_id));
    let was_focused = ui.memory(|m| m.had_focus_last_frame(editor_id));
    // Read only this widget's IME/shortcut events before TextEdit consumes them.
    let events = if focused || was_focused {
        ui.input(|i| i.events.clone())
    } else {
        Vec::new()
    };
    let ime_frame = events.iter().any(|e| matches!(e, egui::Event::Ime(_)));
    let composing = draft.preedit_base.is_some() || ime_frame;
    let shortcut = |key, modifiers| {
        events.iter().any(|e| {
            matches!(e, egui::Event::Key {
                key: k, pressed: true, repeat: false, modifiers: m, ..
            } if *k == key && m.matches_exact(modifiers))
        })
    };
    let cancel_key = !composing && shortcut(egui::Key::Escape, egui::Modifiers::NONE);
    let apply_key = focused && !composing && shortcut(egui::Key::Enter, egui::Modifiers::COMMAND);
    if composing || apply_key {
        // Return used to confirm an IME candidate is not a panel newline or
        // Apply. Keep the native IME events themselves intact.
        ui.input_mut(|i| {
            i.events.retain(|e| {
                !matches!(
                    e,
                    egui::Event::Key {
                        key: egui::Key::Enter,
                        pressed: true,
                        ..
                    }
                )
            });
        });
    }

    let before_edit = draft.text.clone();
    ui.add_space(6.);
    ui.label(RichText::new("文字列").strong());
    ui.label(theme::small(
        "Enterで改行。適用（Ctrl+Enter）で反映、キャンセル（Esc）で元に戻します。枠の外をクリックしても反映しません。",
    ));
    let response = egui::ScrollArea::vertical()
        .id_salt(("text_panel_scroll", id))
        .max_height(180.)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut draft.text)
                    .id(editor_id)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;

    let mut reset = false;
    for event in &events {
        match event {
            egui::Event::Ime(egui::ImeEvent::Preedit(_))
                if response.has_focus() && draft.preedit_base.is_none() =>
            {
                draft.preedit_base = Some(before_edit.clone());
            }
            egui::Event::Ime(egui::ImeEvent::Commit(text)) if response.has_focus() => {
                if text.is_empty() || text == "\n" || text == "\r" {
                    reset |= draft.restore_preedit();
                } else {
                    draft.preedit_base = None;
                }
            }
            egui::Event::Ime(egui::ImeEvent::Disabled) => {
                reset |= draft.restore_preedit();
            }
            _ => {}
        }
    }
    if !response.has_focus() || !ui.input(|i| i.focused) {
        reset |= draft.restore_preedit();
    }

    ui.label(theme::small(format!(
        "{} / {MAX_TEXT_BYTES} バイト{}",
        draft.text.len(),
        if draft.changed() { " · 未適用" } else { "" }
    )));
    if !draft.valid() {
        ui.label(theme::small(
            "文字列が長すぎます。短くするかキャンセルしてください。",
        ));
    }
    let can_apply = draft.valid() && draft.changed() && !composing && draft.preedit_base.is_none();
    let (apply, cancel) = ui
        .horizontal(|ui| {
            let apply = ui.add_enabled(can_apply, egui::Button::new("適用"));
            let cancel = ui.add_enabled(
                draft.changed() || draft.preedit_base.is_some(),
                egui::Button::new("キャンセル"),
            );
            (apply, cancel)
        })
        .inner;
    // Cancellation wins even if both actions arrive in the same frame.
    if cancel.clicked() || cancel_key {
        draft.cancel();
        reset = true;
        response.surrender_focus();
    } else if can_apply && (apply.clicked() || apply_key) {
        node.script.clone_from(&draft.text);
        draft.original.clone_from(&draft.text);
        reset = true;
        response.surrender_focus();
    }
    if reset {
        // Do not let native Ctrl+Z resurrect discarded text from another
        // edit session. The document's existing history owns applied changes.
        reset_editor(ui.ctx(), editor_id);
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(draft_id(), draft));
    Some([response, apply, cancel])
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton};

    struct Fixture {
        ctx: egui::Context,
        graph: Graph,
        id: NodeId,
        revision: u64,
        rects: [egui::Rect; 3],
        editor_id: egui::Id,
    }

    impl Fixture {
        fn new(text: &str) -> Self {
            let mut graph = Graph::default();
            let id = graph.add(NodeKind::TextPanel, [0., 0.]).unwrap();
            graph.node_mut(id).unwrap().script = text.into();
            let mut fixture = Self {
                ctx: egui::Context::default(),
                graph,
                id,
                revision: 0,
                rects: [egui::Rect::NOTHING; 3],
                editor_id: egui::Id::NULL,
            };
            fixture.frame(vec![]);
            fixture
        }

        fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640., 480.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let [edit, apply, cancel] =
                            panel_editor_impl(ui, &mut self.graph, self.id, self.revision).unwrap();
                        self.rects = [edit.rect, apply.rect, cancel.rect];
                        self.editor_id = edit.id;
                    });
                },
            )
        }

        fn focus(&mut self) {
            self.ctx.memory_mut(|m| m.request_focus(self.editor_id));
            self.frame(vec![]);
        }

        fn click(&mut self, control: usize) {
            let pos = self.rects[control].center();
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }]);
            self.frame(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }]);
        }

        fn draft(&self) -> Draft {
            self.ctx.data_mut(|d| d.get_temp(draft_id())).unwrap()
        }

        fn saved(&self) -> &str {
            &self.graph.node(self.id).unwrap().script
        }
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn ctrl() -> Modifiers {
        Modifiers::CTRL | Modifiers::COMMAND
    }

    #[test]
    fn native_text_paste_newline_copy_and_explicit_apply() {
        let mut f = Fixture::new("");
        f.focus();
        f.frame(vec![Event::Text("日本語".into())]);
        f.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        f.frame(vec![Event::Paste("二行目\r\n\n末尾\n".into())]);
        let expected = "日本語\n二行目\r\n\n末尾\n";
        assert_eq!(f.draft().text, expected);
        assert_eq!(f.saved(), "");

        let output = f.frame(vec![key(Key::A, ctrl()), Event::Copy]);
        assert!(output.platform_output.commands.iter().any(
            |command| matches!(command, egui::OutputCommand::CopyText(text) if text == expected)
        ));
        f.click(1);
        assert_eq!(f.saved(), expected);
        assert!(!f.draft().changed());
        let json = serde_json::to_string(&f.graph).unwrap();
        let loaded: Graph = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.node(f.id).unwrap().script, expected);
    }

    #[test]
    fn focus_loss_does_not_apply_and_cancel_restores_exact_text() {
        let mut f = Fixture::new("元の文章\n\n");
        f.focus();
        f.frame(vec![key(Key::A, ctrl()), Event::Paste("変更".into())]);
        f.ctx.memory_mut(|m| m.surrender_focus(f.editor_id));
        f.frame(vec![]);
        assert_eq!(f.saved(), "元の文章\n\n");
        assert_eq!(f.draft().text, "変更");
        f.click(2);
        assert_eq!(f.saved(), "元の文章\n\n");
        assert_eq!(f.draft().text, f.saved());
    }

    #[test]
    fn escape_cancels_and_ctrl_enter_commits_without_newline() {
        let mut f = Fixture::new("original");
        f.focus();
        f.frame(vec![Event::Text("編集".into())]);
        f.frame(vec![key(Key::Escape, Modifiers::NONE)]);
        assert_eq!(f.draft().text, "original");
        assert_eq!(f.saved(), "original");

        f.focus();
        f.frame(vec![key(Key::A, ctrl()), Event::Paste("確定\n".into())]);
        f.frame(vec![key(Key::Enter, ctrl())]);
        assert_eq!(f.saved(), "確定\n");
    }

    #[test]
    fn utf8_limit_is_checked_without_truncating_or_applying() {
        let mut f = Fixture::new("keep");
        f.focus();
        let oversized = "界".repeat(MAX_TEXT_BYTES / 3 + 1);
        f.frame(vec![key(Key::A, ctrl()), Event::Paste(oversized.clone())]);
        assert_eq!(f.draft().text, oversized);
        assert!(!f.draft().valid());
        f.frame(vec![key(Key::Enter, ctrl())]);
        assert_eq!(f.saved(), "keep");
        f.click(2);
        assert_eq!(f.draft().text, "keep");
    }

    #[test]
    fn empty_and_exact_byte_limit_are_valid_applied_values() {
        let mut f = Fixture::new("original");
        f.focus();
        f.frame(vec![
            key(Key::A, ctrl()),
            key(Key::Backspace, Modifiers::NONE),
        ]);
        f.click(1);
        assert_eq!(f.saved(), "");

        f.focus();
        let boundary = "界".repeat(MAX_TEXT_BYTES / 3) + "x".repeat(MAX_TEXT_BYTES % 3).as_str();
        f.frame(vec![Event::Paste(boundary.clone())]);
        assert!(f.draft().valid());
        f.click(1);
        assert_eq!(f.saved(), boundary);
    }

    #[test]
    fn revision_and_panel_switch_never_reuse_another_draft() {
        let mut f = Fixture::new("same");
        f.focus();
        f.frame(vec![Event::Text("draft".into())]);
        assert!(f.draft().changed());
        f.revision += 1;
        f.frame(vec![]);
        assert_eq!(f.draft().text, "same");

        f.focus();
        f.frame(vec![Event::Text("another".into())]);
        let other = f.graph.add(NodeKind::TextPanel, [0., 0.]).unwrap();
        f.graph.node_mut(other).unwrap().script = "other".into();
        f.id = other;
        f.frame(vec![]);
        assert_eq!(f.draft().text, "other");
        assert_eq!(f.graph.nodes[0].script, "same");
    }

    #[test]
    fn synthetic_ime_preedit_never_applies_and_commit_does_not_add_newline() {
        let mut f = Fixture::new("");
        f.focus();
        f.frame(vec![Event::Ime(egui::ImeEvent::Enabled)]);
        f.frame(vec![Event::Ime(egui::ImeEvent::Preedit("にほん".into()))]);
        assert_eq!(f.saved(), "");
        assert!(f.draft().preedit_base.is_some());
        f.frame(vec![
            Event::Ime(egui::ImeEvent::Commit("日本".into())),
            key(Key::Enter, Modifiers::NONE),
        ]);
        assert_eq!(f.saved(), "");
        assert_eq!(f.draft().text, "日本");
        assert!(f.draft().preedit_base.is_none());
        f.frame(vec![]);
        f.click(1);
        assert_eq!(f.saved(), "日本");
    }

    #[test]
    fn synthetic_ime_focus_loss_restores_pre_composition_draft() {
        let mut f = Fixture::new("base");
        f.focus();
        f.frame(vec![Event::Text(" draft".into())]);
        let before = f.draft().text;
        f.frame(vec![Event::Ime(egui::ImeEvent::Enabled)]);
        f.frame(vec![Event::Ime(egui::ImeEvent::Preedit("未確定".into()))]);
        f.ctx.memory_mut(|m| m.surrender_focus(f.editor_id));
        f.frame(vec![]);
        assert_eq!(f.saved(), "base");
        assert_eq!(f.draft().text, before);
        assert!(f.draft().preedit_base.is_none());
    }
}
