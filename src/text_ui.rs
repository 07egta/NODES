//! Transactional inspector editor for the existing TextPanel. Only applied text
//! is written to Node::script; the draft is UI state, not project data.

use crate::theme;
use eframe::egui::{self, RichText};
use nodes::model::{Graph, NodeId, NodeKind};
use nodes::text_nodes::MAX_TEXT_BYTES;

#[derive(Clone)]
struct Draft {
    id: NodeId,
    revision: u64,
    frame: u64,
    base: String,
    buffer: String,
    // egui temporarily inserts preedit text into the String. Keep a checkpoint
    // so losing the IME focus cannot turn an uncommitted prediction into data.
    preedit_before: Option<String>,
}

impl Draft {
    fn new(id: NodeId, revision: u64, frame: u64, saved: &str) -> Self {
        Self {
            id,
            revision,
            frame,
            base: saved.to_owned(),
            buffer: saved.to_owned(),
            preedit_before: None,
        }
    }

    fn matches(&self, id: NodeId, revision: u64, frame: u64, saved: &str) -> bool {
        self.id == id
            && self.revision == revision
            && frame.saturating_sub(self.frame) <= 1
            && self.base == saved
    }

    fn cancel(&mut self) {
        self.buffer.clone_from(&self.base);
        self.preedit_before = None;
    }

    fn apply(&mut self, saved: &mut String) {
        if self.preedit_before.is_none() && self.buffer.len() <= MAX_TEXT_BYTES {
            saved.clone_from(&self.buffer);
            self.base.clone_from(saved);
        }
    }

    fn observe_ime(&mut self, events: &[egui::Event]) -> (bool, Option<String>) {
        let mut seen = false;
        let mut rollback = None;
        for event in events {
            if let egui::Event::Ime(event) = event {
                seen = true;
                match event {
                    egui::ImeEvent::Preedit(mark) if !mark.is_empty() => {
                        if self.preedit_before.is_none() {
                            self.preedit_before = Some(self.buffer.clone());
                        }
                    }
                    egui::ImeEvent::Preedit(_) | egui::ImeEvent::Disabled => {
                        rollback = self.preedit_before.take().or(rollback);
                    }
                    egui::ImeEvent::Commit(_) => {
                        self.preedit_before = None;
                        rollback = None;
                    }
                    egui::ImeEvent::Enabled => {}
                }
            }
        }
        (seen, rollback)
    }
}

fn editor_id(id: NodeId) -> egui::Id {
    egui::Id::new(("text_panel_editor", id))
}

pub fn panel_editor(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId, revision: u64) {
    let Some(node) = graph.node_mut(id) else {
        return;
    };
    if node.kind != NodeKind::TextPanel {
        return;
    }
    ui.add_space(6.);
    ui.label(RichText::new("文字列").strong());
    ui.label(theme::small(
        "Enterで改行。適用（Ctrl+Enter）で反映、キャンセル（Esc）で元に戻します。文字を選択してコピー・貼り付けできます。",
    ));

    // One inspector draft, not one retained allocation per visited node.
    let key = egui::Id::new("text_panel_inspector_draft");
    let edit_id = editor_id(id);
    let frame = ui.ctx().cumulative_frame_nr();
    let previous = ui.data_mut(|d| d.get_temp::<Draft>(key));
    let mut draft = match previous {
        Some(draft) if draft.matches(id, revision, frame, &node.script) => draft,
        _ => {
            egui::TextEdit::store_state(ui.ctx(), edit_id, Default::default());
            Draft::new(id, revision, frame, &node.script)
        }
    };
    draft.frame = frame;

    let focused = ui.memory(|m| m.has_focus(edit_id) || m.had_focus_last_frame(edit_id));
    let old_preedit = draft.preedit_before.clone();
    let (ime_event, mut rollback) = if focused {
        ui.input(|i| draft.observe_ime(&i.events))
    } else {
        (false, None)
    };
    let composing = ime_event || old_preedit.is_some() || draft.preedit_before.is_some();
    // Leave the common IME integration alone. An Enter used to confirm a
    // candidate must not also insert a newline or apply the Panel draft.
    if focused && composing {
        ui.input_mut(|i| {
            i.events.retain(|event| {
                !matches!(
                    event,
                    egui::Event::Key {
                        key: egui::Key::Enter,
                        pressed: true,
                        ..
                    }
                )
            });
        });
    }
    let apply_key = focused
        && !composing
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
    let cancel_key = focused
        && !composing
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));

    let response = ui.add(
        egui::TextEdit::multiline(&mut draft.buffer)
            .id(edit_id)
            .desired_rows(4)
            .desired_width(f32::INFINITY),
    );
    if !response.has_focus() {
        rollback = old_preedit.or(draft.preedit_before.take()).or(rollback);
        draft.preedit_before = None;
    }
    if let Some(before) = rollback {
        draft.buffer = before;
        egui::TextEdit::store_state(ui.ctx(), edit_id, Default::default());
        ui.ctx().request_repaint();
    }

    let too_long = draft.buffer.len() > MAX_TEXT_BYTES;
    let dirty = draft.buffer != draft.base;
    ui.label(theme::small(format!(
        "{} / {MAX_TEXT_BYTES} バイト{}",
        draft.buffer.len(),
        if dirty { "（未適用）" } else { "" }
    )));
    if too_long {
        ui.label(theme::small(
            "上限を超えています。短くしてから適用してください。元の文字列は保持されています。",
        ));
    }
    if composing {
        ui.label(theme::small("日本語の変換を確定してから適用してください。"));
    }
    let (apply_button, cancel_button) = ui
        .horizontal(|ui| {
            (
                ui.add_enabled(
                    dirty && !too_long && !composing,
                    egui::Button::new("適用"),
                )
                .clicked(),
                ui.add_enabled(dirty || composing, egui::Button::new("キャンセル"))
                    .clicked(),
            )
        })
        .inner;

    // Cancellation wins. Focus loss by itself never changes the graph.
    if cancel_key || cancel_button {
        draft.cancel();
        egui::TextEdit::store_state(ui.ctx(), edit_id, Default::default());
        response.surrender_focus();
        ui.ctx().request_repaint();
    } else if !composing && (apply_key || apply_button) {
        draft.apply(&mut node.script);
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(key, draft));
}

#[cfg(test)]
mod text_panel_edit_tests {
    use super::*;

    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn frame(
        ctx: &egui::Context,
        graph: &mut Graph,
        id: NodeId,
        revision: u64,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(700., 600.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    panel_editor(ui, graph, id, revision);
                });
            },
        )
    }

    fn setup(saved: &str) -> (egui::Context, Graph, NodeId) {
        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::TextPanel, [0., 0.]).unwrap();
        graph.node_mut(id).unwrap().script = saved.to_owned();
        let _ = frame(&ctx, &mut graph, id, 0, vec![]);
        ctx.memory_mut(|m| m.request_focus(editor_id(id)));
        let _ = frame(&ctx, &mut graph, id, 0, vec![]);
        (ctx, graph, id)
    }

    fn draft(ctx: &egui::Context) -> Draft {
        ctx.data_mut(|d| d.get_temp(egui::Id::new("text_panel_inspector_draft")))
            .unwrap()
    }

    #[test]
    fn multiline_paste_enter_copy_and_apply_preserve_unicode() {
        let (ctx, mut graph, id) = setup("");
        let pasted = "日本語\n\n二行目 😀\r\n終わり";
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![egui::Event::Paste(pasted.into())],
        );
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        let expected = format!("{pasted}\n");
        assert_eq!(draft(&ctx).buffer, expected);
        assert_eq!(graph.node(id).unwrap().script, "");
        let output = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Copy,
            ],
        );
        assert!(output.platform_output.commands.iter().any(|command| {
            matches!(command, egui::OutputCommand::CopyText(text) if text == &expected)
        }));
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![key(egui::Key::Enter, egui::Modifiers::COMMAND)],
        );
        assert_eq!(graph.node(id).unwrap().script, expected);
    }

    #[test]
    fn escape_and_focus_loss_never_publish_draft() {
        let (ctx, mut graph, id) = setup("元の文\n");
        let before = graph.clone();
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![egui::Event::Paste("変更".into())],
        );
        assert_ne!(draft(&ctx).buffer, before.node(id).unwrap().script);
        ctx.memory_mut(|m| m.surrender_focus(editor_id(id)));
        let _ = frame(&ctx, &mut graph, id, 0, vec![]);
        assert_eq!(graph, before);
        ctx.memory_mut(|m| m.request_focus(editor_id(id)));
        let _ = frame(&ctx, &mut graph, id, 0, vec![]);
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert_eq!(graph, before);
        assert_eq!(draft(&ctx).buffer, before.node(id).unwrap().script);
    }

    #[test]
    fn byte_limit_rejects_oversize_without_truncating_and_allows_empty() {
        let (ctx, mut graph, id) = setup("保持");
        let oversized = "あ".repeat(MAX_TEXT_BYTES / 3 + 1);
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Paste(oversized.clone()),
            ],
        );
        assert_eq!(draft(&ctx).buffer, oversized);
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![key(egui::Key::Enter, egui::Modifiers::COMMAND)],
        );
        assert_eq!(graph.node(id).unwrap().script, "保持");
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                key(egui::Key::Backspace, egui::Modifiers::NONE),
            ],
        );
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![key(egui::Key::Enter, egui::Modifiers::COMMAND)],
        );
        assert_eq!(graph.node(id).unwrap().script, "");
    }

    #[test]
    fn ime_candidate_enter_is_not_a_panel_apply_or_newline() {
        let (ctx, mut graph, id) = setup("");
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![egui::Event::Ime(egui::ImeEvent::Enabled)],
        );
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![egui::Event::Ime(egui::ImeEvent::Preedit("にほん".into()))],
        );
        assert_eq!(draft(&ctx).buffer, "にほん");
        assert_eq!(graph.node(id).unwrap().script, "");
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![
                egui::Event::Ime(egui::ImeEvent::Commit("日本".into())),
                key(egui::Key::Enter, egui::Modifiers::NONE),
            ],
        );
        assert_eq!(draft(&ctx).buffer, "日本");
        assert_eq!(graph.node(id).unwrap().script, "");
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![key(egui::Key::Enter, egui::Modifiers::COMMAND)],
        );
        assert_eq!(graph.node(id).unwrap().script, "日本");
    }

    #[test]
    fn abandoned_ime_prediction_and_revision_change_discard_stale_text() {
        let (ctx, mut graph, id) = setup("元");
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![
                egui::Event::Ime(egui::ImeEvent::Enabled),
                egui::Event::Ime(egui::ImeEvent::Preedit("未確定".into())),
            ],
        );
        assert!(draft(&ctx).preedit_before.is_some());
        ctx.memory_mut(|m| m.surrender_focus(editor_id(id)));
        let _ = frame(&ctx, &mut graph, id, 0, vec![]);
        assert_eq!(draft(&ctx).buffer, "元");
        assert_eq!(graph.node(id).unwrap().script, "元");
        ctx.memory_mut(|m| m.request_focus(editor_id(id)));
        let _ = frame(&ctx, &mut graph, id, 0, vec![]);
        let _ = frame(
            &ctx,
            &mut graph,
            id,
            0,
            vec![egui::Event::Paste("下書き".into())],
        );
        let _ = frame(&ctx, &mut graph, id, 1, vec![]);
        assert_eq!(draft(&ctx).buffer, "元");
        assert_eq!(graph.node(id).unwrap().script, "元");
    }

    #[test]
    fn draft_identity_and_exact_byte_boundary() {
        let mut draft = Draft::new(1, 7, 20, "元");
        assert!(draft.matches(1, 7, 21, "元"));
        assert!(!draft.matches(2, 7, 21, "元"));
        assert!(!draft.matches(1, 8, 21, "元"));
        assert!(!draft.matches(1, 7, 22, "元"));
        assert!(!draft.matches(1, 7, 21, "外部更新"));
        draft.buffer = "あ".repeat(MAX_TEXT_BYTES / 3);
        draft.buffer.push_str(&"x".repeat(MAX_TEXT_BYTES % 3));
        let mut saved = "元".to_owned();
        draft.apply(&mut saved);
        assert_eq!(saved.len(), MAX_TEXT_BYTES);
        draft.buffer.push('x');
        draft.apply(&mut saved);
        assert_eq!(saved.len(), MAX_TEXT_BYTES);
        draft.cancel();
        assert_eq!(draft.buffer, saved);
    }
}
