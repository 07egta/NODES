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
