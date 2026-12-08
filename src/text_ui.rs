//! Transactional inspector editing for TextPanel; committed text remains Node::script.

use crate::theme;
use eframe::egui::{self, RichText};
use nodes::model::{Graph, NodeId, NodeKind};
use nodes::text_nodes::MAX_TEXT_BYTES;

#[derive(Clone)]
struct PanelDraft {
    node: NodeId,
    base: String,
    buffer: String,
    last_frame: u64,
    ime_before: Option<String>,
}

impl PanelDraft {
    fn new(node: NodeId, base: &str, last_frame: u64) -> Self {
        Self {
            node,
            base: base.to_owned(),
            buffer: base.to_owned(),
            last_frame,
            ime_before: None,
        }
    }

    fn editor_id(&self) -> egui::Id {
        egui::Id::new(("text_panel_editor", self.node))
    }
}

fn draft_key() -> egui::Id {
    egui::Id::new("text_panel_draft")
}

fn reset_widget(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(id));
    ctx.memory_mut(|m| m.surrender_focus(id));
}

/// Retire the inspector-only buffer when a different document is installed,
/// including documents with identical graph-local node IDs and initial text.
pub fn clear_panel_editor(ctx: &egui::Context) {
    let old = ctx.data_mut(|d| {
        let old = d.get_temp::<PanelDraft>(draft_key());
        d.remove::<PanelDraft>(draft_key());
        old
    });
    if let Some(old) = old {
        reset_widget(ctx, old.editor_id());
    }
}

pub fn panel_editor(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId) {
    let _ = render_panel(ui, graph, id);
}

// Responses are returned for the headless pointer and keyboard fixtures.
fn render_panel(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId) -> Option<[egui::Response; 3]> {
    let node = graph.node_mut(id)?;
    if node.kind != NodeKind::TextPanel {
        clear_panel_editor(ui.ctx());
        return None;
    }

    let frame = ui.ctx().cumulative_frame_nr();
    let old = ui.data_mut(|d| d.get_temp::<PanelDraft>(draft_key()));
    let mut draft = match old {
        Some(old)
            if old.node == id
                && old.base == node.script
                && frame.saturating_sub(old.last_frame) <= 1 =>
        {
            old
        }
        _ => {
            clear_panel_editor(ui.ctx());
            PanelDraft::new(id, &node.script, frame)
        }
    };
    draft.last_frame = frame;
    let editor_id = draft.editor_id();
    let focused = ui.memory(|m| m.has_focus(editor_id));
    // Escape can have already removed focus in egui's begin-pass processing.
    let was_focused = focused || ui.memory(|m| m.had_focus_last_frame(editor_id));
    let mut restore = None;
    let mut ime_frame = draft.ime_before.is_some();
    let (mut apply_key, mut cancel_key) = (false, false);

    if was_focused {
        ui.input_mut(|input| {
            if focused {
                for event in &input.events {
                    if let egui::Event::Ime(event) = event {
                        ime_frame = true;
                        match event {
                            egui::ImeEvent::Preedit(text) if !text.is_empty() => {
                                if draft.ime_before.is_none() {
                                    draft.ime_before = Some(draft.buffer.clone());
                                }
                            }
                            egui::ImeEvent::Commit(_) => {
                                draft.ime_before = None;
                                restore = None;
                            }
                            egui::ImeEvent::Preedit(_) | egui::ImeEvent::Disabled => {
                                if let Some(before) = draft.ime_before.take() {
                                    restore = Some(before);
                                }
                            }
                            egui::ImeEvent::Enabled => {}
                        }
                    }
                }
            }

            // egui 0.33 can deliver an IME confirmation and Enter together.
            // Never turn that Enter into a newline or a Panel transaction.
            input.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                if ime_frame {
                    return *key != egui::Key::Enter;
                }
                if *key == egui::Key::Enter && modifiers.command && focused {
                    apply_key |= !repeat;
                    return false;
                }
                if *key == egui::Key::Escape && modifiers.is_none() {
                    cancel_key |= !repeat;
                    return false;
                }
                true
            });
        });
    }

    ui.add_space(6.);
    ui.label(RichText::new("文字列").strong());
    ui.label(theme::small(
        "Enter: 改行 / Ctrl+Enter: 適用 / Esc: キャンセル。適用するまで出力は変わりません。",
    ));
    let response = ui.add(
        egui::TextEdit::multiline(&mut draft.buffer)
            .id(editor_id)
            .desired_rows(4)
            .desired_width(f32::INFINITY),
    );

    // Never retain a provisional IME prediction when the edit loses focus.
    // The native TextEdit still owns composition and candidate positioning.
    if !response.has_focus()
        && let Some(before) = draft.ime_before.take()
    {
        restore = Some(before);
    }
    if let Some(before) = restore {
        draft.buffer = before;
        let refocus = response.has_focus();
        reset_widget(ui.ctx(), editor_id);
        if refocus {
            response.request_focus();
        }
        ui.ctx().request_repaint();
    }

    let too_long = draft.buffer.len() > MAX_TEXT_BYTES;
    if too_long {
        ui.label(theme::small(format!(
            "上限 {MAX_TEXT_BYTES} バイトを超えています。短くしてから適用してください。"
        )));
    }
    ui.label(theme::small(format!(
        "{} / {MAX_TEXT_BYTES} バイト",
        draft.buffer.len()
    )));
    let changed = draft.buffer != node.script;
    let can_apply = changed && !too_long && !ime_frame && draft.ime_before.is_none();
    let (apply, cancel) = ui
        .horizontal(|ui| {
            (
                ui.add_enabled(can_apply, egui::Button::new("適用")),
                ui.button("キャンセル"),
            )
        })
        .inner;

    // A button press can move focus one frame before its click is delivered.
    // Focus loss itself must never write Node::script.
    if cancel.clicked() || cancel_key {
        clear_panel_editor(ui.ctx());
        reset_widget(ui.ctx(), editor_id);
        ui.ctx().request_repaint();
    } else if can_apply && (apply.clicked() || apply_key) {
        node.script.clone_from(&draft.buffer);
        clear_panel_editor(ui.ctx());
        reset_widget(ui.ctx(), editor_id);
        ui.ctx().request_repaint();
    } else {
        ui.data_mut(|d| d.insert_temp(draft_key(), draft));
    }
    Some([response, apply, cancel])
}

#[cfg(test)]
mod panel_editor_tests {
    use super::*;

    struct Fixture {
        ctx: egui::Context,
        graph: Graph,
        id: NodeId,
        rects: [egui::Rect; 3],
    }

    impl Fixture {
        fn new() -> Self {
            let mut graph = Graph::default();
            let id = graph.add(NodeKind::TextPanel, [0., 0.]).unwrap();
            graph.node_mut(id).unwrap().script = "元の文字".into();
            Self {
                ctx: egui::Context::default(),
                graph,
                id,
                rects: [egui::Rect::NOTHING; 3],
            }
        }

        fn frame(&mut self, mut events: Vec<egui::Event>) -> egui::FullOutput {
            // egui tracks key-down state across frames; provide a release for
            // every synthetic press so a later press is not an OS key repeat.
            let releases: Vec<_> = events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::Key {
                        key,
                        physical_key,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some(egui::Event::Key {
                        key: *key,
                        physical_key: *physical_key,
                        pressed: false,
                        repeat: false,
                        modifiers: *modifiers,
                    }),
                    _ => None,
                })
                .collect();
            events.extend(releases);
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 700.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let controls = render_panel(ui, &mut self.graph, self.id).unwrap();
                        self.rects = controls.map(|response| response.rect);
                    });
                },
            )
        }

        fn click(&mut self, pos: egui::Pos2) {
            for pressed in [true, false] {
                self.frame(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
        }

        fn select_all(&mut self) {
            self.frame(vec![key(egui::Key::A, command())]);
        }

        fn focus(&mut self) {
            self.frame(vec![]);
            self.click(self.rects[0].center());
            self.frame(vec![]);
            assert!(self.ctx.wants_keyboard_input());
        }

        fn paste(&mut self, text: &str) {
            self.select_all();
            self.frame(vec![egui::Event::Paste(text.into())]);
        }

        fn committed(&self) -> &str {
            &self.graph.node(self.id).unwrap().script
        }

        fn buffer(&self) -> String {
            self.ctx
                .data_mut(|d| d.get_temp::<PanelDraft>(draft_key()))
                .map_or_else(|| self.committed().to_owned(), |draft| draft.buffer)
        }
    }

    fn command() -> egui::Modifiers {
        egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        }
    }

    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn japanese_multiline_paste_copy_and_apply() {
        let mut f = Fixture::new();
        f.focus();
        let text = "日本語\r\n\n  二行目🙂\n";
        f.paste(text);
        assert_eq!(f.buffer(), text);
        assert_eq!(f.committed(), "元の文字");
        f.select_all();
        let output = f.frame(vec![egui::Event::Copy]);
        assert!(
            output.platform_output.commands.iter().any(
                |command| matches!(command, egui::OutputCommand::CopyText(value) if value == text)
            )
        );
        f.click(f.rects[1].center());
        assert_eq!(f.committed(), text);
    }

    #[test]
    fn enter_inserts_newline_and_control_enter_commits_without_an_extra_line() {
        let mut f = Fixture::new();
        f.focus();
        f.paste("一行");
        f.frame(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
        f.frame(vec![egui::Event::Text("二行".into())]);
        assert_eq!(f.buffer(), "一行\n二行");
        assert_eq!(f.committed(), "元の文字");
        f.frame(vec![key(egui::Key::Enter, command())]);
        assert_eq!(f.committed(), "一行\n二行");
    }

    #[test]
    fn focus_loss_and_cancel_button_leave_committed_text_untouched() {
        let mut f = Fixture::new();
        f.focus();
        f.paste("破棄する\n文章");
        f.click(egui::pos2(890., 690.));
        assert_eq!(f.committed(), "元の文字");
        assert_eq!(f.buffer(), "破棄する\n文章");
        f.click(f.rects[2].center());
        f.frame(vec![]);
        assert_eq!(f.committed(), "元の文字");
        assert_eq!(f.buffer(), "元の文字");
    }

    #[test]
    fn escape_discards_draft() {
        let mut f = Fixture::new();
        f.focus();
        f.paste("キャンセル");
        f.frame(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
        f.frame(vec![]);
        assert_eq!(f.buffer(), "元の文字");
        assert_eq!(f.committed(), "元の文字");
    }

    #[test]
    fn byte_limit_rejects_overflow_and_allows_exact_limit_and_empty() {
        let mut f = Fixture::new();
        f.focus();
        let exact = "あ".repeat(MAX_TEXT_BYTES / 3) + &"a".repeat(MAX_TEXT_BYTES % 3);
        assert_eq!(exact.len(), MAX_TEXT_BYTES);
        f.paste(&(exact.clone() + "x"));
        f.frame(vec![key(egui::Key::Enter, command())]);
        assert_eq!(f.committed(), "元の文字");
        f.paste(&exact);
        f.frame(vec![key(egui::Key::Enter, command())]);
        assert_eq!(f.committed(), exact);
        f.focus();
        f.select_all();
        f.frame(vec![key(egui::Key::Backspace, egui::Modifiers::NONE)]);
        f.frame(vec![key(egui::Key::Enter, command())]);
        assert_eq!(f.committed(), "");
    }

    #[test]
    fn replacement_with_same_id_and_value_does_not_reuse_draft() {
        let mut f = Fixture::new();
        f.focus();
        f.paste("旧作品だけの編集");
        clear_panel_editor(&f.ctx);
        let mut replacement = Graph::default();
        let id = replacement.add(NodeKind::TextPanel, [0., 0.]).unwrap();
        assert_eq!(id, f.id);
        replacement.node_mut(id).unwrap().script = "元の文字".into();
        f.graph = replacement;
        f.frame(vec![]);
        assert_eq!(f.buffer(), "元の文字");
        assert_eq!(f.committed(), "元の文字");
    }

    #[test]
    fn changing_selection_or_committed_value_retires_old_draft() {
        let mut f = Fixture::new();
        f.focus();
        f.paste("古い草稿");
        let old = f.id;
        f.id = f.graph.add(NodeKind::TextPanel, [0., 0.]).unwrap();
        f.frame(vec![]);
        f.id = old;
        f.frame(vec![]);
        assert_eq!(f.buffer(), "元の文字");
        f.focus();
        f.paste("別の草稿");
        f.graph.node_mut(old).unwrap().script = "外部更新".into();
        f.frame(vec![]);
        assert_eq!(f.buffer(), "外部更新");
    }

    #[test]
    fn ime_confirmation_does_not_commit_panel_or_insert_newline() {
        let mut f = Fixture::new();
        f.focus();
        f.select_all();
        f.frame(vec![
            egui::Event::Ime(egui::ImeEvent::Enabled),
            egui::Event::Ime(egui::ImeEvent::Preedit("にほん".into())),
        ]);
        assert_eq!(f.committed(), "元の文字");
        f.frame(vec![
            egui::Event::Ime(egui::ImeEvent::Commit("日本".into())),
            key(egui::Key::Enter, egui::Modifiers::NONE),
        ]);
        assert_eq!(f.buffer(), "日本");
        assert_eq!(f.committed(), "元の文字");
        f.frame(vec![key(egui::Key::Enter, command())]);
        assert_eq!(f.committed(), "日本");
    }
}
