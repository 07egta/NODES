//! Exercise numeric entry through the real canvas, including ports and graph state.
use super::*;
use nodes::{
    engine::Evaluator,
    model::{Graph, Value},
    persistence::{self, History},
};

struct CanvasTest {
    context: egui::Context,
    canvas: GraphCanvas,
    project: Project,
}

impl CanvasTest {
    fn new(graph: Graph, zoom: f32) -> Self {
        let mut project = Project::new("canvas numeric entry", graph);
        project.pan = [0., 0.];
        project.zoom = zoom;
        Self {
            context: egui::Context::default(),
            canvas: GraphCanvas::default(),
            project,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000., 800.))),
            events,
            ..Default::default()
        };
        self.context.run(input, |context| {
            egui::CentralPanel::default().show(context, |ui| {
                self.canvas.show(ui, &mut self.project, None, false);
            });
        })
    }

    fn click(&mut self, position: Pos2) {
        for pressed in [true, false] {
            self.frame(vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
    }

    fn focus_number(&mut self, node: NodeId, input: usize) -> Id {
        self.frame(vec![]);
        let position = input_pos(
            self.project.graph.node(node).unwrap(),
            input,
            self.canvas.last_rect.unwrap(),
            self.project.pan,
            self.project.zoom,
        ) + egui::vec2(170., 0.) * self.project.zoom;
        self.click(position);
        self.frame(vec![]);
        assert!(
            self.context.wants_keyboard_input(),
            "clicking the canvas number must start direct entry"
        );
        self.context.memory(|memory| memory.focused()).unwrap()
    }

    fn confirm(&mut self) {
        for pressed in [true, false] {
            self.frame(vec![key(egui::Key::Enter, pressed, egui::Modifiers::NONE)]);
        }
        self.frame(vec![]);
        assert!(!self.context.wants_keyboard_input());
    }

    fn enter(&mut self, text: &str) {
        let select_all = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        self.frame(vec![
            key(egui::Key::A, true, select_all),
            key(egui::Key::A, false, select_all),
            egui::Event::Text(text.into()),
        ]);
        self.confirm();
    }
}

fn key(key: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    }
}

fn scalar(evaluation: &Evaluation, node: NodeId) -> f64 {
    let values = &evaluation.outputs[&node].as_ref().unwrap().branches[&vec![0]];
    let [Value::Number(value)] = values.as_slice() else {
        panic!("expected one number");
    };
    *value
}

// Unlike the shared-widget fixtures, these drive the real canvas, its
// parameter storage boundary, and a downstream evaluator on the same graph.
#[test]
fn canvas_invalid_numeric_text_never_changes_graph_or_downstream_result() {
    for inherited in [true, false] {
        let mut graph = Graph::default();
        let number = graph.add(NodeKind::Number, [40., 40.]).unwrap();
        let add = graph.add(NodeKind::Add, [380., 40.]).unwrap();
        graph.connect(number, add, "a").unwrap();
        graph.node_mut(add).unwrap().params.insert("b".into(), 2.);
        let original = if inherited { 1. } else { -12.5 };
        let params = &mut graph.node_mut(number).unwrap().params;
        if inherited {
            params.remove("value");
        } else {
            params.insert("value".into(), original);
        }
        let mut test = CanvasTest::new(graph, 1.);
        let before = test.project.graph.clone();
        let mut evaluator = Evaluator::default();
        let select_all = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        for text in [
            "NaN",
            "inf",
            "-inf",
            "Infinity",
            "-Infinity",
            "1e999",
            "-1e999",
            "1e-",
            "x+2",
            "1/0",
        ] {
            test.focus_number(number, 0);
            test.frame(vec![
                key(egui::Key::A, true, select_all),
                key(egui::Key::A, false, select_all),
                egui::Event::Text(text.into()),
            ]);
            for confirm in [false, true] {
                if confirm {
                    test.confirm();
                }
                assert_eq!(test.project.graph, before, "{text}, confirm={confirm}");
                assert!(persistence::same_parameter_bits(
                    &before,
                    &test.project.graph
                ));
                let evaluation = evaluator.evaluate(&test.project.graph, &|| false);
                assert_eq!(scalar(&evaluation, number), original, "{text}");
                assert_eq!(scalar(&evaluation, add), original + 2., "{text}");
            }
        }
        // A rejected edit must not create an explicit override of an inherited
        // default, and the next valid edit must still reach the downstream node.
        assert_eq!(
            test.project.graph.node(number).unwrap().params.get("value"),
            if inherited { None } else { Some(&original) }
        );
        test.focus_number(number, 0);
        test.enter("-2.5e-1");
        let evaluation = evaluator.evaluate(&test.project.graph, &|| false);
        assert_eq!(scalar(&evaluation, number), -0.25);
        assert_eq!(scalar(&evaluation, add), 1.75);
    }
}

#[test]
fn canvas_finite_numeric_entry_propagates_only_metadata_bounded_values() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [40., 40.]).unwrap();
    let add = graph.add(NodeKind::Add, [380., 40.]).unwrap();
    graph.connect(number, add, "a").unwrap();
    graph.node_mut(add).unwrap().params.insert("b".into(), 2.);
    let mut test = CanvasTest::new(graph, 1.);
    let mut evaluator = Evaluator::default();
    for (text, expected) in [
        ("-12.5", -12.5_f64),
        (".125", 0.125),
        ("-1.25e-1", -0.125),
        ("2.5E+1", 25.),
        ("2e6", 1e6),
        ("-2e6", -1e6),
    ] {
        test.focus_number(number, 0);
        test.enter(text);
        let stored = test.project.graph.node(number).unwrap().params["value"];
        assert_eq!(stored.to_bits(), expected.to_bits(), "{text}");
        assert!(stored.is_finite(), "{text}");
        let evaluation = evaluator.evaluate(&test.project.graph, &|| false);
        assert_eq!(scalar(&evaluation, number), expected, "{text}");
        assert_eq!(scalar(&evaluation, add), expected + 2., "{text}");
    }
}

#[test]
fn canvas_number_entry_recalculates_signed_zero_and_supports_undo_redo() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [40., 40.]).unwrap();
    graph
        .node_mut(number)
        .unwrap()
        .params
        .insert("value".into(), 0.);
    let angle = graph.add(NodeKind::Atan2, [380., 40.]).unwrap();
    graph
        .node_mut(angle)
        .unwrap()
        .params
        .insert("x".into(), -1.);
    graph.connect(number, angle, "y").unwrap();
    let mut test = CanvasTest::new(graph, 1.);
    let before = test.project.clone();
    let mut evaluator = Evaluator::default();
    assert_eq!(
        scalar(&evaluator.evaluate(&test.project.graph, &|| false), angle),
        std::f64::consts::PI
    );

    test.focus_number(number, 0);
    test.enter("-0");
    assert_eq!(
        test.project.graph.node(number).unwrap().params["value"].to_bits(),
        (-0.0_f64).to_bits()
    );
    // This is the bit-sensitive predicate also used by the application's edit tracker.
    assert!(!persistence::same_parameter_bits(
        &before.graph,
        &test.project.graph
    ));
    let evaluated = evaluator.evaluate(&test.project.graph, &|| false);
    assert_eq!(evaluated.computed, 2);
    assert_eq!(scalar(&evaluated, angle), -std::f64::consts::PI);

    let mut history = History::default();
    history.checkpoint_owned(before);
    assert!(history.undo(&mut test.project));
    test.frame(vec![]);
    assert_eq!(
        scalar(&evaluator.evaluate(&test.project.graph, &|| false), angle),
        std::f64::consts::PI
    );
    assert!(history.redo(&mut test.project));
    test.frame(vec![]);
    assert_eq!(
        scalar(&evaluator.evaluate(&test.project.graph, &|| false), angle),
        -std::f64::consts::PI
    );
    let saved = serde_json::to_string(&test.project).unwrap();
    let loaded: Project = serde_json::from_str(&saved).unwrap();
    assert!(persistence::same_parameter_bits(
        &test.project.graph,
        &loaded.graph
    ));
}

#[test]
fn canvas_precise_numbers_preserve_bits_and_leave_ports_accessible_at_each_zoom() {
    for zoom in [0.7, 1., 1.8] {
        let mut graph = Graph::default();
        let sphere = graph.add(NodeKind::Sphere, [40., 40.]).unwrap();
        let original = 30.123_456_789_012_344_f64;
        graph
            .node_mut(sphere)
            .unwrap()
            .params
            .insert("radius".into(), original);
        let mut test = CanvasTest::new(graph, zoom);
        let focused = test.focus_number(sphere, 0);
        let output = test.frame(vec![]);
        let node = test.project.graph.node(sphere).unwrap();
        let port = output_pos(node, test.canvas.last_rect.unwrap(), test.project.pan, zoom);
        let safe_right = port.x - 12. * zoom;
        let response = test.context.read_response(focused).unwrap();
        assert!(
            response.interact_rect.right() <= safe_right,
            "the editor must not intercept the output port"
        );
        let mut numeric_texts = 0;
        for clipped in output.shapes {
            if let Shape::Text(text) = clipped.shape
                && text.galley.job.text == original.to_string()
            {
                numeric_texts += 1;
                let visible = text.visual_bounding_rect().intersect(clipped.clip_rect);
                assert!(
                    visible.right() <= safe_right,
                    "precise text must stay inside the card"
                );
            }
        }
        assert!(
            numeric_texts > 0,
            "the editor must retain the complete precision string"
        );
        test.confirm();
        assert_eq!(
            test.project.graph.node(sphere).unwrap().params["radius"].to_bits(),
            original.to_bits()
        );
        test.click(port);
        assert_eq!(test.canvas.connecting, Some(sphere));
        assert_eq!(
            test.project.graph.node(sphere).unwrap().params["radius"].to_bits(),
            original.to_bits()
        );
    }
}

#[test]
fn canvas_numeric_focus_follows_node_and_port_when_order_and_slider_assignment_change() {
    let mut graph = Graph::default();
    let helix = graph.add(NodeKind::Helix, [40., 40.]).unwrap();
    let source = graph.add(NodeKind::Number, [400., 40.]).unwrap();
    let mut test = CanvasTest::new(graph, 1.);
    let focused = test.focus_number(helix, 3);
    // Connecting an earlier numeric port promotes this fourth field into the
    // three slider rows. Reordering nodes must not retarget its text buffer.
    test.project.graph.nodes.reverse();
    test.project.graph.connect(source, helix, "radius").unwrap();
    test.frame(vec![]);
    assert_eq!(
        test.context.memory(|memory| memory.focused()),
        Some(focused)
    );
    assert!(test.context.wants_keyboard_input());
    test.enter("96");
    assert_eq!(
        test.project.graph.node(helix).unwrap().params["segments"],
        96.
    );
    assert_eq!(
        test.project.graph.node(helix).unwrap().params["radius"],
        25.
    );
    assert_eq!(test.project.graph.node(source).unwrap().params["value"], 1.);
}

#[test]
fn passive_canvas_render_does_not_materialize_missing_defaults() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [40., 40.]).unwrap();
    let helix = graph.add(NodeKind::Helix, [380., 40.]).unwrap();
    graph.node_mut(number).unwrap().params.clear();
    graph.node_mut(helix).unwrap().params.clear();
    graph.validate().unwrap();
    let mut test = CanvasTest::new(graph, 1.);
    let before = test.project.clone();
    for zoom in [0.7, 1., 1.8, 1.] {
        test.project.zoom = zoom;
        for _ in 0..5 {
            test.frame(vec![]);
        }
        assert_eq!(test.project.graph, before.graph);
        assert!(persistence::same_parameter_bits(
            &test.project.graph,
            &before.graph
        ));
    }
    test.focus_number(number, 0);
    test.enter("-0");
    let params = &test.project.graph.node(number).unwrap().params;
    assert_eq!(params.len(), 1);
    assert_eq!(params["value"].to_bits(), (-0.0_f64).to_bits());
    assert!(test.project.graph.node(helix).unwrap().params.is_empty());
}

#[test]
fn hundred_node_canvas_repeated_idle_frames_preserve_graph() {
    let mut graph = Graph::default();
    for i in 0..120 {
        let id = graph
            .add(
                NodeKind::Number,
                [(i % 12) as f32 * 250., (i / 12) as f32 * 150.],
            )
            .unwrap();
        graph.node_mut(id).unwrap().params.clear();
    }
    let mut test = CanvasTest::new(graph, 0.7);
    let before = test.project.graph.clone();
    for i in 0..30 {
        test.project.pan = [-(i as f32) * 30., -(i as f32) * 15.];
        test.frame(vec![]);
    }
    assert_eq!(test.project.graph, before);
    test.project.validate().unwrap();
}

#[test]
fn marquee_uses_press_origin_and_final_release_position() {
    let mut graph = Graph::default();
    let first = graph.add(NodeKind::Number, [100., 100.]).unwrap();
    let second = graph.add(NodeKind::Number, [440., 100.]).unwrap();
    let outside = graph.add(NodeKind::Number, [1100., 100.]).unwrap();
    let mut test = CanvasTest::new(graph, 1.);
    test.frame(vec![]);
    let origin = test.canvas.last_rect.unwrap().min;
    let start = origin + egui::vec2(40., 40.);
    let middle = origin + egui::vec2(350., 220.);
    let end = origin + egui::vec2(1400., 250.);
    test.frame(vec![egui::Event::PointerMoved(start)]);
    test.frame(vec![egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    }]);
    test.frame(vec![egui::Event::PointerMoved(middle)]);
    assert_eq!(test.canvas.selected, BTreeSet::from([first]));
    test.frame(vec![
        egui::Event::PointerMoved(end),
        egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    assert_eq!(test.canvas.selected, BTreeSet::from([first, second]));
    assert!(!test.canvas.selected.contains(&outside));
    assert!(test.canvas.box_start.is_none());
}

#[test]
fn canvas_world_at_rejects_points_outside_the_current_canvas() {
    let mut test = CanvasTest::new(Graph::default(), 1.5);
    test.frame(vec![]);
    let rect = test.canvas.last_rect.unwrap();
    let center = rect.center();
    let world = test.canvas.world_at(&test.project, center).unwrap();
    assert_eq!(
        to_screen(world, rect, test.project.pan, test.project.zoom),
        center
    );
    assert!(
        test.canvas
            .world_at(&test.project, rect.max + egui::vec2(20., 20.))
            .is_none()
    );
}

#[test]
fn secondary_drag_on_a_node_does_not_move_it_or_start_a_wire() {
    let mut graph = Graph::default();
    let node = graph.add(NodeKind::Number, [100., 100.]).unwrap();
    let mut test = CanvasTest::new(graph, 1.);
    test.frame(vec![]);
    let rect = test.canvas.last_rect.unwrap();
    for start in [
        rect.min + egui::vec2(140., 120.),
        output_pos(test.project.graph.node(node).unwrap(), rect, [0., 0.], 1.),
    ] {
        test.frame(vec![egui::Event::PointerMoved(start)]);
        test.frame(vec![egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        let end = start + egui::vec2(60., 50.);
        test.frame(vec![egui::Event::PointerMoved(end)]);
        test.frame(vec![egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(
            test.project.graph.node(node).unwrap().position,
            [100., 100.]
        );
        assert!(test.canvas.connecting.is_none());
        assert!(!test.canvas.wire_drag);
    }
}

#[test]
fn fixed_pointer_does_not_shrink_a_canvas_slider_range() {
    let mut graph = Graph::default();
    let sphere = graph.add(NodeKind::Sphere, [40., 40.]).unwrap();
    graph
        .node_mut(sphere)
        .unwrap()
        .params
        .insert("radius".into(), 600.);
    let mut test = CanvasTest::new(graph, 1.);
    test.frame(vec![]);
    let anchor = input_pos(
        test.project.graph.node(sphere).unwrap(),
        0,
        test.canvas.last_rect.unwrap(),
        test.project.pan,
        test.project.zoom,
    );
    let from = anchor + egui::vec2(140., 0.);
    let to = anchor + egui::vec2(125., 0.);
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    };
    test.frame(vec![egui::Event::PointerMoved(from)]);
    test.frame(vec![press(from, true)]);
    test.frame(vec![egui::Event::PointerMoved(to)]);
    let get = |test: &CanvasTest| test.project.graph.node(sphere).unwrap().params["radius"];
    let dragged = get(&test);
    assert!(dragged > 120. && dragged < 600.);
    for _ in 0..6 {
        test.frame(vec![]);
        assert_eq!(get(&test), dragged);
    }
    test.frame(vec![press(to, false)]);
    assert_eq!(get(&test), dragged);
}

fn text_paint(shape: &egui::Shape, expected: &str) -> Option<egui::Color32> {
    match shape {
        egui::Shape::Text(text) if text.galley.text() == expected => {
            Some(text.override_text_color.unwrap_or_else(|| {
                let color = text.galley.job.sections[0].format.color;
                if color == egui::Color32::PLACEHOLDER {
                    text.fallback_color
                } else {
                    color
                }
            }))
        }
        egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| text_paint(shape, expected)),
        _ => None,
    }
}

fn luminance(color: egui::Color32) -> f64 {
    let linear = |channel| {
        let v = f64::from(channel) / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
}

fn visible_contrast(color: egui::Color32, background: egui::Color32) -> f64 {
    let text = luminance(color);
    let background = luminance(background);
    (text.max(background) + 0.05) / (text.min(background) + 0.05)
}

fn value_paint(ctx: &egui::Context, initial: f64, hover: bool) -> egui::Color32 {
    let mut value = initial;
    let rect = egui::Rect::from_min_size(egui::pos2(48., 44.), egui::vec2(85., 24.));
    let event = hover.then(|| egui::Event::PointerMoved(rect.center()));
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400., 300.),
            )),
            events: event.into_iter().collect(),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let spec = &nodes::model::NodeKind::Number.spec().inputs[0];
                let response = parameter_number(ui, rect, 0, spec, &mut value, 1.);
                assert!(!response.changed());
            });
        },
    );
    assert_eq!(initial.to_bits(), value.to_bits());
    let expected = initial.to_string();
    output
        .shapes
        .iter()
        .find_map(|shape| text_paint(&shape.shape, &expected))
        .expect("numeric text in actual widget output")
}

#[test]
fn default_value_is_muted_but_readable_when_the_widget_is_idle() {
    let ctx = egui::Context::default();
    theme::configure(&ctx, theme::Mode::Melt);
    let passive_default = value_paint(&ctx, 1., false);
    let overridden = value_paint(&ctx, 1.25, false);
    let hovered_default = value_paint(&ctx, 1., true);
    assert_eq!(passive_default, theme::MELT_DIM);
    assert_eq!(overridden, theme::MELT_TEXT);
    assert_eq!(hovered_default, theme::MELT_TEXT);
    let surface = ctx.style().visuals.widgets.inactive.weak_bg_fill;
    assert!(visible_contrast(passive_default, surface) >= 4.5);
    assert!(visible_contrast(passive_default, surface) < visible_contrast(overridden, surface));
}

#[test]
fn canvas_numeric_edits_follow_the_downstream_contract() {
    // A Number wired only into a 0.05..0.8 relative-wall input must not accept
    // the generic ±1,000,000 range on the canvas.
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [40., 40.]).unwrap();
    let shell = graph.add(NodeKind::BioCoiledShell, [400., 40.]).unwrap();
    graph.connect(number, shell, "wall").unwrap();
    graph
        .node_mut(number)
        .unwrap()
        .params
        .insert("value".into(), 0.22);
    let mut test = CanvasTest::new(graph, 1.);
    test.focus_number(number, 0);
    test.enter("102.7");
    let params = &test.project.graph.node(number).unwrap().params;
    assert_eq!(params["value"], 0.8);
    assert!(
        !params.contains_key("wall"),
        "the canvas must keep writing Number's own value key"
    );

    // Integer contracts round direct entry as well as clamping it.
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [40., 40.]).unwrap();
    let sphere = graph.add(NodeKind::Sphere, [400., 40.]).unwrap();
    graph.connect(number, sphere, "segments").unwrap();
    let mut test = CanvasTest::new(graph, 1.);
    test.focus_number(number, 0);
    test.enter("500");
    assert_eq!(
        test.project.graph.node(number).unwrap().params["value"],
        192.
    );
}

#[test]
fn canvas_numeric_downstream_contract_does_not_clamp_a_loaded_value() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [40., 40.]).unwrap();
    let shell = graph.add(NodeKind::BioCoiledShell, [400., 40.]).unwrap();
    graph.connect(number, shell, "wall").unwrap();
    graph
        .node_mut(number)
        .unwrap()
        .params
        .insert("value".into(), 1.0);
    let mut test = CanvasTest::new(graph, 1.);
    for _ in 0..3 {
        test.frame(vec![]);
    }
    assert_eq!(
        test.project.graph.node(number).unwrap().params["value"].to_bits(),
        1.0_f64.to_bits()
    );
    test.focus_number(number, 0);
    test.confirm();
    assert_eq!(
        test.project.graph.node(number).unwrap().params["value"].to_bits(),
        1.0_f64.to_bits()
    );
}

#[test]
fn canvas_numeric_conflicting_downstream_contracts_keep_the_wide_range() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [40., 40.]).unwrap();
    let first = graph.add(NodeKind::BioCoiledShell, [400., 40.]).unwrap();
    let second = graph.add(NodeKind::BioCoiledShell, [760., 40.]).unwrap();
    graph.connect(number, first, "wall").unwrap();
    graph.connect(number, second, "turns").unwrap();
    let mut test = CanvasTest::new(graph, 1.);
    test.focus_number(number, 0);
    test.enter("102.7");
    assert_eq!(
        test.project.graph.node(number).unwrap().params["value"],
        102.7
    );
}

// RawInput takes logical points, just like the native integration. The physical
// pixel rounding below is an independent fixture, not a second DPI transform
// in the production canvas.
fn hidpi_frame(
    ctx: &egui::Context,
    canvas: &mut GraphCanvas,
    project: &mut Project,
    native_scale: f32,
    effective_scale: f32,
    physical_size: Vec2,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let mut raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            physical_size / effective_scale,
        )),
        events,
        ..Default::default()
    };
    raw.viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(native_scale);
    ctx.run(raw, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(30.);
            canvas.show(ui, project, None, false);
        });
    })
}

#[test]
fn hidpi_canvas_painted_header_and_click_agree_across_scale_transitions() {
    let ctx = egui::Context::default();
    let mut graph = Graph::default();
    let first = graph.add(NodeKind::Number, [30., 65.]).unwrap();
    let second = graph.add(NodeKind::Number, [300., 65.]).unwrap();
    let mut project = Project::new("HiDPI canvas", graph);
    let mut canvas = GraphCanvas::default();
    project.pan = [17., -9.];
    canvas.select_only(second);
    let mut target = first;
    for app_scale in [1., 1.25] {
        ctx.set_zoom_factor(app_scale);
        // Reuse the context and canvas, including the return to the first DPI.
        for (native_scale, physical_size) in [
            (1., egui::vec2(1600., 1000.)),
            (1.25, egui::vec2(1920., 1080.)),
            (1.5, egui::vec2(1800., 1200.)),
            (2., egui::vec2(1920., 1200.)),
            (1., egui::vec2(1600., 1000.)),
        ] {
            let effective_scale = native_scale * app_scale;
            for zoom in [0.8, 1.2] {
                project.zoom = zoom;
                let pan = project.pan;
                let mut frame = |events| {
                    hidpi_frame(
                        &ctx,
                        &mut canvas,
                        &mut project,
                        native_scale,
                        effective_scale,
                        physical_size,
                        events,
                    )
                };
                // Let egui apply its pending zoom factor and lay out widgets.
                frame(vec![]);
                let painted = frame(vec![]);
                assert!((ctx.pixels_per_point() - effective_scale).abs() < 0.001);
                let rect = canvas.last_rect.unwrap();
                let node = project.graph.node(target).unwrap();
                let world = node.position;
                // Expected header in points, independently of to_screen().
                let min = rect.min + egui::vec2(world[0] * zoom + pan[0], world[1] * zoom + pan[1]);
                let expected = Rect::from_min_size(min, egui::vec2(WIDTH, HEADER) * zoom);
                assert!(painted.shapes.iter().any(|clipped| {
                    matches!(&clipped.shape, Shape::Rect(shape)
                        if shape.rect.min.distance(expected.min) < 0.01
                            && shape.rect.max.distance(expected.max) < 0.01
                            && clipped.clip_rect.contains(expected.center()))
                }));
                let inside = min + egui::vec2(55., 18.) * zoom;
                let pixels = inside.to_vec2() * effective_scale;
                let click = egui::pos2(
                    pixels.x.round() / effective_scale,
                    pixels.y.round() / effective_scale,
                );
                assert!(rect.contains(click));
                let hit = canvas.world_at(&project, click).unwrap();
                // Half a physical pixel per axis, plus float arithmetic.
                let tolerance = 0.5 / effective_scale / zoom + 0.001;
                assert!((hit[0] - (world[0] + 55.)).abs() <= tolerance);
                assert!((hit[1] - (world[1] + 18.)).abs() <= tolerance);

                hidpi_frame(
                    &ctx,
                    &mut canvas,
                    &mut project,
                    native_scale,
                    effective_scale,
                    physical_size,
                    vec![egui::Event::PointerMoved(click)],
                );
                for pressed in [true, false] {
                    hidpi_frame(
                        &ctx,
                        &mut canvas,
                        &mut project,
                        native_scale,
                        effective_scale,
                        physical_size,
                        vec![egui::Event::PointerButton {
                            pos: click,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        }],
                    );
                }
                assert_eq!(canvas.selected, BTreeSet::from([target]));
                assert_eq!(project.graph.node(target).unwrap().position, world);
                assert_eq!((project.pan, project.zoom), (pan, zoom));
                target = if target == first { second } else { first };
            }
        }
    }
}

#[test]
fn hidpi_canvas_zoom_anchor_stays_within_one_physical_pixel() {
    for native_scale in [1., 1.25, 1.5, 2.] {
        for app_scale in [1., 1.25] {
            let scale = native_scale * app_scale;
            let rect = Rect::from_min_size(egui::pos2(73., 51.), egui::vec2(1400., 900.) / scale);
            for (zoom, scroll) in [(0.8, 120.), (1.2, -100.), (2.5, 500.), (0.1, -500.)] {
                let mut project = Project::new("HiDPI zoom", Graph::default());
                project.pan = [31., -47.];
                project.zoom = zoom;
                for anchor in [rect.center(), rect.min + egui::vec2(65., 90.)] {
                    let pixel = anchor.to_vec2() * scale;
                    let pointer = egui::pos2(pixel.x.round() / scale, pixel.y.round() / scale);
                    let world = [
                        (pointer.x - rect.min.x - project.pan[0]) / project.zoom,
                        (pointer.y - rect.min.y - project.pan[1]) / project.zoom,
                    ];
                    zoom_about(&mut project, rect, pointer, scroll);
                    let displayed = to_screen(world, rect, project.pan, project.zoom);
                    assert!(
                        displayed.distance(pointer) * scale < 1.,
                        "DPI {native_scale}, app scale {app_scale}, zoom {zoom}, scroll {scroll}"
                    );
                    assert!((0.1..=2.5).contains(&project.zoom));
                }
            }
        }
    }
}

// RawInput drives the actual node-header gesture used by the desktop UI.
#[test]
fn grid_snap_respects_ctrl_at_release_and_configured_spacing() {
    for (enabled, ctrl_at_release) in [(false, false), (true, false), (true, true)] {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Number, [100., 100.]).unwrap();
        let mut test = CanvasTest::new(graph, 1.);
        test.canvas.snap = enabled;
        test.canvas.set_grid_step(32);
        test.frame(vec![]);
        let start = test.canvas.last_rect.unwrap().min + egui::vec2(140., 120.);
        let end = start + egui::vec2(41., 26.);
        let button = |pos, pressed, ctrl| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers {
                ctrl,
                command: ctrl,
                ..Default::default()
            },
        };
        test.frame(vec![egui::Event::PointerMoved(start)]);
        test.frame(vec![button(start, true, false)]);
        test.frame(vec![egui::Event::PointerMoved(end)]);
        let moved = test.project.graph.node(id).unwrap().position;
        assert_ne!(moved, [100., 100.]);
        test.frame(vec![button(end, false, ctrl_at_release)]);
        let expected = if enabled && !ctrl_at_release {
            moved.map(|v| ui_polish::snap(v, 32.))
        } else {
            moved
        };
        assert_eq!(test.project.graph.node(id).unwrap().position, expected);
        assert_eq!(test.canvas.snap, enabled);
        assert_eq!(test.canvas.grid_step(), 32);
    }
}

#[test]
fn canvas_grid_spacing_is_bounded_and_default_is_unchanged() {
    let mut canvas = GraphCanvas::default();
    assert_eq!(canvas.grid_step(), 24);
    assert!(!canvas.snap);
    canvas.set_grid_step(0);
    assert_eq!(canvas.grid_step(), 1);
    canvas.set_grid_step(u16::MAX);
    assert_eq!(canvas.grid_step(), 1024);
    canvas.snap = true;
    assert_eq!(canvas.snap_status(false), "吸着 ON · 1024");
}

#[test]
fn canvas_numeric_drafts_do_not_reach_the_evaluator() {
    // Exercise an ordinary component input, not just the Number slider or a
    // detached DragValue. The same evaluator must retain both cached results
    // while the actual canvas text editor holds an uncommitted draft.
    for (text, cancel, expected) in [
        ("-1.25e-2", false, -0.0125_f64),
        ("2.5E+1", false, 25.0),
        ("2000000", false, 1_000_000.0),
        ("-2000000", false, -1_000_000.0),
        ("NaN", false, 7.0),
        ("inf", false, 7.0),
        ("-inf", false, 7.0),
        ("Infinity", false, 7.0),
        ("-Infinity", false, 7.0),
        ("1e999", false, 7.0),
        ("1e-", false, 7.0),
        ("12.5", true, 7.0),
    ] {
        let mut graph = Graph::default();
        let edited = graph.add(NodeKind::Add, [40., 40.]).unwrap();
        let downstream = graph.add(NodeKind::Add, [400., 40.]).unwrap();
        let params = &mut graph.node_mut(edited).unwrap().params;
        params.insert("a".into(), 7.);
        params.insert("b".into(), 2.);
        graph
            .node_mut(downstream)
            .unwrap()
            .params
            .insert("b".into(), 3.);
        graph.connect(edited, downstream, "a").unwrap();
        let before = graph.clone();
        let mut test = CanvasTest::new(graph, 1.);
        let mut evaluator = Evaluator::default();
        let initial = evaluator.evaluate(&test.project.graph, &|| false);
        assert_eq!(scalar(&initial, edited), 9.);
        assert_eq!(scalar(&initial, downstream), 12.);

        test.focus_number(edited, 0);
        let select_all = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        test.frame(vec![
            key(egui::Key::A, true, select_all),
            key(egui::Key::A, false, select_all),
        ]);
        for character in text.chars() {
            test.frame(vec![egui::Event::Text(character.to_string())]);
            assert_eq!(test.project.graph, before, "draft {text}: {character}");
            assert!(persistence::same_parameter_bits(
                &before,
                &test.project.graph
            ));
            let evaluated = evaluator.evaluate(&test.project.graph, &|| false);
            assert_eq!(evaluated.computed, 0, "draft {text}: {character}");
            assert_eq!(scalar(&evaluated, edited), 9.);
            assert_eq!(scalar(&evaluated, downstream), 12.);
        }

        if cancel {
            for pressed in [true, false] {
                test.frame(vec![key(egui::Key::Escape, pressed, egui::Modifiers::NONE)]);
            }
            test.frame(vec![]);
            assert!(!test.context.wants_keyboard_input());
        } else {
            test.confirm();
        }
        let mut expected_graph = before;
        expected_graph
            .node_mut(edited)
            .unwrap()
            .params
            .insert("a".into(), expected);
        assert_eq!(test.project.graph, expected_graph, "final {text}");
        assert!(persistence::same_parameter_bits(
            &expected_graph,
            &test.project.graph
        ));
        test.project.graph.validate().unwrap();
        let evaluated = evaluator.evaluate(&test.project.graph, &|| false);
        assert_eq!(evaluated.computed, if expected == 7. { 0 } else { 2 });
        // The edited input is clamped to its declared range, so the edited
        // Add evaluates. A clamped extreme pushes its result past the
        // downstream Add's declared input range: main's input validation
        // rejects that downstream, which is not a numeric-editor failure.
        assert_eq!(scalar(&evaluated, edited), expected + 2.);
        if (expected + 2.).abs() > 1_000_000. {
            assert!(evaluated.outputs[&downstream].is_err());
        } else {
            assert_eq!(scalar(&evaluated, downstream), (expected + 2.) + 3.);
        }
    }
}
