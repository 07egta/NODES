//! Headless regression coverage for the actual numeric widgets used by both editors.
use super::{
    InputSpec, NodeKind, inspector_parameter_editor, parameter_drag_value, parameter_track,
};
use eframe::egui;

#[derive(Clone, Copy, Debug)]
enum Editor {
    Inspector,
    CanvasTrack,
    CanvasNumber,
}

fn frame(
    context: &egui::Context,
    editor: Editor,
    spec: &InputSpec,
    value: &mut f64,
    events: Vec<egui::Event>,
) -> egui::Response {
    let mut response = None;
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        events,
        ..Default::default()
    };
    let _ = context.run(input, |context| {
        egui::CentralPanel::default().show(context, |ui| {
            ui.spacing_mut().slider_width = 120.0;
            ui.spacing_mut().item_spacing.x = 8.0;
            response = Some(match editor {
                Editor::Inspector => inspector_parameter_editor(ui, value, spec),
                Editor::CanvasTrack => ui.add(parameter_track(value, spec, false)),
                Editor::CanvasNumber => ui.add(parameter_drag_value(value, spec)),
            });
        });
    });
    response.expect("the numeric widget was rendered")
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

fn focus(context: &egui::Context, editor: Editor, spec: &InputSpec, value: &mut f64) {
    let response = frame(context, editor, spec, value, Vec::new());
    let position = match editor {
        // The value button follows the 120-point track and 8-point item gap.
        Editor::Inspector => egui::pos2(response.rect.left() + 133.0, response.rect.center().y),
        Editor::CanvasNumber => response.rect.center(),
        Editor::CanvasTrack => panic!("the track has no text editor"),
    };
    assert!(response.rect.contains(position));
    for pressed in [true, false] {
        frame(
            context,
            editor,
            spec,
            value,
            vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    frame(context, editor, spec, value, Vec::new());
    assert!(
        context.wants_keyboard_input(),
        "{editor:?} did not gain text focus"
    );
}

fn confirm(context: &egui::Context, editor: Editor, spec: &InputSpec, value: &mut f64) {
    for pressed in [true, false] {
        frame(
            context,
            editor,
            spec,
            value,
            vec![key(egui::Key::Enter, pressed, egui::Modifiers::NONE)],
        );
    }
    // Exercise focus-loss parsing and subsequent passive rendering as well.
    frame(context, editor, spec, value, Vec::new());
    assert!(
        !context.wants_keyboard_input(),
        "Enter did not end text editing"
    );
}

fn type_value(editor: Editor, spec: &InputSpec, initial: f64, text: &str) -> f64 {
    let context = egui::Context::default();
    let mut value = initial;
    focus(&context, editor, spec, &mut value);
    let select_all = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    frame(
        &context,
        editor,
        spec,
        &mut value,
        vec![
            key(egui::Key::A, true, select_all),
            key(egui::Key::A, false, select_all),
            egui::Event::Text(text.into()),
        ],
    );
    confirm(&context, editor, spec, &mut value);
    value
}

/// Drive the real inspector row so its storage key is exercised, not only the
/// numeric widget.
fn edit_inspector_parameter(
    node: &mut nodes::model::Node,
    spec: &InputSpec,
    default: f64,
    text: &str,
) {
    let context = egui::Context::default();
    let mut frame = |events| {
        let mut response = None;
        let _ = context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(700., 450.),
                )),
                events,
                ..Default::default()
            },
            |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    ui.spacing_mut().slider_width = 120.;
                    ui.spacing_mut().item_spacing.x = 8.;
                    response = Some(super::inspector_numeric_parameter(ui, node, spec, default));
                });
            },
        );
        response.expect("the inspector numeric row was rendered")
    };
    let response = frame(vec![]);
    let position = egui::pos2(response.rect.left() + 133.0, response.rect.center().y);
    assert!(response.rect.contains(position));
    for pressed in [true, false] {
        frame(vec![
            egui::Event::PointerMoved(position),
            egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    frame(vec![]);
    assert!(context.wants_keyboard_input(), "the row did not gain focus");
    let select_all = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    frame(vec![
        key(egui::Key::A, true, select_all),
        key(egui::Key::A, false, select_all),
        egui::Event::Text(text.into()),
    ]);
    for pressed in [true, false] {
        frame(vec![key(egui::Key::Enter, pressed, egui::Modifiers::NONE)]);
    }
    frame(vec![]);
    assert!(
        !context.wants_keyboard_input(),
        "Enter did not end text editing"
    );
}

fn reset_inspector_parameter(node: &mut nodes::model::Node, input: &InputSpec) {
    let ctx = egui::Context::default();
    let mut frame = |events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(700., 450.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        super::inspector_numeric_parameter(ui, node, input, input.default.unwrap());
                    });
                });
            },
        )
    };
    fn reset_point(shape: &egui::Shape) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == "↺" => Some(t.pos + t.galley.size() * 0.5),
            egui::Shape::Vec(shapes) => shapes.iter().find_map(reset_point),
            _ => None,
        }
    }
    let pos = frame(vec![])
        .shapes
        .iter()
        .find_map(|shape| reset_point(&shape.shape))
        .unwrap();
    frame(vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
}

#[test]
fn inspector_reset_removes_override_without_changing_sibling_parameter() {
    let mut graph = nodes::model::Graph::default();
    let id = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let node = graph.node_mut(id).unwrap();
    let input = &NodeKind::Add.spec().inputs[0];
    let sibling = NodeKind::Add.spec().inputs[1].key;
    node.params.insert(input.key.into(), 3.);
    node.params.insert(sibling.into(), 7.);
    reset_inspector_parameter(node, input);
    let bytes = serde_json::to_vec(&nodes::persistence::Project::new("reset", graph)).unwrap();
    let read = nodes::persistence::decode_project(&bytes).unwrap();
    let params = &read.graph.node(id).unwrap().params;
    assert_eq!(
        params.get(input.key),
        None,
        "reset must inherit the metadata default"
    );
    assert_eq!(params.get(sibling), Some(&7.));
}

#[test]
fn inspector_reset_clears_an_explicit_default_and_preserves_inherit_state() {
    let mut graph = nodes::model::Graph::default();
    let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let node = graph.node_mut(id).unwrap();
    let input = &NodeKind::Number.spec().inputs[0];
    node.params.insert(input.key.into(), input.default.unwrap());
    reset_inspector_parameter(node, input);
    assert!(!node.params.contains_key(input.key));
    reset_inspector_parameter(node, input);
    assert!(!node.params.contains_key(input.key));
}

#[test]
fn passive_numeric_widgets_preserve_every_registered_default() {
    let context = egui::Context::default();
    let kinds = NodeKind::all()
        .iter()
        .copied()
        .chain(std::iter::once(NodeKind::Cluster));
    for kind in kinds {
        for spec in kind.spec().inputs {
            let Some(default) = spec.default else {
                continue;
            };
            for editor in [Editor::Inspector, Editor::CanvasTrack, Editor::CanvasNumber] {
                let mut value = default;
                for _ in 0..2 {
                    let response = frame(&context, editor, spec, &mut value, Vec::new());
                    assert_eq!(
                        value.to_bits(),
                        default.to_bits(),
                        "{kind:?}.{} changed without input in {editor:?}",
                        spec.key,
                    );
                    assert!(!response.changed(), "passive rendering reported an edit");
                }
            }
        }
    }
}

#[test]
fn typed_numbers_keep_precision_and_can_exceed_the_convenience_track_range() {
    let radius = &NodeKind::Sphere.spec().inputs[0];
    for editor in [Editor::Inspector, Editor::CanvasNumber] {
        for (text, expected) in [("30", 30.0_f64), ("30.123456", 30.123456), ("500", 500.0)] {
            let value = type_value(editor, radius, 25.0, text);
            assert_eq!(value.to_bits(), expected.to_bits(), "{editor:?}: {text}");
        }
    }
}

#[test]
fn numeric_edits_enforce_metadata_bounds_finite_values_and_integers() {
    let radius = &NodeKind::Sphere.spec().inputs[0];
    let segments = &NodeKind::Sphere.spec().inputs[1];
    for editor in [Editor::Inspector, Editor::CanvasNumber] {
        assert_eq!(type_value(editor, radius, 25.0, "2000"), 1000.0);
        assert_eq!(type_value(editor, radius, 25.0, "-5"), 0.1);
        assert_eq!(type_value(editor, radius, 25.0, "NaN"), 25.0);
        assert_eq!(type_value(editor, radius, 25.0, "inf"), 25.0);
        assert_eq!(type_value(editor, radius, 25.0, "Infinity"), 25.0);
        assert_eq!(type_value(editor, segments, 48.0, "49.7"), 50.0);
        assert_eq!(type_value(editor, segments, 48.0, "500"), 192.0);
    }
}

#[test]
fn focus_and_enter_without_editing_preserve_loaded_precision() {
    let radius = &NodeKind::Sphere.spec().inputs[0];
    for editor in [Editor::Inspector, Editor::CanvasNumber] {
        for original in [30.123_456_789_012_344_f64, 500.123_456_789] {
            let context = egui::Context::default();
            let mut value = original;
            focus(&context, editor, radius, &mut value);
            confirm(&context, editor, radius, &mut value);
            assert_eq!(value.to_bits(), original.to_bits(), "{editor:?}");
        }
    }
}

#[test]
fn typed_signed_zero_survives_both_numeric_editors() {
    let spec = &NodeKind::Number.spec().inputs[0];
    for editor in [Editor::Inspector, Editor::CanvasNumber] {
        for (initial, text, expected) in [
            (0.0_f64, "-0", -0.0_f64),
            (0.0_f64, "−0", -0.0_f64),
            (-0.0_f64, "0", 0.0_f64),
        ] {
            let value = type_value(editor, spec, initial, text);
            assert_eq!(value.to_bits(), expected.to_bits(), "{editor:?}: {text}");
        }
    }
}

#[test]
fn constant_expressions_work_in_both_numeric_editors() {
    let spec = &NodeKind::Number.spec().inputs[0];
    for editor in [Editor::Inspector, Editor::CanvasNumber] {
        for (text, expected) in [
            ("180/2", 90.0),
            ("(2+3)*4", 20.0),
            ("sqrt(81)", 9.0),
            ("２×３", 6.0),
            ("1e-6*2", 2e-6),
        ] {
            assert_eq!(type_value(editor, spec, 25.0, text), expected);
        }
        for text in ["1/0", "sqrt(-1)", "x+2", "0*x", "2+", "NaN"] {
            assert_eq!(type_value(editor, spec, 25.0, text), 25.0);
        }
    }
}

#[test]
fn constant_expressions_respect_integer_and_metadata_bounds() {
    let radius = &NodeKind::Sphere.spec().inputs[0];
    let segments = &NodeKind::Sphere.spec().inputs[1];
    for editor in [Editor::Inspector, Editor::CanvasNumber] {
        assert_eq!(type_value(editor, radius, 25.0, "2000/2+1"), 1000.0);
        assert_eq!(type_value(editor, segments, 48.0, "99/2"), 50.0);
    }
}

fn held_track_center(
    context: &egui::Context,
    editor: Editor,
    spec: &InputSpec,
    value: &mut f64,
) -> (egui::Pos2, f64) {
    let rect = frame(context, editor, spec, value, vec![]).rect;
    let from = egui::pos2(rect.left() + 111.0, rect.center().y);
    let to = egui::pos2(rect.left() + 76.0, rect.center().y);
    frame(
        context,
        editor,
        spec,
        value,
        vec![egui::Event::PointerMoved(from)],
    );
    frame(context, editor, spec, value, vec![track_press(from, true)]);
    frame(
        context,
        editor,
        spec,
        value,
        vec![egui::Event::PointerMoved(to)],
    );
    (to, *value)
}

fn track_press(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    }
}

fn track_does_not_change_while_stationary(editor: Editor) {
    let ctx = egui::Context::default();
    let radius = &NodeKind::Sphere.spec().inputs[0];
    let mut value = 600.0;
    let (point, expected) = held_track_center(&ctx, editor, radius, &mut value);
    assert!(expected > 120.0 && expected < 600.0);
    for _ in 0..5 {
        frame(&ctx, editor, radius, &mut value, vec![]);
        assert_eq!(value, expected, "stationary pointer drifted in {editor:?}");
    }
    frame(
        &ctx,
        editor,
        radius,
        &mut value,
        vec![track_press(point, false)],
    );
    assert_eq!(value, expected, "release remapped the same point");

    // A cancel/release is not a project range change: the next drag uses
    // a new value-dependent range instead of reusing the old 600.0 limit.
    value = 60.0;
    let (point, current) = held_track_center(&ctx, editor, radius, &mut value);
    assert!(current <= 120.0, "new gesture inherited the old range");
    frame(
        &ctx,
        editor,
        radius,
        &mut value,
        vec![track_press(point, false)],
    );
}

#[test]
fn inspector_convenience_track_stays_still_during_outlier_drag() {
    track_does_not_change_while_stationary(Editor::Inspector);
}

#[test]
fn canvas_convenience_track_stays_still_during_outlier_drag() {
    track_does_not_change_while_stationary(Editor::CanvasTrack);
}

#[test]
fn inspector_number_row_follows_an_unambiguous_downstream_contract() {
    let mut graph = nodes::model::Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let shell = graph.add(NodeKind::BioCoiledShell, [260., 0.]).unwrap();
    graph.connect(number, shell, "wall").unwrap();
    let input = &NodeKind::Number.spec().inputs[0];
    let spec = super::inspector_numeric_spec(&graph, graph.node(number).unwrap(), input)
        .expect("one numeric consumer defines the editing contract");
    assert_eq!(spec.key, "value");
    assert_eq!(spec.default, input.default);
    assert_eq!(
        (spec.min, spec.max, spec.step, spec.integer),
        (0.05, 0.8, 0.01, false)
    );
    // Drawing the row must not rewrite a stored value that predates the wire.
    let context = egui::Context::default();
    let mut loaded = 1.0;
    for _ in 0..2 {
        let response = frame(&context, Editor::Inspector, &spec, &mut loaded, vec![]);
        assert!(!response.changed());
        assert_eq!(loaded.to_bits(), 1.0_f64.to_bits());
    }
    assert_eq!(type_value(Editor::Inspector, &spec, 0.22, "102.7"), 0.8);
}

#[test]
fn inspector_number_row_stores_edits_under_its_own_value_key() {
    let mut graph = nodes::model::Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let shell = graph.add(NodeKind::BioCoiledShell, [260., 0.]).unwrap();
    graph.connect(number, shell, "wall").unwrap();
    let input = &NodeKind::Number.spec().inputs[0];
    let spec = super::inspector_numeric_spec(&graph, graph.node(number).unwrap(), input)
        .expect("one numeric consumer defines the editing contract");
    assert_eq!(spec.key, "value");
    let mut node = graph.node(number).unwrap().clone();
    node.params.insert("value".into(), 0.22);
    edit_inspector_parameter(&mut node, &spec, input.default.unwrap(), "102.7");
    assert_eq!(node.params.get("value"), Some(&0.8));
    assert!(
        !node.params.contains_key("wall"),
        "the downstream key must not leak into the Number's params"
    );
}

#[test]
fn inspector_number_row_keeps_its_own_range_when_consumers_conflict() {
    let mut graph = nodes::model::Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let first = graph.add(NodeKind::BioCoiledShell, [260., 0.]).unwrap();
    let second = graph.add(NodeKind::BioCoiledShell, [520., 0.]).unwrap();
    graph.connect(number, first, "wall").unwrap();
    graph.connect(number, second, "turns").unwrap();
    let input = &NodeKind::Number.spec().inputs[0];
    assert!(super::inspector_numeric_spec(&graph, graph.node(number).unwrap(), input).is_none());
    assert_eq!(type_value(Editor::Inspector, input, 1.0, "102.7"), 102.7);
}

#[test]
fn inspector_text_does_not_publish_intermediate_digits() {
    let context = egui::Context::default();
    let spec = &NodeKind::Number.spec().inputs[0];
    let mut value = 12.;
    focus(&context, Editor::Inspector, spec, &mut value);
    let select_all = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    frame(
        &context,
        Editor::Inspector,
        spec,
        &mut value,
        vec![
            key(egui::Key::A, true, select_all),
            key(egui::Key::A, false, select_all),
            egui::Event::Text("4".into()),
        ],
    );
    assert_eq!(value, 12.);
    frame(
        &context,
        Editor::Inspector,
        spec,
        &mut value,
        vec![egui::Event::Text("5".into())],
    );
    assert_eq!(value, 12.);
    confirm(&context, Editor::Inspector, spec, &mut value);
    assert_eq!(value, 45.);
}

#[test]
fn inspector_invalid_expression_keeps_previous_value() {
    let spec = &NodeKind::Number.spec().inputs[0];
    assert_eq!(type_value(Editor::Inspector, spec, 12., "1/0"), 12.);
    assert_eq!(type_value(Editor::Inspector, spec, 12., "invalid"), 12.);
}

#[test]
fn inspector_unchanged_focus_preserves_out_of_range_value() {
    let context = egui::Context::default();
    let spec = &NodeKind::Number.spec().inputs[0];
    let mut value = spec.max + 1.;
    let original = value;
    focus(&context, Editor::Inspector, spec, &mut value);
    confirm(&context, Editor::Inspector, spec, &mut value);
    assert_eq!(value.to_bits(), original.to_bits());
}

fn select_draft(context: &egui::Context, editor: Editor, spec: &InputSpec, value: &mut f64) {
    let select_all = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    frame(
        context,
        editor,
        spec,
        value,
        vec![
            key(egui::Key::A, true, select_all),
            key(egui::Key::A, false, select_all),
        ],
    );
}

fn type_draft(
    context: &egui::Context,
    editor: Editor,
    spec: &InputSpec,
    value: &mut f64,
    text: &str,
) {
    let before = value.to_bits();
    for character in text.chars() {
        let response = frame(
            context,
            editor,
            spec,
            value,
            vec![egui::Event::Text(character.to_string())],
        );
        assert_eq!(value.to_bits(), before, "{editor:?}: {text}");
        assert!(!response.changed(), "draft reported a committed edit");
    }
    let response = frame(context, editor, spec, value, vec![]);
    assert_eq!(value.to_bits(), before);
    assert!(!response.changed());
}

#[test]
fn direct_entry_defers_each_keystroke_until_enter() {
    let spec = &NodeKind::Number.spec().inputs[0];
    for editor in [Editor::Inspector, Editor::CanvasNumber] {
        for (text, expected) in [
            ("-1.25e-2", -0.0125_f64),
            ("+2.5E+1", 25.0),
            (".125", 0.125),
            ("-0", -0.0),
            ("１ｅ−３", 0.001),
            ("－１２．５", -12.5),
            ("＋１．２５", 1.25),
            ("（２＋３）×４", 20.0),
            ("sqrt(81)", 9.0),
        ] {
            let context = egui::Context::default();
            let mut value = 7.0;
            focus(&context, editor, spec, &mut value);
            select_draft(&context, editor, spec, &mut value);
            type_draft(&context, editor, spec, &mut value, text);
            confirm(&context, editor, spec, &mut value);
            assert_eq!(value.to_bits(), expected.to_bits(), "{editor:?}: {text}");
            assert!(!frame(&context, editor, spec, &mut value, vec![]).changed());
        }
    }
}

#[test]
fn invalid_final_draft_keeps_the_last_committed_value() {
    let spec = &NodeKind::Number.spec().inputs[0];
    for editor in [Editor::Inspector, Editor::CanvasNumber] {
        for text in ["12あ", "1e-", "-", ".", "1,25", "1e999", "2/0", "NaN"] {
            let context = egui::Context::default();
            let mut value = 7.0;
            focus(&context, editor, spec, &mut value);
            select_draft(&context, editor, spec, &mut value);
            type_draft(&context, editor, spec, &mut value, text);
            confirm(&context, editor, spec, &mut value);
            assert_eq!(value, 7.0, "{editor:?}: {text}");
        }
    }
}

fn leave_numeric_field(context: &egui::Context, editor: Editor, spec: &InputSpec, value: &mut f64) {
    let outside = egui::pos2(700.0, 500.0);
    for pressed in [true, false] {
        frame(
            context,
            editor,
            spec,
            value,
            vec![
                egui::Event::PointerMoved(outside),
                track_press(outside, pressed),
            ],
        );
    }
    frame(context, editor, spec, value, vec![]);
    assert!(!context.wants_keyboard_input());
}

#[test]
fn direct_entry_focus_loss_commits_valid_text_but_not_invalid_text() {
    let spec = &NodeKind::Number.spec().inputs[0];
    for editor in [Editor::Inspector, Editor::CanvasNumber] {
        for (text, expected) in [("２×３", 6.0), ("12あ", 7.0)] {
            let context = egui::Context::default();
            let mut value = 7.0;
            focus(&context, editor, spec, &mut value);
            select_draft(&context, editor, spec, &mut value);
            type_draft(&context, editor, spec, &mut value, text);
            leave_numeric_field(&context, editor, spec, &mut value);
            assert_eq!(value, expected, "{editor:?}: {text}");
        }
    }
}

#[test]
fn escape_discards_pending_text_and_next_edit_can_commit() {
    let spec = &NodeKind::Number.spec().inputs[0];
    for editor in [Editor::Inspector, Editor::CanvasNumber] {
        let context = egui::Context::default();
        let mut value = 7.0;
        focus(&context, editor, spec, &mut value);
        select_draft(&context, editor, spec, &mut value);
        type_draft(&context, editor, spec, &mut value, "12.5");
        for pressed in [true, false] {
            frame(
                &context,
                editor,
                spec,
                &mut value,
                vec![key(egui::Key::Escape, pressed, egui::Modifiers::NONE)],
            );
        }
        frame(&context, editor, spec, &mut value, vec![]);
        assert!(!context.wants_keyboard_input());
        assert_eq!(value, 7.0);
        focus(&context, editor, spec, &mut value);
        select_draft(&context, editor, spec, &mut value);
        type_draft(&context, editor, spec, &mut value, "2.5");
        confirm(&context, editor, spec, &mut value);
        assert_eq!(value, 2.5);
    }
}

#[test]
fn untouched_loaded_out_of_range_value_is_not_clamped_on_focus_loss() {
    let spec = &NodeKind::Sphere.spec().inputs[0];
    for editor in [Editor::Inspector, Editor::CanvasNumber] {
        for enter in [false, true] {
            let context = egui::Context::default();
            let original = 1_500.123_456_789_f64;
            let mut value = original;
            focus(&context, editor, spec, &mut value);
            if enter {
                confirm(&context, editor, spec, &mut value);
            } else {
                leave_numeric_field(&context, editor, spec, &mut value);
            }
            assert_eq!(value.to_bits(), original.to_bits(), "{editor:?}");
        }
    }
}
