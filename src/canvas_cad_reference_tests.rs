use super::*;
use nodes::cad_scene::CadMetadata;
use nodes::model::{Graph, Value};

fn frame(
    ctx: &egui::Context,
    canvas: &mut GraphCanvas,
    project: &mut Project,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 570.))),
            events,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                canvas.show(ui, project, None, false);
            });
        },
    )
}

fn click(
    ctx: &egui::Context,
    canvas: &mut GraphCanvas,
    project: &mut Project,
    pos: Pos2,
    button: egui::PointerButton,
) -> egui::FullOutput {
    frame(ctx, canvas, project, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(
            ctx,
            canvas,
            project,
            vec![egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
    frame(ctx, canvas, project, vec![])
}

fn find_text(output: &egui::FullOutput, expected: &str) -> Option<Pos2> {
    fn find(shape: &egui::Shape, expected: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == expected => {
                Some(text.visual_bounding_rect().center())
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, expected)),
            _ => None,
        }
    }
    output.shapes.iter().find_map(|shape| {
        find(&shape.shape, expected).filter(|point| shape.clip_rect.contains(*point))
    })
}

fn fixture() -> (egui::Context, GraphCanvas, Project, NodeId, ObjectId) {
    let ctx = egui::Context::default();
    theme::configure(&ctx, theme::Mode::Melt);
    let mut graph = Graph::default();
    let target = graph.add(NodeKind::ParamPoint, [260., 100.]).unwrap();
    let mut project = Project::new("CAD menu", graph);
    project.pan = [0., 0.];
    project.zoom = 1.;
    let object = project
        .cad_insert(
            &Value::Point([2., 3., 4.]),
            CadMetadata {
                name: "test point".into(),
                ..Default::default()
            },
            &|| false,
        )
        .unwrap();
    let mut canvas = GraphCanvas::default();
    frame(&ctx, &mut canvas, &mut project, vec![]);
    (ctx, canvas, project, target, object)
}

#[test]
fn cad_right_click_menu_is_available_on_empty_typed_input() {
    let (ctx, mut canvas, mut p, target, _) = fixture();
    let at = input_pos(
        p.graph.node(target).unwrap(),
        0,
        canvas.last_rect.unwrap(),
        p.pan,
        p.zoom,
    );
    let before = p.clone();
    let painted = click(
        &ctx,
        &mut canvas,
        &mut p,
        at,
        egui::PointerButton::Secondary,
    );
    assert!(find_text(&painted, "CAD オブジェクトを参照…").is_some());
    assert_eq!(p, before);
}

#[test]
fn canvas_operation_uses_shared_assignment_and_rejects_old_document_intent() {
    let (_, mut canvas, mut p, target, object) = fixture();
    let action = CadInputIntent {
        target,
        key: "point",
        object,
        epoch: canvas.wire_menu_epoch,
    };
    canvas.restore_graph(&p.graph);
    let before = p.clone();
    assert_eq!(canvas.commit_cad_input(&mut p, action), Ok(None));
    assert_eq!(p, before);

    let action = CadInputIntent {
        epoch: canvas.wire_menu_epoch,
        ..action
    };
    let source = canvas.commit_cad_input(&mut p, action).unwrap().unwrap();
    assert_eq!(p.graph.node(target).unwrap().inputs["point"], source);
    let before = p.clone();
    assert!(canvas.commit_cad_input(&mut p, action).is_err());
    assert_eq!(p, before);
}

#[test]
fn canvas_operation_revalidates_deleted_and_disabled_targets() {
    let (_, canvas, mut p, target, object) = fixture();
    let action = CadInputIntent {
        target,
        key: "point",
        object,
        epoch: canvas.wire_menu_epoch,
    };
    p.graph.node_mut(target).unwrap().off = true;
    let before = p.clone();
    assert!(canvas.commit_cad_input(&mut p, action).is_err());
    assert_eq!(p, before);
    p.graph.node_mut(target).unwrap().off = false;
    p.cad_remove(object).unwrap();
    let before = p.clone();
    assert!(canvas.commit_cad_input(&mut p, action).is_err());
    assert_eq!(p, before);
}

fn open_object_list(
    ctx: &egui::Context,
    canvas: &mut GraphCanvas,
    p: &mut Project,
    target: NodeId,
) -> egui::FullOutput {
    let port = input_pos(
        p.graph.node(target).unwrap(),
        0,
        canvas.last_rect.unwrap(),
        p.pan,
        p.zoom,
    );
    let painted = click(ctx, canvas, p, port, egui::PointerButton::Secondary);
    let entry = find_text(&painted, "CAD オブジェクトを参照…").expect("CAD picker entry");
    // The real egui submenu can open by hover or click.
    for _ in 0..12 {
        let painted = frame(ctx, canvas, p, vec![egui::Event::PointerMoved(entry)]);
        if find_text(&painted, "選択を取り消す").is_some() {
            return painted;
        }
    }
    let painted = click(ctx, canvas, p, entry, egui::PointerButton::Primary);
    assert!(find_text(&painted, "選択を取り消す").is_some());
    painted
}

fn choice_label(object: ObjectId) -> String {
    format!("#{} · test point", object.0)
}

#[test]
fn real_picker_confirmation_and_cancellation_are_atomic() {
    let (ctx, mut canvas, mut p, target, _) = fixture();
    let before = p.clone();
    let painted = open_object_list(&ctx, &mut canvas, &mut p, target);
    let cancel = find_text(&painted, "選択を取り消す").unwrap();
    click(
        &ctx,
        &mut canvas,
        &mut p,
        cancel,
        egui::PointerButton::Primary,
    );
    assert_eq!(p, before);

    let (ctx, mut canvas, mut p, target, object) = fixture();
    let painted = open_object_list(&ctx, &mut canvas, &mut p, target);
    let choice = find_text(&painted, &choice_label(object)).unwrap();
    click(
        &ctx,
        &mut canvas,
        &mut p,
        choice,
        egui::PointerButton::Primary,
    );
    let node = p.graph.node(target).unwrap();
    assert_eq!(node.kind, NodeKind::ParamPoint);
    let source = node.inputs["point"];
    assert_eq!(p.cad_scene.references().len(), 1);
    assert_eq!(p.cad_scene.references()[0].object, object);
    assert_eq!(p.cad_scene.references()[0].node, source);
    let evaluation = nodes::engine::Evaluator::default().evaluate(&p.graph, &|| false);
    assert_eq!(
        evaluation.outputs[&target],
        Ok(nodes::model::Tree::single(Value::Point([2., 3., 4.])))
    );
}

#[test]
fn deleted_object_during_press_cannot_select_the_replacement_row() {
    let (ctx, mut canvas, mut p, target, first) = fixture();
    let second = p
        .cad_insert(
            &Value::Point([9., 8., 7.]),
            CadMetadata {
                name: "test point".into(),
                ..Default::default()
            },
            &|| false,
        )
        .unwrap();
    let painted = open_object_list(&ctx, &mut canvas, &mut p, target);
    let choice = find_text(&painted, &choice_label(first)).unwrap();
    frame(
        &ctx,
        &mut canvas,
        &mut p,
        vec![egui::Event::PointerMoved(choice)],
    );
    let pointer = |pressed| egui::Event::PointerButton {
        pos: choice,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&ctx, &mut canvas, &mut p, vec![pointer(true)]);
    assert!(p.cad_scene.references().is_empty());

    p.cad_remove(first).unwrap();
    let before = p.clone();
    let shifted = frame(&ctx, &mut canvas, &mut p, vec![]);
    assert!(find_text(&shifted, &choice_label(first)).is_none());
    let replacement = find_text(&shifted, &choice_label(second)).expect("replacement row");
    assert!((replacement.y - choice.y).abs() < 3.);
    frame(&ctx, &mut canvas, &mut p, vec![pointer(false)]);
    assert_eq!(p, before);
}

#[test]
fn replacing_document_dismisses_real_picker_even_if_node_and_object_ids_repeat() {
    let (ctx, mut canvas, mut p, target, object) = fixture();
    let painted = open_object_list(&ctx, &mut canvas, &mut p, target);
    let stale = find_text(&painted, &choice_label(object)).unwrap();
    let (_, _, replacement, new_target, new_object) = fixture();
    assert_eq!(new_target, target);
    assert_eq!(new_object, object);
    p = replacement;
    p.name = "replacement document".into();
    canvas.restore_graph(&p.graph);
    let before = p.clone();
    let restored = frame(&ctx, &mut canvas, &mut p, vec![]);
    assert!(find_text(&restored, "選択を取り消す").is_none());
    click(
        &ctx,
        &mut canvas,
        &mut p,
        stale,
        egui::PointerButton::Primary,
    );
    assert_eq!(p, before);
}
