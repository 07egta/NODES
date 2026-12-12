//! Session-only transaction around the existing validated inspector name field.

use super::{NodeId, egui, inspector_node_name};

#[derive(Clone)]
struct NameDraft {
    node: NodeId,
    revision: u64,
    started: u64,
    last_seen: u64,
    original: String,
    text: String,
}

/// Only an explicit confirmation publishes a display name. The existing field
/// still owns the UTF-8 byte limit and its feedback; IME handling is unchanged.
pub(super) fn show(ui: &mut egui::Ui, id: NodeId, revision: u64, name: &mut String) {
    let key = egui::Id::new("inspector_node_name_transaction");
    let frame = ui.ctx().cumulative_frame_nr();
    let pending = ui
        .data(|data| data.get_temp::<NameDraft>(key))
        .filter(|draft| {
            draft.node == id
                && draft.revision == revision
                && draft.original == *name
                && (draft.last_seen == frame || draft.last_seen.checked_add(1) == Some(frame))
        });

    if let Some(mut draft) = pending {
        let (apply, cancel) = ui
            .push_id(("node_name_transaction", id, draft.started), |ui| {
                inspector_node_name(ui, id, &mut draft.text);
                ui.horizontal(|ui| {
                    let apply = ui.button("確定").clicked();
                    let cancel = ui.button("キャンセル").clicked();
                    (apply, cancel)
                })
                .inner
            })
            .inner;

        if apply || cancel {
            if apply && !cancel {
                *name = draft.text;
            }
            ui.data_mut(|data| data.remove::<NameDraft>(key));
            ui.ctx().request_repaint();
        } else {
            draft.last_seen = frame;
            ui.data_mut(|data| data.insert_temp(key, draft));
        }
    } else {
        // Selection changes, hidden inspector frames, document replacement and
        // undo/redo invalidate a draft instead of applying it to another node.
        ui.data_mut(|data| data.remove::<NameDraft>(key));
        ui.label("名前");
        ui.label(if name.is_empty() {
            "(空の名前)"
        } else {
            name.as_str()
        });
        if ui.button("名前を編集").clicked() {
            ui.data_mut(|data| {
                data.insert_temp(
                    key,
                    NameDraft {
                        node: id,
                        revision,
                        started: frame,
                        last_seen: frame,
                        original: name.clone(),
                        text: name.clone(),
                    },
                );
            });
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::same_calculation;
    use nodes::{
        model::{Graph, NodeKind},
        persistence::{self, Project},
    };

    struct Fixture {
        ctx: egui::Context,
        project: Project,
        source: NodeId,
        peer: NodeId,
        target: NodeId,
        selected: Option<NodeId>,
        revision: u64,
    }

    impl Fixture {
        fn new() -> Self {
            let mut graph = Graph::default();
            let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
            let peer = graph.add(NodeKind::Number, [0., 200.]).unwrap();
            let target = graph.add(NodeKind::Add, [300., 0.]).unwrap();
            let sink = graph.add(NodeKind::Add, [600., 0.]).unwrap();
            graph.node_mut(source).unwrap().name = "変更前".into();
            graph.node_mut(peer).unwrap().name = "同じ名前".into();
            graph.connect(source, target, "a").unwrap();
            graph.connect(peer, target, "b").unwrap();
            graph.connect(target, sink, "a").unwrap();
            Self {
                ctx: egui::Context::default(),
                project: Project::new("表示名編集fixture", graph),
                source,
                peer,
                target,
                selected: Some(source),
                revision: 0,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., 400.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if let Some(id) = self.selected {
                            let node = self.project.graph.node_mut(id).unwrap();
                            show(ui, id, self.revision, &mut node.name);
                        }
                    });
                },
            )
        }

        fn click_text(&mut self, text: &str) {
            let point = find_text(&self.frame(vec![]), text)
                .unwrap_or_else(|| panic!("widget not found: {text}"));
            self.frame(vec![egui::Event::PointerMoved(point)]);
            for pressed in [true, false] {
                self.frame(vec![egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
        }

        fn begin(&mut self) {
            let id = self.selected.unwrap();
            let original = self.project.graph.node(id).unwrap().name.clone();
            self.click_text("名前を編集");
            self.click_text(&original);
            assert!(self.ctx.wants_keyboard_input());
        }

        fn replace(&mut self, text: String) {
            let mut events = vec![egui::Event::Key {
                key: egui::Key::A,
                physical_key: Some(egui::Key::A),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }];
            if text.is_empty() {
                events.push(egui::Event::Key {
                    key: egui::Key::Backspace,
                    physical_key: Some(egui::Key::Backspace),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            } else {
                events.push(egui::Event::Paste(text));
            }
            self.frame(events);
        }

        fn assert_only_name_changed(&self, before: &Project, name: &str) {
            let mut expected = before.clone();
            expected.graph.node_mut(self.source).unwrap().name = name.into();
            assert_eq!(self.project, expected);
            assert!(same_calculation(&before.graph, &self.project.graph));
            let bytes = persistence::encode_normal_copy(&self.project).unwrap();
            assert_eq!(persistence::decode_project(&bytes).unwrap(), expected);
        }
    }

    fn find_text(output: &egui::FullOutput, text: &str) -> Option<egui::Pos2> {
        fn find(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == text => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, text)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|shape| find(&shape.shape, text))
    }

    #[test]
    fn duplicate_japanese_name_commits_without_retargeting_wires() {
        let mut f = Fixture::new();
        let before = f.project.clone();
        f.begin();
        f.replace("同じ名前".into());
        assert_eq!(f.project, before, "typing is not a project edit");
        f.click_text("確定");
        f.assert_only_name_changed(&before, "同じ名前");
        let target = f.project.graph.node(f.target).unwrap();
        assert_eq!(target.inputs["a"], f.source);
        assert_eq!(target.inputs["b"], f.peer);
    }

    #[test]
    fn cancel_long_draft_then_commit_empty_name() {
        let mut f = Fixture::new();
        let before = f.project.clone();
        f.begin();
        f.replace("設計".repeat(80)); // 480 UTF-8 bytes.
        assert_eq!(f.project, before);
        f.click_text("キャンセル");
        assert_eq!(f.project, before);
        f.begin();
        f.replace(String::new());
        assert_eq!(f.project, before);
        f.click_text("確定");
        f.assert_only_name_changed(&before, "");
        assert!(find_text(&f.frame(vec![]), "(空の名前)").is_some());
    }

    #[test]
    fn commit_long_draft_and_keep_exact_unicode_name() {
        let mut f = Fixture::new();
        let before = f.project.clone();
        let name = "設計".repeat(85) + "AB"; // 512 UTF-8 bytes.
        f.begin();
        f.replace(name.clone());
        assert_eq!(f.project, before);
        f.click_text("確定");
        f.assert_only_name_changed(&before, &name);
    }

    #[test]
    fn rejected_paste_cannot_be_published_by_confirm() {
        let mut f = Fixture::new();
        let before = f.project.clone();
        f.begin();
        f.replace("名称".repeat(86)); // 516 UTF-8 bytes.
        assert_eq!(f.project, before);
        f.click_text("確定");
        assert_eq!(f.project, before);
        assert!(f.project.validate().is_ok());
    }

    #[test]
    fn stale_draft_cannot_follow_selection_revision_or_hidden_inspector() {
        let mut f = Fixture::new();
        let before = f.project.clone();
        for reason in 0..3 {
            f.begin();
            f.replace("破棄する変更".into());
            match reason {
                0 => {
                    f.selected = Some(f.peer);
                    f.frame(vec![]);
                    f.selected = Some(f.source);
                }
                1 => f.revision += 1,
                _ => {
                    f.selected = None;
                    f.frame(vec![]);
                    f.selected = Some(f.source);
                }
            }
            let reopened = f.frame(vec![]);
            assert!(find_text(&reopened, "名前を編集").is_some());
            assert!(find_text(&reopened, "キャンセル").is_none());
            assert_eq!(f.project, before);
        }
    }
}
