//! Access annotations even when their canvas hit areas overlap.
//! The existing vectors are the display order (back to front). No new graph fields.
use eframe::egui;
use nodes::{
    annotations::{self, GROUP_COLORS, MAX_GROUP_NAME_BYTES, MAX_NOTE_BYTES},
    model::{Graph, NodeId},
};
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
pub(super) enum Action {
    SelectGroup(usize),
    GroupOrder { index: usize, front: bool },
    NoteOrder { index: usize, front: bool },
}

/// Preserve every other item's relative order, without allocating or changing its contents.
fn move_to_edge<T>(items: &mut [T], index: usize, front: bool) -> bool {
    if index >= items.len() {
        return false;
    }
    if front {
        if index + 1 == items.len() {
            return false;
        }
        items[index..].rotate_left(1);
    } else {
        if index == 0 {
            return false;
        }
        items[..=index].rotate_right(1);
    }
    true
}

impl Action {
    /// Return true only when note indices changed: the canvas must end in-place note editing.
    pub(super) fn apply(self, graph: &mut Graph, selected: &mut BTreeSet<NodeId>) -> bool {
        match self {
            Self::SelectGroup(index) => {
                if let Some(group) = graph.groups.get(index) {
                    let members: BTreeSet<_> = group.nodes.iter().copied().collect();
                    *selected = graph
                        .nodes
                        .iter()
                        .filter_map(|node| members.contains(&node.id).then_some(node.id))
                        .collect();
                }
                false
            }
            Self::GroupOrder { index, front } => {
                move_to_edge(&mut graph.groups, index, front);
                false
            }
            Self::NoteOrder { index, front } => move_to_edge(&mut graph.notes, index, front),
        }
    }
}

fn preview(text: &str, fallback: &str) -> String {
    let first = crate::ui_polish::one_line(text, 32);
    if first.trim().is_empty() {
        fallback.to_owned()
    } else {
        first
    }
}

fn bound_text(text: &mut String, max: usize) {
    if text.len() > max || text.contains('\0') {
        *text = annotations::truncate_bytes(text, max);
    }
}

fn order_buttons(ui: &mut egui::Ui, index: usize, len: usize) -> Option<bool> {
    let mut result = None;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(index + 1 < len, egui::Button::new("最前面"))
            .clicked()
        {
            result = Some(true);
        }
        if ui
            .add_enabled(index > 0, egui::Button::new("最背面"))
            .clicked()
        {
            result = Some(false);
        }
    });
    result
}

// A submenu with editable controls must stay open on inside clicks, unlike a
// command-only submenu. Selection and reorder close it explicitly.
fn editor_menu(ui: &mut egui::Ui, title: &str, content: impl FnOnce(&mut egui::Ui)) {
    let _ = egui::containers::menu::SubMenuButton::new(title)
        .config(
            egui::containers::menu::MenuConfig::new()
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
        )
        .ui(ui, content);
}

/// Open from the empty-canvas context menu. The list is independent of the
/// viewport, and includes covered/offscreen annotations. Apply reorder only
/// after finishing the iteration, then close the popup before reusing indices.
pub(super) fn show(ui: &mut egui::Ui, graph: &mut Graph) -> Option<Action> {
    let mut action = None;
    if !graph.groups.is_empty() {
        editor_menu(ui, "グループ一覧・編集", |ui| {
            ui.set_min_width(260.);
            ui.label("前面から順に表示（ノードより背面）");
            let len = graph.groups.len();
            egui::ScrollArea::vertical()
                .max_height(320.)
                .show(ui, |ui| {
                    for (index, group) in graph.groups.iter_mut().enumerate().rev() {
                        let title = format!("{} · {}", index + 1, preview(&group.name, "グループ"));
                        egui::CollapsingHeader::new(title)
                            .id_salt(("annotation_group", index))
                            .show(ui, |ui| {
                                if ui.button("メンバーを選択").clicked() {
                                    action = Some(Action::SelectGroup(index));
                                }
                                ui.label("グループ名");
                                if ui.text_edit_singleline(&mut group.name).changed() {
                                    bound_text(&mut group.name, MAX_GROUP_NAME_BYTES);
                                }
                                ui.horizontal_wrapped(|ui| {
                                    for (&color, label) in GROUP_COLORS
                                        .iter()
                                        .zip(["緑", "青", "橙", "紫", "赤", "灰"])
                                    {
                                        let label = egui::RichText::new(label).color(
                                            egui::Color32::from_rgb(color[0], color[1], color[2]),
                                        );
                                        if ui
                                            .selectable_label(group.color == color, label)
                                            .clicked()
                                        {
                                            group.color = color;
                                        }
                                    }
                                });
                                if let Some(front) = order_buttons(ui, index, len) {
                                    action = Some(Action::GroupOrder { index, front });
                                }
                            });
                    }
                });
            if action.is_some() {
                ui.close();
            }
        });
    }
    if !graph.notes.is_empty() {
        editor_menu(ui, "メモ一覧・編集", |ui| {
            ui.set_min_width(260.);
            ui.label("前面から順に表示（メモ同士）");
            let len = graph.notes.len();
            egui::ScrollArea::vertical()
                .max_height(320.)
                .show(ui, |ui| {
                    for (index, note) in graph.notes.iter_mut().enumerate().rev() {
                        let title = format!("{} · {}", index + 1, preview(&note.text, "空のメモ"));
                        egui::CollapsingHeader::new(title)
                            .id_salt(("annotation_note", index))
                            .show(ui, |ui| {
                                if ui
                                    .add(
                                        egui::TextEdit::multiline(&mut note.text)
                                            .desired_rows(3)
                                            .desired_width(240.),
                                    )
                                    .changed()
                                {
                                    bound_text(&mut note.text, MAX_NOTE_BYTES);
                                }
                                if let Some(front) = order_buttons(ui, index, len) {
                                    action = Some(Action::NoteOrder { index, front });
                                }
                            });
                    }
                });
            if action.is_some() {
                ui.close();
            }
        });
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{GraphCanvas, group_rect, to_screen};
    use nodes::{model::NodeKind, persistence::Project};

    #[test]
    fn annotation_order_is_stable_and_noop_at_edges_or_invalid_index() {
        let mut items = [0, 1, 2, 3];
        assert!(move_to_edge(&mut items, 1, true));
        assert_eq!(items, [0, 2, 3, 1]);
        assert!(move_to_edge(&mut items, 2, false));
        assert_eq!(items, [3, 0, 2, 1]);
        assert!(!move_to_edge(&mut items, 0, false));
        assert!(!move_to_edge(&mut items, 3, true));
        assert!(!move_to_edge(&mut items, 4, false));
        assert!(!move_to_edge::<u8>(&mut [], 0, true));
        assert_eq!(items, [3, 0, 2, 1]);
    }

    #[test]
    fn annotation_order_and_selection_preserve_graph_and_roundtrip() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [100., 100.]).unwrap();
        let b = graph.add(NodeKind::Add, [340., 120.]).unwrap();
        let c = graph.add(NodeKind::Number, [340., 260.]).unwrap();
        graph.connect(a, b, "a").unwrap();
        annotations::add_group(&mut graph, &[a, b], "同名").unwrap();
        annotations::add_group(&mut graph, &[a, c], "同名").unwrap();
        annotations::add_group(&mut graph, &[b, c], "最後").unwrap();
        annotations::add_note(&mut graph, "説明 A\n二行目", [50., 50.]).unwrap();
        annotations::add_note(&mut graph, "説明 B", [50., 50.]).unwrap();
        annotations::add_note(&mut graph, "説明 C", [50., 50.]).unwrap();
        let original_nodes = graph.nodes.clone();
        let original_groups = graph.groups.clone();
        let original_notes = graph.notes.clone();
        let mut selected = BTreeSet::from([c]);
        let front = Action::GroupOrder {
            index: 0,
            front: true,
        };
        assert!(!front.apply(&mut graph, &mut selected));
        assert_eq!(
            graph.groups,
            vec![
                original_groups[1].clone(),
                original_groups[2].clone(),
                original_groups[0].clone(),
            ]
        );
        let back = Action::NoteOrder {
            index: 1,
            front: false,
        };
        assert!(back.apply(&mut graph, &mut selected));
        assert_eq!(
            graph.notes,
            vec![
                original_notes[1].clone(),
                original_notes[0].clone(),
                original_notes[2].clone(),
            ]
        );
        assert!(!Action::SelectGroup(2).apply(&mut graph, &mut selected));
        assert_eq!(selected, BTreeSet::from([a, b]));
        assert!(!Action::SelectGroup(99).apply(&mut graph, &mut selected));
        assert_eq!(selected, BTreeSet::from([a, b]));
        assert_eq!(graph.nodes, original_nodes);
        let project = Project::new("annotation order fixture", graph);
        project.validate().unwrap();
        let encoded = serde_json::to_string(&project).unwrap();
        let decoded: Project = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, project);
    }

    #[test]
    fn selection_ignores_stale_members_and_deduplicates_legacy_ids() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Number, [20., 20.]).unwrap();
        annotations::add_group(&mut graph, &[a], "legacy").unwrap();
        graph.groups[0].nodes.extend([a, 999]);
        let mut selected = BTreeSet::from([b]);
        Action::SelectGroup(0).apply(&mut graph, &mut selected);
        assert_eq!(selected, BTreeSet::from([a]));
        assert_eq!(graph.groups[0].nodes, vec![a, a, 999]);
    }

    #[test]
    fn text_editor_keeps_utf8_and_removes_nul_with_existing_limits() {
        let mut name = "名前\0".to_owned() + "あ".repeat(MAX_GROUP_NAME_BYTES).as_str();
        bound_text(&mut name, MAX_GROUP_NAME_BYTES);
        assert!(name.starts_with("名前"));
        assert!(name.len() <= MAX_GROUP_NAME_BYTES);
        assert!(!name.contains('\0'));
        let mut note = "説明\n二行目\0".to_owned();
        bound_text(&mut note, MAX_NOTE_BYTES);
        assert_eq!(note, "説明\n二行目");
        let mut note = "漢".repeat(MAX_NOTE_BYTES);
        bound_text(&mut note, MAX_NOTE_BYTES);
        assert_eq!(note.len(), MAX_NOTE_BYTES / 3 * 3);
    }

    fn frame(
        ctx: &egui::Context,
        canvas: &mut GraphCanvas,
        project: &mut Project,
        events: Vec<egui::Event>,
    ) {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 550.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    canvas.show(ui, project, None, false);
                });
            },
        );
    }

    #[test]
    fn overlapping_group_bands_drag_only_front_members_at_three_zooms() {
        for zoom in [0.75, 1., 1.25] {
            let ctx = egui::Context::default();
            let mut canvas = GraphCanvas::default();
            let mut graph = Graph::default();
            let a = graph.add(NodeKind::Number, [100., 100.]).unwrap();
            let b = graph.add(NodeKind::Number, [340., 120.]).unwrap();
            let c = graph.add(NodeKind::Number, [340., 260.]).unwrap();
            annotations::add_group(&mut graph, &[a, b], "target").unwrap();
            annotations::add_group(&mut graph, &[a, c], "cover").unwrap();
            let mut project = Project::new("overlap fixture", graph);
            project.pan = [0., 0.];
            project.zoom = zoom;
            Action::GroupOrder {
                index: 0,
                front: true,
            }
            .apply(&mut project.graph, &mut canvas.selected);
            frame(&ctx, &mut canvas, &mut project, vec![]);
            frame(&ctx, &mut canvas, &mut project, vec![]);
            let rect = canvas.last_rect.unwrap();
            let target = group_rect(&project, &canvas.node_indices, &[a, b], rect).unwrap();
            let cover = group_rect(&project, &canvas.node_indices, &[a, c], rect).unwrap();
            assert_eq!(target.min, cover.min);
            let start = target.min + egui::vec2(44., 12. * zoom);
            let end = start + egui::vec2(18., 6.);
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            for events in [
                vec![egui::Event::PointerMoved(start)],
                vec![button(start, true)],
                vec![egui::Event::PointerMoved(end)],
                vec![button(end, false)],
            ] {
                frame(&ctx, &mut canvas, &mut project, events);
            }
            assert_eq!(canvas.selected, BTreeSet::from([a, b]));
            for (id, x, y) in [(a, 100., 100.), (b, 340., 120.)] {
                let pos = project.graph.node(id).unwrap().position;
                assert!((pos[0] - x - 18. / zoom).abs() < 0.0001);
                assert!((pos[1] - y - 6. / zoom).abs() < 0.0001);
            }
            assert_eq!(project.graph.node(c).unwrap().position, [340., 260.]);
        }
    }

    #[test]
    fn reordered_overlapping_notes_edit_the_front_note_only() {
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas::default();
        let mut graph = Graph::default();
        annotations::add_note(&mut graph, "target", [120., 100.]).unwrap();
        annotations::add_note(&mut graph, "cover", [120., 100.]).unwrap();
        let mut project = Project::new("note overlap fixture", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let front = Action::NoteOrder {
            index: 0,
            front: true,
        };
        assert!(front.apply(&mut project.graph, &mut canvas.selected));
        frame(&ctx, &mut canvas, &mut project, vec![]);
        frame(&ctx, &mut canvas, &mut project, vec![]);
        let pos = to_screen(
            [120., 100.],
            canvas.last_rect.unwrap(),
            project.pan,
            project.zoom,
        ) + egui::vec2(42., 19.);
        frame(
            &ctx,
            &mut canvas,
            &mut project,
            vec![egui::Event::PointerMoved(pos)],
        );
        for _ in 0..2 {
            for pressed in [true, false] {
                frame(
                    &ctx,
                    &mut canvas,
                    &mut project,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        }
        frame(&ctx, &mut canvas, &mut project, vec![]);
        assert_eq!(canvas.editing_note, Some(1));
        assert!(ctx.wants_keyboard_input());
        frame(
            &ctx,
            &mut canvas,
            &mut project,
            vec![egui::Event::Text(" added ".into())],
        );
        assert_eq!(project.graph.notes[0].text, "cover");
        assert!(project.graph.notes[1].text.contains(" added "));
        assert_eq!(project.graph.notes[0].position, [120., 100.]);
        assert_eq!(project.graph.notes[1].position, [120., 100.]);
    }
}
