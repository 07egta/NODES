//! Display-only treatment of the existing "値として固定" output snapshot.
//! This is not a position lock, a permission or a new editing state.

use eframe::egui::{self, Color32, Pos2, Shape, Stroke};
use nodes::model::{Graph, NodeId};
use std::collections::BTreeSet;

/// A fixed output is a stored value. The node may still be moved or selected.
pub(crate) fn value_lock_label(fixed: bool) -> &'static str {
    if fixed {
        "値を固定中（保存された出力値を使用・位置は移動可能）"
    } else {
        "値は未固定（入力から計算）"
    }
}

/// Only count live selected nodes. An empty or stale selection displays no badge.
/// Groups and notes have no equivalent baked state and are intentionally excluded.
pub(crate) fn selection_summary(
    graph: &Graph,
    selected: &BTreeSet<NodeId>,
) -> Option<&'static str> {
    let mut fixed = 0usize;
    let mut total = 0usize;
    for node in &graph.nodes {
        if selected.contains(&node.id) {
            total += 1;
            fixed += usize::from(node.baked.is_some());
        }
    }
    match (fixed, total) {
        (_, 0) => None,
        (0, _) => Some("選択中：すべて値は未固定"),
        (a, b) if a == b => Some("選択中：すべて値を固定中"),
        _ => Some("選択中：値の固定・未固定が混在"),
    }
}

/// Small closed-padlock glyph on the header. Its ink is theme-owned; no
/// pointer response, state mutation, or extra card/port area is introduced.
pub(crate) fn paint_value_lock(
    painter: &egui::Painter,
    card_top_left: Pos2,
    zoom: f32,
    ink: Color32,
) {
    if !zoom.is_finite() || zoom <= 0.0 {
        return;
    }
    // Keep it left of the existing selected-help and preview-eye affordances,
    // and right of the clipped title; at overview LOD this remains visible.
    let at = card_top_left + egui::vec2(161., 20.) * zoom;
    let stroke = Stroke::new((1.7 * zoom).max(0.8), ink);
    painter.add(Shape::line(
        [
            at + egui::vec2(-4.0, -1.5) * zoom,
            at + egui::vec2(-4.0, -5.0) * zoom,
            at + egui::vec2(-2.0, -7.0) * zoom,
            at + egui::vec2(2.0, -7.0) * zoom,
            at + egui::vec2(4.0, -5.0) * zoom,
            at + egui::vec2(4.0, -1.5) * zoom,
        ]
        .to_vec(),
        stroke,
    ));
    painter.rect_stroke(
        egui::Rect::from_center_size(
            at + egui::vec2(0., 3.) * zoom,
            egui::vec2(12., 9.) * zoom,
        ),
        1.5 * zoom,
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.circle_filled(
        at + egui::vec2(0., 3.) * zoom,
        (1.1 * zoom).max(0.5),
        ink,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{self, Mode};
    use nodes::model::{Baked, NodeKind};

    fn fixture() -> (Graph, BTreeSet<NodeId>, [NodeId; 3]) {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Add, [300., 30.]).unwrap();
        let c = graph.add(NodeKind::Circle, [600., 30.]).unwrap();
        graph.node_mut(b).unwrap().baked = Some(Baked {
            inputs: Default::default(),
            data: serde_json::Value::Null,
        });
        (graph, BTreeSet::new(), [a, b, c])
    }

    #[test]
    fn existing_fixed_value_state_and_unfixed_value_label_are_distinct() {
        assert!(value_lock_label(true).contains("固定中"));
        assert!(value_lock_label(false).contains("未固定"));
        assert!(value_lock_label(true).contains("位置は移動可能"));
    }

    #[test]
    fn selection_mixed_all_fixed_all_unfixed_and_stale_ids() {
        let (graph, mut selection, [a, b, c]) = fixture();
        assert_eq!(selection_summary(&graph, &selection), None);
        selection.insert(999_999);
        assert_eq!(selection_summary(&graph, &selection), None);
        selection.insert(a);
        selection.insert(c);
        assert_eq!(
            selection_summary(&graph, &selection),
            Some("選択中：すべて値は未固定")
        );
        selection.clear();
        selection.insert(b);
        assert_eq!(
            selection_summary(&graph, &selection),
            Some("選択中：すべて値を固定中")
        );
        selection.insert(a);
        assert_eq!(
            selection_summary(&graph, &selection),
            Some("選択中：値の固定・未固定が混在")
        );
    }

    #[test]
    fn selection_render_query_does_not_change_graph_or_wires() {
        let (graph, mut selection, [a, b, _]) = fixture();
        selection.extend([a, b]);
        let original = graph.clone();
        for _ in 0..3 {
            assert_eq!(
                selection_summary(&graph, &selection),
                Some("選択中：値の固定・未固定が混在")
            );
        }
        assert_eq!(graph, original);
    }

    #[test]
    fn dark_and_light_glyph_have_theme_ink_and_draw_only_when_fixed() {
        let (graph, _, [a, b, _]) = fixture();
        for mode in [
            Mode::Dark,
            Mode::Light,
            Mode::Melt,
            Mode::Oled,
            Mode::HighContrast,
        ] {
            theme::set_mode(mode);
            let paint_for = |id| {
                let ctx = egui::Context::default();
                let output = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if graph.node(id).unwrap().baked.is_some() {
                            paint_value_lock(
                                ui.painter(),
                                egui::pos2(20., 20.),
                                1.,
                                theme::ink(),
                            );
                        }
                    });
                });
                output.shapes.len()
            };
            assert!(
                paint_for(b) > paint_for(a),
                "no visible lock indicator for {mode:?}"
            );
            assert!(!graph.node(a).unwrap().baked.is_some());
            assert!(graph.node(b).unwrap().baked.is_some());
        }
        theme::set_mode(Mode::Melt);
    }
}
