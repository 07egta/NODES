//! Inspector editor for the テキストパネル node. Only applied text lives in `Node::script`.

use crate::theme;
use eframe::egui::{self, RichText};
use nodes::model::{Graph, NodeId};
use nodes::text_nodes::MAX_TEXT_BYTES;

#[derive(Clone)]
struct PanelDraft {
    node: NodeId,
    base: String,
    buffer: String,
    last_frame: u64,
    composing: bool,
}

impl PanelDraft {
    fn new(node: NodeId, text: &str, frame: u64) -> Self {
        Self {
            node,
            base: text.into(),
            buffer: text.into(),
            last_frame: frame,
            composing: false,
        }
    }

    fn can_apply(&self) -> bool {
        self.buffer != self.base && self.buffer.len() <= MAX_TEXT_BYTES && !self.composing
    }
}

fn draft_id() -> egui::Id {
    egui::Id::new("text_panel_active_draft")
}

fn editor_id(id: NodeId) -> egui::Id {
    egui::Id::new(("text_panel_editor", id))
}

pub fn panel_editor(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId) {
    let Some(node) = graph.node_mut(id) else {
        return;
    };
    ui.add_space(6.);
    ui.label(RichText::new("文字列").strong());
    ui.label(theme::small(
        "Enter で改行。Ctrl+C / Ctrl+V でコピー・貼り付け。「適用」で反映、「キャンセル」で元に戻します。",
    ));

    let key = draft_id();
    let widget = editor_id(id);
    let frame = ui.ctx().cumulative_frame_nr();
    // Only keep a draft while this inspector is continuously rendered for
    // the same node and its committed text has not changed externally.
    let mut draft = match ui.data_mut(|d| d.get_temp::<PanelDraft>(key)) {
        Some(previous)
            if previous.node == id
                && previous.base == node.script
                && frame.saturating_sub(previous.last_frame) <= 1 =>
        {
            previous
        }
        _ => {
            egui::TextEdit::store_state(ui.ctx(), widget, Default::default());
            PanelDraft::new(id, &node.script, frame)
        }
    };
    draft.last_frame = frame;

    let focused_before = ui.memory(|m| m.has_focus(widget));
    let response = egui::ScrollArea::vertical()
        .id_salt(("text_panel_scroll", id))
        .max_height(200.)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut draft.buffer)
                    .id(widget)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;

    // Observe only this widget's IME events. The existing egui/Windows IME
    // path owns composition; do not commit a visible, unfinished preedit.
    if focused_before || response.has_focus() {
        ui.input(|input| {
            for event in &input.events {
                match event {
                    egui::Event::Ime(egui::ImeEvent::Preedit(text)) => {
                        draft.composing = !text.is_empty();
                    }
                    egui::Event::Ime(egui::ImeEvent::Commit(_)) => {
                        draft.composing = false;
                    }
                    _ => {}
                }
            }
        });
    }

    if draft.buffer.len() > MAX_TEXT_BYTES {
        ui.label(theme::small(format!(
            "上限 {MAX_TEXT_BYTES} バイトを超えています。短くしてから適用してください。"
        )));
    }
    if draft.composing {
        ui.label(theme::small("日本語の変換を確定してから適用してください。"));
    }
    let changed = draft.buffer != draft.base;
    let (apply, cancel) = ui
        .horizontal(|ui| {
            let apply = ui
                .add_enabled(draft.can_apply(), egui::Button::new("適用"))
                .clicked();
            let cancel = ui
                .add_enabled(changed || draft.composing, egui::Button::new("キャンセル"))
                .clicked();
            (apply, cancel)
        })
        .inner;

    // Focus loss alone is deliberately not an edit: in particular, pressing
    // Cancel cannot commit the text when the field loses keyboard focus.
    if cancel {
        draft = PanelDraft::new(id, &node.script, frame);
        response.surrender_focus();
        egui::TextEdit::store_state(ui.ctx(), widget, Default::default());
    } else if apply && draft.can_apply() {
        node.script.clone_from(&draft.buffer);
        draft.base.clone_from(&draft.buffer);
    }
    ui.data_mut(|d| d.insert_temp(key, draft));
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::NodeKind;

    struct Fixture {
        ctx: egui::Context,
        graph: Graph,
        id: NodeId,
    }

    impl Fixture {
        fn new(text: &str) -> Self {
            let mut graph = Graph::default();
            let id = graph.add(NodeKind::TextPanel, [0., 0.]).unwrap();
            graph.node_mut(id).unwrap().script = text.into();
            Self {
                ctx: egui::Context::default(),
                graph,
                id,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        panel_editor(ui, &mut self.graph, self.id);
                    });
                },
            )
        }

        fn focus(&mut self) {
            self.frame(vec![]);
            self.ctx
                .memory_mut(|m| m.request_focus(editor_id(self.id)));
            self.frame(vec![]);
            assert_eq!(
                self.ctx.memory(|m| m.focused()),
                Some(editor_id(self.id))
            );
        }

        fn replace(&mut self, text: &str) {
            self.frame(vec![
                key(
                    egui::Key::A,
                    egui::Modifiers::COMMAND | egui::Modifiers::CTRL,
                ),
                egui::Event::Paste(text.into()),
            ]);
        }

        fn draft(&self) -> PanelDraft {
            self.ctx
                .data_mut(|d| d.get_temp(draft_id()))
                .expect("the panel editor must have a draft")
        }

        fn committed(&self) -> &str {
            &self.graph.node(self.id).unwrap().script
        }

        fn click(&mut self, label: &str) {
            let output = self.frame(vec![]);
            let point = output
                .shapes
                .iter()
                .find_map(|shape| find_label(&shape.shape, label))
                .expect("the panel button must be visible");
            self.frame(vec![egui::Event::PointerMoved(point)]);
            for pressed in [true, false] {
                self.frame(vec![egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                    pressed,
                }]);
            }
        }
    }

    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers,
            pressed: true,
            repeat: false,
        }
    }

    fn find_label(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find_label(s, label)),
            _ => None,
        }
    }

    #[test]
    fn panel_text_multiline_japanese_copy_paste_and_apply() {
        let mut f = Fixture::new("元の文字");
        let original = f.graph.clone();
        f.focus();
        f.replace("日本語\r\n\r\n二行目");
        f.frame(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
        f.frame(vec![egui::Event::Text("末尾".into())]);
        let expected = "日本語\r\n\r\n二行目\n末尾";
        assert_eq!(f.draft().buffer, expected);
        assert_eq!(f.graph, original);

        let output = f.frame(vec![
            key(
                egui::Key::A,
                egui::Modifiers::COMMAND | egui::Modifiers::CTRL,
            ),
            egui::Event::Copy,
        ]);
        assert!(output.platform_output.commands.iter().any(
            |command| matches!(command, egui::OutputCommand::CopyText(text) if text == expected)
        ));
        assert_eq!(f.graph, original);

        f.click("適用");
        assert_eq!(f.committed(), expected);
        let mut expected_graph = original;
        expected_graph.node_mut(f.id).unwrap().script = expected.into();
        assert_eq!(f.graph, expected_graph);
        f.frame(vec![]);
        assert_eq!(f.draft().buffer, expected);
    }

    #[test]
    fn panel_text_cancel_does_not_apply_on_focus_loss() {
        let mut f = Fixture::new("最初\n\n末尾\n");
        let original = f.graph.clone();
        f.focus();
        f.replace("破棄する下書き\n");
        f.ctx
            .memory_mut(|m| m.surrender_focus(editor_id(f.id)));
        f.frame(vec![]);
        assert_eq!(f.graph, original);
        f.click("キャンセル");
        assert_eq!(f.graph, original);
        assert_eq!(f.draft().buffer, f.committed());

        f.focus();
        f.replace("");
        // Empty strings are valid; egui's empty Paste is a no-op, so delete
        // the selected text using the ordinary keyboard path.
        f.frame(vec![key(egui::Key::Backspace, egui::Modifiers::NONE)]);
        assert_eq!(f.draft().buffer, "");
        f.click("適用");
        assert_eq!(f.committed(), "");
    }

    #[test]
    fn panel_text_oversize_and_external_changes_do_not_overwrite_source() {
        let mut f = Fixture::new("元");
        f.focus();
        let oversized = "日".repeat(MAX_TEXT_BYTES / 3 + 1);
        f.replace(&oversized);
        assert!(!f.draft().can_apply());
        assert_eq!(f.committed(), "元");
        f.click("キャンセル");
        assert_eq!(f.draft().buffer, "元");

        f.focus();
        f.replace("古い下書き");
        f.graph.node_mut(f.id).unwrap().script = "外部更新".into();
        f.frame(vec![]);
        assert_eq!(f.draft().buffer, "外部更新");
        assert_eq!(f.committed(), "外部更新");
    }

    #[test]
    fn panel_text_switching_nodes_drops_unapplied_drafts() {
        let mut f = Fixture::new("最初");
        let first = f.id;
        let second = f.graph.add(NodeKind::TextPanel, [0., 0.]).unwrap();
        f.graph.node_mut(second).unwrap().script = "別のパネル".into();
        f.focus();
        f.replace("未適用");
        f.id = second;
        f.frame(vec![]);
        assert_eq!(f.draft().buffer, "別のパネル");
        f.id = first;
        f.frame(vec![]);
        assert_eq!(f.draft().buffer, "最初");
        assert_eq!(f.committed(), "最初");
    }

    #[test]
    fn panel_text_synthetic_ime_preedit_is_not_a_commit() {
        let mut f = Fixture::new("");
        f.focus();
        f.frame(vec![
            egui::Event::Ime(egui::ImeEvent::Enabled),
            egui::Event::Ime(egui::ImeEvent::Preedit("にほん".into())),
        ]);
        assert!(f.draft().composing);
        assert!(!f.draft().can_apply());
        assert_eq!(f.committed(), "");

        f.frame(vec![egui::Event::Ime(egui::ImeEvent::Commit(
            "日本".into(),
        ))]);
        assert!(!f.draft().composing);
        assert_eq!(f.draft().buffer, "日本");
        assert_eq!(f.committed(), "");
        f.click("適用");
        assert_eq!(f.committed(), "日本");
    }
}
