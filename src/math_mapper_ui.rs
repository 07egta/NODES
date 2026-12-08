//! Interactive numeric graph mapper inspector, sharing the evaluator's curve function.
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use nodes::{math_nodes::mapper, model::Node};

const MODES: [&str; 6] = ["線形", "ベジェ", "正弦", "余弦", "ガウス", "指数"];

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
    ui.label("グラフマッパー • 0–1");
    let displayed_mode = read(node, "mode", 1.0) as usize;
    let mut mode = displayed_mode;
    if !node.inputs.contains_key("mode") {
        egui::ComboBox::from_id_salt(("mapper_mode", node.id))
            .selected_text(MODES.get(mode).copied().unwrap_or("不明"))
            .show_ui(ui, |ui| {
                for (i, label) in MODES.iter().enumerate() {
                    ui.selectable_value(&mut mode, i, *label);
                }
            });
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
    // Mark the actual normalized input axis, independently of the inspector title.
    for (x, label, align) in [
        (0.0, "x=0", egui::Align2::LEFT_TOP),
        (1.0, "x=1", egui::Align2::RIGHT_TOP),
    ] {
        painter.text(
            position(rect, x, 0.0) + Vec2::new(0.0, 1.0),
            align,
            label,
            egui::FontId::proportional(10.0),
            fg,
        );
    }

    // Apply reset before drawing the handles, curve and sample, in this frame.
    // Inherited defaults must not become explicit edits just by pressing reset.
    let defaults = [0.25, 0.1, 0.75, 0.9];
    let controls_in_range =
        |values: [f64; 4]| values.iter().all(|value| (0.0..=1.0).contains(value));
    if !connected
        && (mode == 1 || !controls_in_range(c))
        && ui.small_button("制御点をリセット").clicked()
    {
        for ((key, current), default) in ["x1", "y1", "x2", "y2"]
            .into_iter()
            .zip(c.iter_mut())
            .zip(defaults)
        {
            if *current != default {
                *current = default;
                node.params.insert(key.into(), default);
            }
        }
    }

    // Invalid saved settings must never produce an invalid egui hit rectangle.
    if mode == 1 && !connected && controls_in_range(c) {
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
    if mode == 1 && controls_in_range(c) {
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
    if mode == 1 {
        ui.small(format!(
            "P1 ({:.3}, {:.3}) / P2 ({:.3}, {:.3})",
            c[0], c[1], c[2], c[3]
        ));
    }

    let color = Color32::from_rgb(74, 170, 157);
    // Ask the same evaluator to validate the settings. The preview must not
    // silently disappear for an invalid domain, control point or mode.
    let curve_valid = match mapper(0.0, mode, c) {
        Ok(_) => true,
        Err(error) => {
            ui.small(error);
            false
        }
    };
    if curve_valid {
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
    }
    if node.inputs.contains_key("x") {
        ui.small("入力 x: 接続中（上流の値）");
    } else if !connected && curve_valid {
        let x = read(node, "x", 0.5);
        match mapper(x, mode, c) {
            Ok(y) => {
                let p = position(rect, x, y);
                painter.line_segment([position(rect, x, 0.0), p], Stroke::new(1.0_f32, color));
                painter.circle_filled(p, 4.0, color);
                ui.small(format!("x = {x:.3} → y = {y:.3}"));
            }
            Err(error) => {
                ui.small(format!("x = {x:.3}（{error}）"));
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
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(420., 400.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| show(ui, node));
            },
        )
    }

    fn click(ctx: &egui::Context, node: &mut Node, label: &str) {
        let _ = click_output(ctx, node, label);
    }

    fn click_output(ctx: &egui::Context, node: &mut Node, label: &str) -> FullOutput {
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
        frame(ctx, node, vec![pointer_button(pos, true)]);
        frame(ctx, node, vec![pointer_button(pos, false)])
    }

    fn pointer_button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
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

    fn contains_text(output: &FullOutput, fragment: &str) -> bool {
        fn find(shape: &egui::Shape, fragment: &str) -> bool {
            match shape {
                egui::Shape::Text(t) => t.galley.text().contains(fragment),
                egui::Shape::Vec(shapes) => shapes.iter().any(|shape| find(shape, fragment)),
                _ => false,
            }
        }
        output.shapes.iter().any(|s| find(&s.shape, fragment))
    }

    fn handle_centers(output: &FullOutput) -> Vec<Pos2> {
        fn collect(shape: &egui::Shape, centers: &mut Vec<Pos2>) {
            match shape {
                egui::Shape::Circle(circle) if circle.fill == Color32::from_rgb(235, 176, 92) => {
                    centers.push(circle.center);
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, centers);
                    }
                }
                _ => {}
            }
        }
        let mut centers = Vec::new();
        for shape in &output.shapes {
            collect(&shape.shape, &mut centers);
        }
        centers.sort_by(|a, b| a.x.total_cmp(&b.x));
        centers
    }

    fn settled(ctx: &egui::Context, node: &mut Node) -> FullOutput {
        frame(ctx, node, vec![]);
        frame(ctx, node, vec![])
    }

    #[test]
    fn all_six_curve_choices_keep_the_other_parameters() {
        let ctx = egui::Context::default();
        let mut node = mapper_with(Some(1.0));
        let mut expected = node.clone();
        // Independently pin the existing persisted numeric mode keys.
        for (mode, label) in [
            (0, "線形"),
            (2, "正弦"),
            (3, "余弦"),
            (4, "ガウス"),
            (5, "指数"),
            (1, "ベジェ"),
        ] {
            let current = read(&node, "mode", 1.0) as usize;
            let current_label = ["線形", "ベジェ", "正弦", "余弦", "ガウス", "指数"][current];
            click(&ctx, &mut node, current_label);
            click(&ctx, &mut node, label);
            expected.params.insert("mode".into(), f64::from(mode));
            assert_eq!(node, expected);
        }
    }

    #[test]
    fn reset_updates_both_handles_in_the_click_frame_and_only_changes_controls() {
        let ctx = egui::Context::default();
        let mut node = mapper_with(Some(1.0));
        node.params.insert("x".into(), 0.3);
        let defaults = handle_centers(&settled(&ctx, &mut node));
        assert_eq!(defaults.len(), 2);
        node.params.insert("x1".into(), 0.4);
        node.params.insert("y1".into(), 0.6);
        node.params.insert("x2".into(), 0.8);
        node.params.insert("y2".into(), 0.2);
        assert_ne!(handle_centers(&settled(&ctx, &mut node)), defaults);
        let mut expected = node.clone();
        for (key, value) in [("x1", 0.25), ("y1", 0.1), ("x2", 0.75), ("y2", 0.9)] {
            expected.params.insert(key.into(), value);
        }
        let output = click_output(&ctx, &mut node, "制御点をリセット");
        assert_eq!(node, expected);
        assert_eq!(handle_centers(&output), defaults, "same-frame reset");
        assert!(contains_text(&output, "P1 (0.250, 0.100)"));
    }

    #[test]
    fn resetting_inherited_defaults_is_not_an_edit() {
        let ctx = egui::Context::default();
        let mut node = mapper_with(None);
        for key in ["x1", "y1", "x2", "y2"] {
            node.params.remove(key);
        }
        let before = node.clone();
        click(&ctx, &mut node, "制御点をリセット");
        assert_eq!(node, before);
    }

    #[test]
    fn dragging_each_handle_clamps_the_domain_and_preserves_x_order() {
        for first in [true, false] {
            let ctx = egui::Context::default();
            let mut node = mapper_with(Some(1.0));
            let handles = handle_centers(&settled(&ctx, &mut node));
            assert_eq!(handles.len(), 2);
            let (start, end) = if first {
                (handles[0], handles[1] + Vec2::new(20.0, -25.0))
            } else {
                (handles[1], handles[0] + Vec2::new(-20.0, 25.0))
            };
            frame(&ctx, &mut node, vec![Event::PointerMoved(start)]);
            frame(&ctx, &mut node, vec![pointer_button(start, true)]);
            let intermediate = start + (end - start) * 0.25;
            frame(&ctx, &mut node, vec![Event::PointerMoved(intermediate)]);
            frame(
                &ctx,
                &mut node,
                vec![Event::PointerMoved(end), pointer_button(end, false)],
            );
            if first {
                assert_eq!(read(&node, "x1", 0.25), 0.75);
                assert_eq!(read(&node, "y1", 0.1), 1.0);
                assert_eq!(read(&node, "x2", 0.75), 0.75);
                assert_eq!(read(&node, "y2", 0.9), 0.9);
            } else {
                assert_eq!(read(&node, "x1", 0.25), 0.25);
                assert_eq!(read(&node, "y1", 0.1), 0.1);
                assert_eq!(read(&node, "x2", 0.75), 0.25);
                assert_eq!(read(&node, "y2", 0.9), 0.0);
            }
        }
    }

    #[test]
    fn input_axis_and_out_of_range_input_remain_visible_without_mutation() {
        let ctx = egui::Context::default();
        let mut node = mapper_with(Some(0.0));
        node.params.insert("x".into(), 1.25);
        let before = node.clone();
        let output = settled(&ctx, &mut node);
        assert!(contains_text(&output, "x=0"));
        assert!(contains_text(&output, "x=1"));
        assert!(contains_text(&output, "x = 1.250"));
        assert!(contains_text(&output, "0〜1 にしてください"));
        assert_eq!(node, before);
    }

    #[test]
    fn invalid_controls_can_be_reset_even_in_a_non_bezier_mode() {
        let ctx = egui::Context::default();
        let mut node = mapper_with(Some(0.0));
        node.params.insert("x1".into(), 2.0);
        let before = node.clone();
        let output = settled(&ctx, &mut node);
        assert!(contains_text(&output, "0〜1 にしてください"));
        assert!(handle_centers(&output).is_empty());
        assert_eq!(node, before);
        click(&ctx, &mut node, "制御点をリセット");
        assert_eq!(node.params.get("x1"), Some(&0.25));
        assert_eq!(node.params.get("mode"), Some(&0.0));
    }

    #[test]
    fn connected_settings_remain_read_only_and_wired_input_is_identified() {
        let ctx = egui::Context::default();
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let id = graph.add(NodeKind::GraphMapper, [0., 0.]).unwrap();
        graph.connect(source, id, "x").unwrap();
        graph.connect(source, id, "x1").unwrap();
        graph.connect(source, id, "mode").unwrap();
        let mut node = graph.node(id).unwrap().clone();
        node.params.insert("mode".into(), 1.0);
        let before = node.clone();
        let output = settled(&ctx, &mut node);
        assert!(contains_text(&output, "入力 x: 接続中"));
        assert!(!contains_text(&output, "制御点をリセット"));
        let handles = handle_centers(&output);
        assert_eq!(handles.len(), 2);
        let start = handles[0];
        let end = start + Vec2::new(35., -30.);
        frame(&ctx, &mut node, vec![Event::PointerMoved(start)]);
        frame(&ctx, &mut node, vec![pointer_button(start, true)]);
        frame(&ctx, &mut node, vec![Event::PointerMoved(end)]);
        frame(&ctx, &mut node, vec![pointer_button(end, false)]);
        assert_eq!(node, before);
    }
}
