//! Explicit, field-local multi-selection inspector controls. Shortcut semantics
//! and the app's existing edit tracking remain outside this module.
use crate::theme;
use eframe::egui;
use nodes::model::{Graph, NodeId};
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
enum Flag {
    Enabled,
    Preview,
}

#[derive(Debug, PartialEq, Eq)]
struct SelectionFlags {
    total: usize,
    enabled: usize,
    visible: usize,
}

fn selection_flags(graph: &Graph, selected: &BTreeSet<NodeId>) -> Option<SelectionFlags> {
    if selected.len() < 2 {
        return None;
    }
    let mut state = SelectionFlags {
        total: 0,
        enabled: 0,
        visible: 0,
    };
    for node in graph.nodes.iter().filter(|n| selected.contains(&n.id)) {
        state.total += 1;
        state.enabled += usize::from(!node.off);
        state.visible += usize::from(node.preview);
    }
    // Never silently edit a subset of a selection containing a deleted ID.
    (state.total == selected.len()).then_some(state)
}

fn state_label(count: usize, total: usize, on: &str, off: &str) -> String {
    let state = if count == total {
        on
    } else if count == 0 {
        off
    } else {
        "異なる値"
    };
    format!("{state}（{count}/{total}）")
}

fn apply_flag(graph: &mut Graph, selected: &BTreeSet<NodeId>, flag: Flag, value: bool) -> bool {
    let Some(state) = selection_flags(graph, selected) else {
        return false;
    };
    let count = match flag {
        Flag::Enabled => state.enabled,
        Flag::Preview => state.visible,
    };
    if (value && count == state.total) || (!value && count == 0) {
        return false;
    }
    for node in graph.nodes.iter_mut().filter(|n| selected.contains(&n.id)) {
        match flag {
            Flag::Enabled => node.off = !value,
            Flag::Preview => node.preview = value,
        }
    }
    true
}

/// Render the real Inspector rows; responses also allow headless pointer tests
/// to exercise the same controls rather than a separate simulated editor.
pub(super) fn show(
    ui: &mut egui::Ui,
    graph: &mut Graph,
    selected: &BTreeSet<NodeId>,
) -> Option<[egui::Response; 4]> {
    let Some(state) = selection_flags(graph, selected) else {
        ui.label(theme::small(
            "選択状態を確認できません。選び直してください。",
        ));
        return None;
    };
    let [enable, disable] = flag_row(ui, graph, selected, Flag::Enabled, &state);
    let [show, hide] = flag_row(ui, graph, selected, Flag::Preview, &state);
    Some([enable, disable, show, hide])
}

fn flag_row(
    ui: &mut egui::Ui,
    graph: &mut Graph,
    selected: &BTreeSet<NodeId>,
    flag: Flag,
    state: &SelectionFlags,
) -> [egui::Response; 2] {
    let (label, count, on, off) = match flag {
        Flag::Enabled => ("有効状態", state.enabled, "すべて有効", "すべて無効"),
        Flag::Preview => ("3D表示", state.visible, "すべて表示", "すべて非表示"),
    };
    ui.label(theme::small(format!(
        "{label}: {}",
        state_label(count, state.total, on, off)
    )));
    let buttons = ui
        .horizontal_wrapped(|ui| {
            [
                ui.add_enabled(count != state.total, egui::Button::new(on)),
                ui.add_enabled(count != 0, egui::Button::new(off)),
            ]
        })
        .inner;
    let target = if buttons[0].clicked() {
        Some(true)
    } else if buttons[1].clicked() {
        Some(false)
    } else {
        None
    };
    if let Some(value) = target
        && apply_flag(graph, selected, flag, value)
    {
        ui.ctx().request_repaint();
    }
    buttons
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::NodeKind;

    fn fixture() -> (Graph, NodeId, NodeId, NodeId) {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let a = graph.add(NodeKind::Add, [20., 40.]).unwrap();
        let b = graph.add(NodeKind::Number, [60., 80.]).unwrap();
        graph.connect(source, a, "a").unwrap();
        let first = graph.node_mut(a).unwrap();
        first.name = "加算 A".into();
        first.params.insert("b".into(), 42.);
        first.off = true;
        first.preview = true;
        let second = graph.node_mut(b).unwrap();
        second.name = "数値 B".into();
        second.params.insert("value".into(), -3.);
        second.off = false;
        second.preview = false;
        (graph, a, b, source)
    }

    fn frame(
        ctx: &egui::Context,
        graph: &mut Graph,
        selected: &BTreeSet<NodeId>,
        events: Vec<egui::Event>,
    ) -> Option<[egui::Response; 4]> {
        let mut responses = None;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800., 600.),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                responses = show(ui, graph, selected);
            });
        });
        responses
    }

    fn click(ctx: &egui::Context, graph: &mut Graph, selected: &BTreeSet<NodeId>, index: usize) {
        let responses = frame(ctx, graph, selected, Vec::new()).unwrap();
        assert!(responses[index].enabled());
        let pos = responses[index].rect.center();
        for pressed in [true, false] {
            let _ = frame(
                ctx,
                graph,
                selected,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    }

    #[test]
    fn mixed_state_and_uniform_labels() {
        let (graph, a, b, _) = fixture();
        let selected = BTreeSet::from([a, b]);
        assert_eq!(
            selection_flags(&graph, &selected),
            Some(SelectionFlags {
                total: 2,
                enabled: 1,
                visible: 1,
            })
        );
        assert_eq!(
            state_label(1, 2, "すべて有効", "すべて無効"),
            "異なる値（1/2）"
        );
        assert_eq!(
            state_label(2, 2, "すべて有効", "すべて無効"),
            "すべて有効（2/2）"
        );
        assert_eq!(
            state_label(0, 2, "すべて表示", "すべて非表示"),
            "すべて非表示（0/2）"
        );
    }

    #[test]
    fn pointer_edits_only_the_explicit_flag_for_selected_nodes() {
        let (mut graph, a, b, _) = fixture();
        let selected = BTreeSet::from([a, b]);
        let ctx = egui::Context::default();
        let mut expected = graph.clone();

        // Rendering mixed values and passing frames never writes a default.
        for _ in 0..2 {
            let responses = frame(&ctx, &mut graph, &selected, Vec::new()).unwrap();
            assert!(responses.iter().all(egui::Response::enabled));
        }
        assert_eq!(graph, expected);

        click(&ctx, &mut graph, &selected, 0);
        expected.node_mut(a).unwrap().off = false;
        assert_eq!(graph, expected);
        let responses = frame(&ctx, &mut graph, &selected, Vec::new()).unwrap();
        assert!(!responses[0].enabled());
        assert!(responses[1].enabled());

        click(&ctx, &mut graph, &selected, 2);
        expected.node_mut(b).unwrap().preview = true;
        assert_eq!(graph, expected);
        let responses = frame(&ctx, &mut graph, &selected, Vec::new()).unwrap();
        assert!(!responses[2].enabled());

        click(&ctx, &mut graph, &selected, 1);
        for id in [a, b] {
            expected.node_mut(id).unwrap().off = true;
        }
        assert_eq!(graph, expected);

        click(&ctx, &mut graph, &selected, 3);
        for id in [a, b] {
            expected.node_mut(id).unwrap().preview = false;
        }
        assert_eq!(graph, expected);
        let responses = frame(&ctx, &mut graph, &selected, Vec::new()).unwrap();
        assert!(!responses[1].enabled());
        assert!(!responses[3].enabled());
    }

    #[test]
    fn stale_empty_single_and_noop_edits_preserve_graph() {
        let (mut graph, a, b, source) = fixture();
        let selected = BTreeSet::from([a, b]);
        assert!(apply_flag(&mut graph, &selected, Flag::Enabled, true));
        let before = graph.clone();
        assert!(!apply_flag(&mut graph, &selected, Flag::Enabled, true));
        assert_eq!(graph, before);

        graph.remove(b);
        let before = graph.clone();
        let ctx = egui::Context::default();
        for ids in [selected, BTreeSet::new(), BTreeSet::from([a])] {
            assert!(frame(&ctx, &mut graph, &ids, Vec::new()).is_none());
            assert!(!apply_flag(&mut graph, &ids, Flag::Preview, false));
            assert_eq!(graph, before);
        }
        // A new valid selection is derived from live state, not cached values.
        let current = BTreeSet::from([a, source]);
        assert!(frame(&ctx, &mut graph, &current, Vec::new()).is_some());
        assert_eq!(graph, before);
    }
}
