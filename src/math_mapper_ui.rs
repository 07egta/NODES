//! Interactive numeric graph mapper inspector, sharing the evaluator's curve function.
use crate::theme::CompactButton as _;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use nodes::{math_nodes::mapper, model::Node};

// The indices are the evaluator's existing numeric mode keys, not translated IDs.
// Keep the Japanese label compact; expose English separately rather than forcing
// a long bilingual string into the narrow combo box.
const MODE_LABELS: [(&str, &str); 6] = [
    ("線形", "Linear"),
    ("ベジェ", "Cubic Bezier"),
    ("正弦", "Sine"),
    ("余弦", "Cosine easing"),
    ("ガウス", "Gaussian"),
    ("指数", "Exponential"),
];
const UNKNOWN_MODE: (&str, &str) = ("未対応", "Unsupported mode");
const TITLE: &str = "グラフマッパー（Graph Mapper）";

fn mode_label(mode: usize) -> (&'static str, &'static str) {
    MODE_LABELS.get(mode).copied().unwrap_or(UNKNOWN_MODE)
}

fn read(node: &Node, key: &str, fallback: f64) -> f64 {
    node.params.get(key).copied().unwrap_or(fallback)
}
fn position(rect: Rect, x: f64, y: f64) -> Pos2 {
    Pos2::new(
        rect.left() + rect.width() * x as f32,
        rect.bottom() - rect.height() * y as f32,
    )
}

pub fn show(ui: &mut egui::Ui, node: &mut Node) {
    ui.separator();
    ui.add(egui::Label::new(TITLE).wrap());
    ui.small("入力・出力: 0〜1");
    let displayed_mode = read(node, "mode", 1.0) as usize;
    let mut mode = displayed_mode;
    if !node.inputs.contains_key("mode") {
        egui::ComboBox::from_id_salt(("mapper_mode", node.id))
            .selected_text(mode_label(mode).0)
            .show_ui(ui, |ui| {
                for (i, &(ja, en)) in MODE_LABELS.iter().enumerate() {
                    ui.selectable_value(&mut mode, i, ja).on_hover_text(en);
                }
            });
        ui.add(egui::Label::new(egui::RichText::new(mode_label(mode).1).small()).wrap());
        if mode != displayed_mode {
            node.params.insert("mode".into(), mode as f64);
        }
    }
    let connected = ["mode", "x1", "y1", "x2", "y2"]
        .iter()
        .any(|k| node.inputs.contains_key(*k));
    let mut c = [
        read(node, "x1", 0.25),
        read(node, "y1", 0.1),
        read(node, "x2", 0.75),
        read(node, "y2", 0.9),
    ];
    let width = ui.available_width().max(64.0);
    let (outer, _) = ui.allocate_exact_size(Vec2::new(width, 172.0), Sense::hover());
    let rect = outer.shrink(12.0);
    let painter = ui.painter_at(outer);
    let fg = ui.visuals().text_color();
    let grid = ui.visuals().weak_text_color().gamma_multiply(0.35);
    for j in 0..=4 {
        let t = j as f64 / 4.0;
        painter.line_segment(
            [position(rect, t, 0.0), position(rect, t, 1.0)],
            Stroke::new(1.0_f32, grid),
        );
        painter.line_segment(
            [position(rect, 0.0, t), position(rect, 1.0, t)],
            Stroke::new(1.0_f32, grid),
        );
    }
    if connected {
        ui.small("接続中の曲線設定は上流で変更してください。ここには未接続時の設定を表示します。");
    }
    if mode == 1 && !connected {
        for k in 0..2 {
            let handle = position(rect, c[k * 2], c[k * 2 + 1]);
            let hit = Rect::from_center_size(handle, Vec2::splat(22.0));
            let response = ui.interact(
                hit,
                ui.id().with(("mapper_handle", node.id, k)),
                Sense::drag(),
            );
            let primary = egui::PointerButton::Primary;
            if response.drag_started_by(primary)
                && let Some(origin) = ui.input(|input| input.pointer.press_origin())
            {
                // Keep the initial grab position. The generous hitbox must not snap the point
                // to the cursor or edit the graph on a press without motion.
                let origin = ui
                    .ctx()
                    .layer_transform_from_global(response.layer_id)
                    .map_or(origin, |transform| transform * origin);
                ui.data_mut(|data| {
                    data.insert_temp(response.id, (origin, [c[k * 2], c[k * 2 + 1]]));
                });
            }
            let start: Option<(Pos2, [f64; 2])> = if response.drag_stopped_by(primary) {
                ui.data_mut(|data| data.remove_temp(response.id))
            } else if response.dragged_by(primary) {
                ui.data(|data| data.get_temp(response.id))
            } else {
                None
            };
            if let Some((origin, [x, y])) = start
                && let Some(p) = response.interact_pointer_pos()
            {
                let x = (x + f64::from((p.x - origin.x) / rect.width())).clamp(0., 1.);
                let y = (y - f64::from((p.y - origin.y) / rect.height())).clamp(0., 1.);
                let x = if k == 0 { x.min(c[2]) } else { x.max(c[0]) };
                for (axis, key, value) in [
                    (k * 2, if k == 0 { "x1" } else { "x2" }, x),
                    (k * 2 + 1, if k == 0 { "y1" } else { "y2" }, y),
                ] {
                    if c[axis] != value {
                        c[axis] = value;
                        node.params.insert(key.into(), value);
                    }
                }
            }
        }
    }
    if mode == 1 {
        // Apply the reset before painting so the handles, curve and readout all
        // represent the same parameters in the click's release frame.
        if !connected && ui.compact_button("制御点をリセット").clicked() {
            for (axis, key, value) in [
                (0, "x1", 0.25),
                (1, "y1", 0.1),
                (2, "x2", 0.75),
                (3, "y2", 0.9),
            ] {
                if c[axis] != value {
                    c[axis] = value;
                    node.params.insert(key.into(), value);
                }
            }
        }
        for k in 0..2 {
            let p = position(rect, c[k * 2], c[k * 2 + 1]);
            let endpoint = if k == 0 {
                position(rect, 0.0, 0.0)
            } else {
                position(rect, 1.0, 1.0)
            };
            painter.line_segment([endpoint, p], Stroke::new(1.0_f32, fg.gamma_multiply(0.5)));
            painter.circle_filled(p, 5.0, Color32::from_rgb(235, 176, 92));
        }
    }
    let color = Color32::from_rgb(74, 170, 157);
    let mut points = Vec::with_capacity(129);
    for j in 0..=128 {
        let x = j as f64 / 128.0;
        if let Ok(y) = mapper(x, mode, c) {
            points.push(position(rect, x, y));
        }
    }
    if points.len() > 1 {
        painter.add(egui::Shape::line(points, Stroke::new(2.0_f32, color)));
    }
    if !node.inputs.contains_key("x") && !connected {
        let x = read(node, "x", 0.5);
        match mapper(x, mode, c) {
            Ok(y) => {
                let p = position(rect, x, y);
                painter.line_segment([position(rect, x, 0.0), p], Stroke::new(1.0_f32, color));
                painter.circle_filled(p, 4.0, color);
                ui.small(format!("x = {x:.3} → y = {y:.3}"));
            }
            Err(message) => {
                ui.small(format!("x = {x:.3}: {message}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, FullOutput, Modifiers, PointerButton, RawInput};
    use nodes::model::{Graph, NodeKind};

    fn mapper_with(mode: Option<f64>) -> Node {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::GraphMapper, [0., 0.]).unwrap();
        let mut node = graph.node(id).unwrap().clone();
        node.params.remove("mode");
        if let Some(value) = mode {
            node.params.insert("mode".into(), value);
        }
        node
    }

    fn frame(ctx: &egui::Context, node: &mut Node, events: Vec<Event>) -> FullOutput {
        frame_with_width(ctx, node, events, 420.)
    }

    fn frame_with_width(
        ctx: &egui::Context,
        node: &mut Node,
        events: Vec<Event>,
        width: f32,
    ) -> FullOutput {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 400.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| show(ui, node));
            },
        )
    }

    fn click(ctx: &egui::Context, node: &mut Node, label: &str) {
        fn locate(shape: &egui::Shape, label: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.visual_bounding_rect().center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| locate(s, label)),
                _ => None,
            }
        }
        frame(ctx, node, vec![]);
        let output = frame(ctx, node, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| {
                let pos = locate(&s.shape, label)?;
                s.clip_rect.contains(pos).then_some(pos)
            })
            .expect("mapper mode label is not visible");
        frame(ctx, node, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                ctx,
                node,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    }

    #[test]
    fn every_evaluator_mode_has_its_own_japanese_and_english_translation() {
        // Independent contract for the six persisted numeric keys, including order.
        let expected = [
            ("線形", "Linear"),
            ("ベジェ", "Cubic Bezier"),
            ("正弦", "Sine"),
            ("余弦", "Cosine easing"),
            ("ガウス", "Gaussian"),
            ("指数", "Exponential"),
        ];
        assert_eq!(MODE_LABELS.len(), expected.len());
        for (key, pair) in expected.into_iter().enumerate() {
            assert_eq!(mode_label(key), pair, "missing or wrong translation: {key}");
            assert!(!pair.0.trim().is_empty() && !pair.1.trim().is_empty());
        }
        assert_eq!(mode_label(6), ("未対応", "Unsupported mode"));
        assert_eq!(mode_label(usize::MAX), mode_label(6));
    }

    #[test]
    fn bilingual_title_and_selected_english_name_fit_narrow_inspector() {
        fn find_text(shape: &egui::Shape, text: &str) -> Option<Rect> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect()),
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find_text(s, text)),
                _ => None,
            }
        }

        for width in [180., 240.] {
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Melt);
            let mut node = mapper_with(Some(1.0));
            let before = node.clone();
            frame_with_width(&ctx, &mut node, vec![], width);
            let output = frame_with_width(&ctx, &mut node, vec![], width);
            for text in ["グラフマッパー（Graph Mapper）", "Cubic Bezier"] {
                assert!(
                    output.shapes.iter().any(|shape| {
                        find_text(&shape.shape, text)
                            .is_some_and(|bounds| shape.clip_rect.expand(2.).contains_rect(bounds))
                    }),
                    "translation not fully visible at {width} pt: {text}"
                );
            }
            assert_eq!(node, before);
        }
    }

    #[test]
    fn merely_viewing_default_mapper_does_not_store_a_parameter() {
        let ctx = egui::Context::default();
        let mut node = mapper_with(None);
        let before = node.clone();
        for _ in 0..3 {
            frame(&ctx, &mut node, vec![]);
        }
        assert_eq!(
            node, before,
            "viewing an inherited mode must not edit the document"
        );
    }

    #[test]
    fn merely_viewing_fractional_mapper_mode_keeps_the_existing_value() {
        let mut node = mapper_with(Some(1.375));
        let before = node.clone();
        frame(&egui::Context::default(), &mut node, vec![]);
        assert_eq!(
            node, before,
            "reading a preset index must not round the stored mode"
        );
    }

    #[test]
    fn choosing_a_new_mapper_mode_still_changes_the_parameter() {
        let ctx = egui::Context::default();
        let mut node = mapper_with(None);
        click(&ctx, &mut node, "ベジェ");
        click(&ctx, &mut node, "ガウス");
        assert_eq!(node.params.get("mode"), Some(&4.));
    }
}

#[cfg(test)]
mod operation_fixtures;
