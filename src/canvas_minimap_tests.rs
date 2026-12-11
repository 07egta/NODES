use super::*;

fn close(actual: Pos2, expected: Pos2, tolerance: f32) {
    assert!(
        (actual - expected).length() <= tolerance,
        "actual {actual:?}, expected {expected:?}"
    );
}

fn drawing(graph: &Graph, inner: Rect) -> MinimapDrawing {
    MinimapDrawing::new(
        &graph.nodes,
        &BTreeSet::new(),
        inner,
        true,
        1.,
        TessellationOptions::default(),
    )
    .unwrap()
}

#[test]
fn minimap_negative_coordinates_and_aspect_ratio_round_trip() {
    let mut graph = Graph::default();
    graph.add(NodeKind::Reroute, [-500., -200.]).unwrap();
    graph.add(NodeKind::Reroute, [100., 300.]).unwrap();
    // Reroute cards are 34 x 26; the full graph is 634 x 526.
    let expected_center = egui::pos2(-183., 63.);
    for size in [egui::vec2(140., 80.), egui::vec2(80., 140.)] {
        let inner = Rect::from_min_size(egui::pos2(18., 24.), size);
        let map = drawing(&graph, inner);
        let scale = ((size.x - 4.) / 634.).min((size.y - 4.) / 526.);
        assert!((map.scale - scale).abs() < 1e-6);
        close(map.project(expected_center), inner.center(), 1e-4);
        for point in [egui::pos2(-500., -200.), egui::pos2(134., 326.)] {
            let expected = inner.center() + (point - expected_center) * scale;
            close(map.project(point), expected, 1e-4);
            assert!(inner.contains(map.project(point)));
            close(map.unproject(expected), point, 1e-3);
        }
        for canvas_size in [egui::vec2(1_200., 300.), egui::vec2(360., 900.)] {
            let canvas = Rect::from_min_size(egui::pos2(91., 47.), canvas_size);
            let zoom = 1.25;
            let target = egui::pos2(-120., 45.);
            let pan = map.pan_for(map.project(target), Vec2::ZERO, canvas, zoom);
            let expected_pan = (canvas_size / 2. - target.to_vec2() * zoom).to_pos2();
            close(pan.into(), expected_pan, 1e-3);
            let view = map.viewport(canvas, pan, zoom);
            close(view.center(), map.project(target), 1e-4);
            assert!((view.width() - canvas_size.x / zoom * scale).abs() < 1e-3);
            assert!((view.height() - canvas_size.y / zoom * scale).abs() < 1e-3);
        }
    }
}

#[test]
fn minimap_large_graph_keeps_both_extremes_and_rejects_empty() {
    let mut graph = Graph::default();
    let inner = Rect::from_min_size(egui::pos2(200., 50.), egui::vec2(138., 80.));
    assert!(
        MinimapDrawing::new(
            &graph.nodes,
            &BTreeSet::new(),
            inner,
            true,
            1.,
            TessellationOptions::default(),
        )
        .is_none()
    );
    for i in 0..2_048 {
        graph
            .add(
                NodeKind::Reroute,
                [-500_000. + i as f32 * 400., -900. + i as f32],
            )
            .unwrap();
    }
    let map = drawing(&graph, inner);
    assert_eq!(map.nodes.len(), 2_048);
    assert_eq!(map.bounds.min, egui::pos2(-500_000., -900.));
    assert_eq!(map.bounds.max, egui::pos2(318_834., 1_173.));
    assert!(inner.contains(map.project(map.bounds.min)));
    assert!(inner.contains(map.project(map.bounds.max)));
    assert!(matches!(map.shape, Shape::Mesh(_)));
    let canvas = Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 550.));
    let view = map.viewport(canvas, [9e6, 9e6], 1.);
    assert!(!view.intersects(inner));
    let (marker, inside) = map.position_marker(view.center());
    assert!(!inside);
    assert_eq!(marker, inner.min + egui::vec2(4., 4.));
    assert_eq!(map.position_marker(inner.center()), (inner.center(), true));
}

#[test]
fn minimap_drag_grab_offset_and_edge_clamp() {
    let mut graph = Graph::default();
    graph.add(NodeKind::Reroute, [-2_000., -1_000.]).unwrap();
    graph.add(NodeKind::Reroute, [2_000., 1_000.]).unwrap();
    let map = drawing(
        &graph,
        Rect::from_min_size(egui::pos2(600., 300.), egui::vec2(138., 80.)),
    );
    let canvas = Rect::from_min_size(egui::pos2(40., 60.), egui::vec2(900., 550.));
    let zoom = 0.8;
    let pan = [450., 275.];
    let view = map.viewport(canvas, pan, zoom);
    let origin = view.center() + egui::vec2(3., -2.);
    let offset = map.drag_offset(origin, canvas, pan, zoom);
    close(
        map.pan_for(origin, offset, canvas, zoom).into(),
        pan.into(),
        1e-3,
    );
    let delta = egui::vec2(10., 5.);
    let expected = Pos2::from(pan) - delta / map.scale * zoom;
    close(
        map.pan_for(origin + delta, offset, canvas, zoom).into(),
        expected,
        1e-3,
    );
    let outside = map.inner.max + egui::vec2(200., 300.);
    assert_eq!(
        map.pan_for(outside, offset, canvas, zoom),
        map.pan_for(map.inner.max, offset, canvas, zoom)
    );
    assert_eq!(
        map.drag_offset(map.inner.min, canvas, pan, zoom),
        Vec2::ZERO
    );
}

fn button(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn minimap_headless_click_drag_release_and_empty_graph() {
    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas::default();
    let mut graph = Graph::default();
    for i in 0..10 {
        graph
            .add(
                NodeKind::Reroute,
                [-2_000. + i as f32 * 450., -900. + i as f32 * 200.],
            )
            .unwrap();
    }
    let mut project = Project::new("minimap fixture", graph);
    project.pan = [0., 0.];
    project.zoom = 1.;
    let positions: Vec<_> = project.graph.nodes.iter().map(|n| n.position).collect();
    let frame = |canvas: &mut GraphCanvas, project: &mut Project, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 700.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    canvas.show(ui, project, None, false);
                });
            },
        );
    };
    frame(&mut canvas, &mut project, vec![]);
    let rect = canvas.last_rect.unwrap();
    let map = canvas.minimap.as_ref().unwrap();
    let click = map.inner.center();
    let scale = map.scale;
    // Graph extents are [-2000, 2084] x [-900, 926].
    let expected_center = egui::pos2(42., 13.);
    let expected_pan = (rect.size() / 2. - expected_center.to_vec2()).to_pos2();
    frame(
        &mut canvas,
        &mut project,
        vec![egui::Event::PointerMoved(click)],
    );
    frame(&mut canvas, &mut project, vec![button(click, true)]);
    frame(&mut canvas, &mut project, vec![button(click, false)]);
    close(project.pan.into(), expected_pan, 1e-3);

    let origin = click + egui::vec2(3., 0.);
    let delta = egui::vec2(12., 5.);
    let moved = origin + delta;
    frame(
        &mut canvas,
        &mut project,
        vec![egui::Event::PointerMoved(origin)],
    );
    frame(&mut canvas, &mut project, vec![button(origin, true)]);
    frame(
        &mut canvas,
        &mut project,
        vec![egui::Event::PointerMoved(moved)],
    );
    close(project.pan.into(), expected_pan - delta / scale, 1e-2);
    let before_release = project.pan;
    frame(
        &mut canvas,
        &mut project,
        vec![
            button(moved, false),
            egui::Event::PointerMoved(rect.center()),
        ],
    );
    close(project.pan.into(), before_release.into(), 1e-2);
    assert!(canvas.minimap_drag_offset.is_none());
    assert_eq!(project.zoom, 1.);
    assert!(canvas.selected.is_empty());
    assert!(project.graph.nodes.iter().map(|n| n.position).eq(positions));

    project.graph.nodes.clear();
    frame(&mut canvas, &mut project, vec![]);
    assert!(canvas.minimap.is_none());
    assert!(canvas.minimap_drag_offset.is_none());
    close(project.pan.into(), before_release.into(), 1e-2);
}
