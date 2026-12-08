//! Replay actual egui pointer events against the Graph Mapper inspector.
use super::show;
use eframe::egui::{
    self, Color32, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2,
};
use nodes::model::{Graph, Node, NodeKind};

fn context() -> egui::Context {
    let ctx = egui::Context::default();
    crate::theme::configure(&ctx, crate::theme::Mode::Melt);
    ctx
}

fn new_mapper() -> Node {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::GraphMapper, [0., 0.]).unwrap();
    graph.node(id).unwrap().clone()
}

fn frame(ctx: &egui::Context, node: &mut Node, events: Vec<Event>) -> FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(420., 440.))),
            events,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| show(ui, node));
        },
    )
}

fn find_text(shape: &egui::Shape, needle: &str, exact: bool) -> Option<Pos2> {
    match shape {
        egui::Shape::Text(text)
            if (exact && text.galley.text() == needle)
                || (!exact && text.galley.text().contains(needle)) =>
        {
            Some(text.visual_bounding_rect().center())
        }
        egui::Shape::Vec(shapes) => shapes
            .iter()
            .find_map(|shape| find_text(shape, needle, exact)),
        _ => None,
    }
}

fn label_position(output: &FullOutput, needle: &str, exact: bool) -> Option<Pos2> {
    output.shapes.iter().find_map(|shape| {
        let point = find_text(&shape.shape, needle, exact)?;
        shape.clip_rect.contains(point).then_some(point)
    })
}

fn button_event(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn click_label(ctx: &egui::Context, node: &mut Node, label: &str) -> FullOutput {
    frame(ctx, node, vec![]);
    let output = frame(ctx, node, vec![]);
    let pos = label_position(&output, label, true)
        .unwrap_or_else(|| panic!("mapper label is not visible: {label}"));
    frame(ctx, node, vec![Event::PointerMoved(pos)]);
    frame(ctx, node, vec![button_event(pos, true)]);
    frame(ctx, node, vec![button_event(pos, false)])
}

fn handles(output: &FullOutput) -> Vec<Pos2> {
    fn collect(shape: &egui::Shape, points: &mut Vec<Pos2>) {
        match shape {
            egui::Shape::Circle(circle) if circle.fill == Color32::from_rgb(235, 176, 92) => {
                points.push(circle.center);
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, points);
                }
            }
            _ => {}
        }
    }
    let mut points = Vec::new();
    for shape in &output.shapes {
        collect(&shape.shape, &mut points);
    }
    points.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert_eq!(points.len(), 2, "expected two painted Bezier handles");
    points
}

fn drag(ctx: &egui::Context, node: &mut Node, from: Pos2, to: Pos2) {
    frame(ctx, node, vec![Event::PointerMoved(from)]);
    frame(ctx, node, vec![button_event(from, true)]);
    frame(ctx, node, vec![Event::PointerMoved(to)]);
    frame(ctx, node, vec![button_event(to, false)]);
}

#[test]
fn select_all_six_curves_without_changing_other_node_data() {
    let ctx = context();
    let mut node = new_mapper();
    let mut expected = node.clone();
    let mut current = "ベジェ";
    for (key, label) in [
        (0., "線形"),
        (2., "正弦"),
        (3., "余弦"),
        (4., "ガウス"),
        (5., "指数"),
        (1., "ベジェ"),
    ] {
        click_label(&ctx, &mut node, current);
        click_label(&ctx, &mut node, label);
        expected.params.insert("mode".into(), key);
        assert_eq!(node, expected, "unexpected changes selecting {label}");
        current = label;
    }
}

#[test]
fn handle_drag_preserves_order_and_stays_in_normalized_domain() {
    let ctx = context();
    let mut node = new_mapper();
    frame(&ctx, &mut node, vec![]);
    let initial = frame(&ctx, &mut node, vec![]);
    let points = handles(&initial);
    let mut expected = node.clone();
    expected.params.insert("x1".into(), 0.75);
    expected.params.insert("y1".into(), 1.0);
    drag(
        &ctx,
        &mut node,
        points[0],
        Pos2::new(points[1].x + 20., 5.),
    );
    assert_eq!(node, expected);
}

#[test]
fn reset_updates_handles_and_readout_in_the_release_frame() {
    let ctx = context();
    let mut node = new_mapper();
    let expected = node.clone();
    frame(&ctx, &mut node, vec![]);
    let initial = frame(&ctx, &mut node, vec![]);
    let initial_points = handles(&initial);
    assert!(label_position(&initial, "x = 0.500 → y = 0.500", true).is_some());

    for (key, value) in [("x1", 0.4), ("y1", 0.8), ("x2", 0.8), ("y2", 0.9)] {
        node.params.insert(key.into(), value);
    }
    let modified = frame(&ctx, &mut node, vec![]);
    assert_ne!(handles(&modified), initial_points);
    assert!(label_position(&modified, "x = 0.500 → y = 0.500", true).is_none());

    let released = click_label(&ctx, &mut node, "制御点をリセット");
    assert_eq!(node, expected);
    assert_eq!(handles(&released), initial_points);
    assert!(label_position(&released, "x = 0.500 → y = 0.500", true).is_some());
}

#[test]
fn reset_at_inherited_defaults_does_not_stamp_missing_keys() {
    let ctx = context();
    let mut node = new_mapper();
    for key in ["x1", "y1", "x2", "y2"] {
        node.params.remove(key);
    }
    let before = node.clone();
    click_label(&ctx, &mut node, "制御点をリセット");
    assert_eq!(node, before);
}

#[test]
fn normalized_input_range_and_invalid_input_are_visible_without_mutation() {
    let ctx = context();
    let mut node = new_mapper();
    frame(&ctx, &mut node, vec![]);
    let initial = frame(&ctx, &mut node, vec![]);
    assert!(
        label_position(&initial, "0–1", false).is_some()
            || label_position(&initial, "0〜1", false).is_some()
    );
    for x in [-0.25, 1.25] {
        node.params.insert("x".into(), x);
        let before = node.clone();
        let output = frame(&ctx, &mut node, vec![]);
        assert!(label_position(&output, &format!("x = {x:.3}:"), false).is_some());
        assert!(label_position(&output, "0〜1 にしてください", false).is_some());
        assert_eq!(node, before);
    }
}

#[test]
fn connected_settings_cannot_be_reset_or_dragged_locally() {
    let ctx = context();
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let id = graph.add(NodeKind::GraphMapper, [0., 0.]).unwrap();
    graph.connect(source, id, "mode").unwrap();
    graph.connect(source, id, "x1").unwrap();
    let mut node = graph.node(id).unwrap().clone();
    let before = node.clone();
    frame(&ctx, &mut node, vec![]);
    let output = frame(&ctx, &mut node, vec![]);
    assert!(label_position(&output, "接続中の曲線設定", false).is_some());
    assert!(label_position(&output, "制御点をリセット", true).is_none());
    assert!(label_position(&output, "ベジェ", true).is_none());
    let points = handles(&output);
    drag(
        &ctx,
        &mut node,
        points[0],
        points[0] + Vec2::new(40., -30.),
    );
    assert_eq!(node, before);
}
