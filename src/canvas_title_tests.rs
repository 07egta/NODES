use super::*;

fn render(
    ctx: &egui::Context,
    canvas: &mut GraphCanvas,
    project: &mut Project,
    time: f64,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            time: Some(time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000., 700.))),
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

#[test]
fn title_uses_font_width_and_reserves_controls_at_each_zoom() {
    for (name, expected_elided) in [
        ("点の作成", false),
        ("Construct Point", false),
        ("iiiiiiiiiiiiiiiiiiiiiiii", false),
        ("非常に長い日本語ノード名を省略表示するための確認用タイトル", true),
        ("ExtremelyLongUnbrokenEnglishNodeNameForWidthRegression", true),
        ("短い\n名前", false),
    ] {
        for zoom in [0.5, 1., 1.5] {
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Dark);
            let mut graph = Graph::default();
            let id = graph.add(NodeKind::Point, [50., 50.]).unwrap();
            graph.node_mut(id).unwrap().name = name.into();
            let mut project = Project::new("node title fixture", graph);
            project.pan = [0., 0.];
            project.zoom = zoom;
            let mut canvas = GraphCanvas::default();
            let mut previous_clip = None;
            for (selected, time) in [(false, 0.), (true, 0.2)] {
                if selected {
                    canvas.select_only(id);
                }
                let output = render(&ctx, &mut canvas, &mut project, time, vec![]);
                let node = project.graph.node(id).unwrap();
                assert_eq!(node.name, name);
                let pos = to_screen(
                    node.position,
                    canvas.last_rect.unwrap(),
                    project.pan,
                    zoom,
                );
                let display = name.replace(['\r', '\n'], " ");
                let (clip, galley) = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        Shape::Text(text) if text.galley.text() == display => {
                            Some((shape.clip_rect, &text.galley))
                        }
                        _ => None,
                    })
                    .expect("the normal card paints its title");
                assert_eq!(galley.elided, expected_elided, "{name} at {zoom}");
                assert_eq!(galley.rows.len(), 1);
                // Independent oracle: category dot right edge is 23.4, help
                // hit target begins at 171, preview begins at 193.
                assert!(clip.left() >= pos.x + 24. * zoom);
                assert!(clip.right() <= pos.x + 171. * zoom);
                assert!(clip.top() >= pos.y);
                assert!(clip.bottom() <= pos.y + 41. * zoom);
                assert!(galley.size().x <= clip.width() + 1.);
                if let Some(previous) = previous_clip {
                    assert_eq!(clip, previous);
                }
                previous_clip = Some(clip);
                assert_eq!(node_size(node).x, 218.);
                assert_eq!(
                    input_pos(node, 0, canvas.last_rect.unwrap(), project.pan, zoom).x,
                    pos.x
                );
                assert!(
                    (output_pos(node, canvas.last_rect.unwrap(), project.pan, zoom).x
                        - (pos.x + 218. * zoom))
                        .abs()
                        < 0.001
                );
            }
        }
    }
}

#[test]
fn hovering_an_elided_header_paints_the_complete_unelided_name() {
    fn has_full_name(shape: &Shape, name: &str) -> bool {
        match shape {
            Shape::Text(text) => text.galley.text() == name && !text.galley.elided,
            Shape::Vec(shapes) => shapes.iter().any(|s| has_full_name(s, name)),
            _ => false,
        }
    }

    let ctx = egui::Context::default();
    theme::configure(&ctx, theme::Mode::Dark);
    ctx.style_mut(|s| s.interaction.tooltip_delay = 0.);
    let mut graph = Graph::default();
    let name = "非常に長い日本語ノード名と Extremely Long English Title の末尾";
    let id = graph.add(NodeKind::Point, [70., 70.]).unwrap();
    graph.node_mut(id).unwrap().name = name.into();
    let mut project = Project::new("title hover fixture", graph);
    project.pan = [0., 0.];
    project.zoom = 1.;
    let mut canvas = GraphCanvas::default();
    let first = render(&ctx, &mut canvas, &mut project, 0., vec![]);
    assert!(!first.shapes.iter().any(|s| has_full_name(&s.shape, name)));
    let pointer = to_screen(
        project.graph.node(id).unwrap().position,
        canvas.last_rect.unwrap(),
        project.pan,
        project.zoom,
    ) + egui::vec2(70., 19.);
    let _ = render(
        &ctx,
        &mut canvas,
        &mut project,
        0.2,
        vec![egui::Event::PointerMoved(pointer)],
    );
    let _ = render(&ctx, &mut canvas, &mut project, 0.4, vec![]);
    let hovered = render(&ctx, &mut canvas, &mut project, 0.6, vec![]);
    assert!(hovered.shapes.iter().any(|s| has_full_name(&s.shape, name)));
    assert_eq!(project.graph.node(id).unwrap().name, name);
}
