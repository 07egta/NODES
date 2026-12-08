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

// Exercise a non-Number card with an actual downstream consumer. The edited
// input starts either inherited or explicitly overridden; its sibling and the
// consumer's input must not be rewritten.
fn numeric_boundary_graph(initial: Option<f64>) -> (Graph, NodeId, NodeId) {
    let mut graph = Graph::default();
    let add = graph.add(NodeKind::Add, [40., 40.]).unwrap();
    let multiply = graph.add(NodeKind::Multiply, [380., 40.]).unwrap();
    let params = &mut graph.node_mut(add).unwrap().params;
    if let Some(value) = initial {
        params.insert("a".into(), value);
    } else {
        params.remove("a");
    }
    params.insert("b".into(), 3.);
    graph
        .node_mut(multiply)
        .unwrap()
        .params
        .insert("b".into(), 2.);
    graph.connect(add, multiply, "a").unwrap();
    graph.validate().unwrap();
    (graph, add, multiply)
}

#[test]
fn canvas_numeric_boundary_committed_finite_text_reaches_downstream() {
    let (graph, add, multiply) = numeric_boundary_graph(None);
    let mut test = CanvasTest::new(graph, 1.);
    let mut evaluator = Evaluator::default();
    assert_eq!(
        scalar(&evaluator.evaluate(&test.project.graph, &|| false), multiply),
        6.
    );
    for (text, expected, downstream) in [
        ("-1.25", -1.25, 3.5),
        (".125", 0.125, 6.25),
        ("-2.5e-1", -0.25, 5.5),
        ("+2.5E+1", 25., 56.),
        ("1e20", 1_000_000., 2_000_006.),
        ("-1e20", -1_000_000., -1_999_994.),
    ] {
        let mut expected_graph = test.project.graph.clone();
        expected_graph
            .node_mut(add)
            .unwrap()
            .params
            .insert("a".into(), expected);
        test.focus_number(add, 0);
        test.enter(text);
        assert_eq!(test.project.graph, expected_graph, "{text}");
        assert!(persistence::same_parameter_bits(
            &test.project.graph,
            &expected_graph
        ));
        test.project.graph.validate().unwrap();

        let warm = evaluator.evaluate(&test.project.graph, &|| false);
        let fresh = Evaluator::default().evaluate(&test.project.graph, &|| false);
        assert_eq!(scalar(&warm, add), expected + 3., "{text}");
        assert_eq!(scalar(&warm, multiply), downstream, "{text}");
        assert_eq!(scalar(&fresh, multiply), downstream, "{text}");
    }
}

#[test]
fn canvas_numeric_boundary_rejected_drafts_never_change_graph_or_output() {
    for initial in [None, Some(7.)] {
        for cancel in [false, true] {
            let (graph, add, multiply) = numeric_boundary_graph(initial);
            let before = graph.clone();
            let mut test = CanvasTest::new(graph, 1.);
            let mut evaluator = Evaluator::default();
            let expected = (initial.unwrap_or(0.) + 3.) * 2.;
            assert_eq!(
                scalar(&evaluator.evaluate(&test.project.graph, &|| false), multiply),
                expected
            );
            for text in [
                // Non-finite literals and overflowing exponents.
                "NaN",
                "inf",
                "-inf",
                "Infinity",
                "-Infinity",
                "1e309",
                "-1e309",
                // Invalid scalar expressions and incomplete numeric drafts.
                "1/0",
                "sqrt(-1)",
                "1e-",
                "-",
                ".",
            ] {
                test.focus_number(add, 0);
                let select_all = egui::Modifiers {
                    ctrl: true,
                    command: true,
                    ..Default::default()
                };
                // A single text event models a paste or replacement, not the
                // separate per-keystroke deferred-commit contract in PR #1638.
                test.frame(vec![
                    key(egui::Key::A, true, select_all),
                    key(egui::Key::A, false, select_all),
                    egui::Event::Text(text.into()),
                ]);
                assert_eq!(test.project.graph, before, "draft: {text}");
                assert!(persistence::same_parameter_bits(&test.project.graph, &before));
                assert_eq!(
                    scalar(&evaluator.evaluate(&test.project.graph, &|| false), multiply),
                    expected,
                    "draft: {text}"
                );

                if cancel {
                    for pressed in [true, false] {
                        let event = key(egui::Key::Escape, pressed, egui::Modifiers::NONE);
                        test.frame(vec![event]);
                    }
                    test.frame(vec![]);
                    assert!(!test.context.wants_keyboard_input());
                } else {
                    test.confirm();
                }
                assert_eq!(test.project.graph, before, "final: {text}");
                assert!(persistence::same_parameter_bits(&test.project.graph, &before));
                let params = &test.project.graph.node(add).unwrap().params;
                assert_eq!(params.get("a").copied(), initial);
                test.project.graph.validate().unwrap();
                let warm = evaluator.evaluate(&test.project.graph, &|| false);
                let fresh = Evaluator::default().evaluate(&test.project.graph, &|| false);
                assert_eq!(scalar(&warm, multiply), expected, "final: {text}");
                assert_eq!(scalar(&fresh, multiply), expected, "final: {text}");
            }
        }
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
