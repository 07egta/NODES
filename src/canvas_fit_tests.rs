use super::*;

fn rect(width: f32, height: f32) -> Rect {
    Rect::from_min_size(egui::pos2(73., 41.), egui::vec2(width, height))
}

fn transform(project: &Project) -> ([f32; 2], f32) {
    (project.pan, project.zoom)
}

fn card(project: &Project, viewport: Rect, node: &Node) -> Rect {
    Rect::from_min_size(
        to_screen(node.position, viewport, project.pan, project.zoom),
        node_size(node) * project.zoom,
    )
}

fn assert_visible(project: &Project, viewport: Rect, selected: Option<&BTreeSet<NodeId>>) {
    let mut bounds = Rect::NOTHING;
    for node in &project.graph.nodes {
        if selected.is_some_and(|ids| !ids.contains(&node.id)) {
            continue;
        }
        let screen = card(project, viewport, node);
        assert!(
            viewport.contains_rect(screen),
            "{screen:?} not in {viewport:?}"
        );
        bounds = bounds.union(screen);
    }
    assert!(bounds.is_positive());
    assert!(bounds.center().distance(viewport.center()) < 0.1);
}

fn frame(canvas: &mut GraphCanvas, project: &mut Project, ctx: &egui::Context) {
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(rect(800., 550.)),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                canvas.show(ui, project, None, false);
            });
        },
    );
}

#[test]
fn empty_selection_is_noop_and_empty_all_resets() {
    let mut project = Project::new("empty", Graph::default());
    project.pan = [-321., 456.];
    project.zoom = 0.75;
    let before = transform(&project);
    let mut canvas = GraphCanvas::default();
    let viewport = rect(640., 480.);
    canvas.request_fit_selection();
    assert!(canvas.apply_fit_request(&mut project, viewport));
    assert_eq!(transform(&project), before);
    canvas.selected.insert(99);
    canvas.request_fit_selection();
    assert!(canvas.apply_fit_request(&mut project, viewport));
    assert_eq!(transform(&project), before);
    canvas.request_fit_all();
    assert!(canvas.apply_fit_request(&mut project, viewport));
    assert_eq!(transform(&project), ([40., 60.], 1.));
    assert!(!canvas.apply_fit_request(&mut project, viewport));
}

#[test]
fn actual_canvas_frame_fits_all_then_selection_without_editing_graph() {
    let mut graph = Graph::default();
    let first = graph
        .add(NodeKind::Number, [-900_000., -500_000.])
        .unwrap();
    let other = graph
        .add(NodeKind::Reroute, [800_000., 700_000.])
        .unwrap();
    let mut project = Project::new("far cards", graph.clone());
    let mut canvas = GraphCanvas::default();
    canvas.select_only(first);
    let ctx = egui::Context::default();
    canvas.request_fit_all();
    frame(&mut canvas, &mut project, &ctx);
    let viewport = canvas.last_rect.unwrap();
    assert_visible(&project, viewport, None);
    assert!(project.zoom < 0.1);
    assert!(!canvas.fit_requested);
    assert!(!canvas.fit_selection_requested);
    assert_eq!(canvas.selected, BTreeSet::from([first]));

    canvas.request_fit_selection();
    frame(&mut canvas, &mut project, &ctx);
    let viewport = canvas.last_rect.unwrap();
    assert_visible(&project, viewport, Some(&canvas.selected));
    assert!(!viewport.intersects(card(
        &project,
        viewport,
        project.graph.node(other).unwrap()
    )));
    assert!(project.zoom > 1.);
    assert_eq!(project.graph, graph);
    assert_eq!(canvas.selected, BTreeSet::from([first]));
    let before = transform(&project);
    canvas.select_only(999);
    canvas.request_fit_selection();
    frame(&mut canvas, &mut project, &ctx);
    assert_eq!(transform(&project), before);
}

#[test]
fn collapsed_canvas_defers_latest_request_and_restore_cancels_it() {
    let mut graph = Graph::default();
    let first = graph.add(NodeKind::Number, [-5000., 0.]).unwrap();
    graph.add(NodeKind::Number, [5000., 0.]).unwrap();
    let mut project = Project::new("collapsed", graph);
    let mut canvas = GraphCanvas::default();
    canvas.select_only(first);
    let before = transform(&project);
    canvas.request_fit_selection();
    canvas.request_fit_all();
    assert!(canvas.apply_fit_request(&mut project, rect(0., 500.)));
    assert_eq!(transform(&project), before);
    assert!(canvas.fit_requested);
    assert!(!canvas.fit_selection_requested);
    let viewport = rect(600., 400.);
    assert!(canvas.apply_fit_request(&mut project, viewport));
    assert_visible(&project, viewport, None);

    canvas.request_fit_all();
    canvas.request_fit_selection();
    assert!(canvas.apply_fit_request(&mut project, viewport));
    assert_visible(&project, viewport, Some(&canvas.selected));
    canvas.request_fit_all();
    canvas.restore_graph(&project.graph);
    assert!(!canvas.apply_fit_request(&mut project, viewport));
}

#[test]
fn ten_thousand_cards_fit_at_wide_and_narrow_sizes_and_save() {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let template = graph.nodes[0].clone();
    graph.nodes = (0..10_000)
        .map(|index| {
            let mut node = template.clone();
            node.id = index as NodeId;
            node.position = [
                -990_000. + (index % 100) as f32 * 20_000.,
                -990_000. + (index / 100) as f32 * 20_000.,
            ];
            node
        })
        .collect();
    graph.next_id = 10_000;
    let mut project = Project::new("dense", graph.clone());
    let mut canvas = GraphCanvas::default();
    for (width, height) in [(1280., 720.), (130., 70.), (4., 4.)] {
        let viewport = rect(width, height);
        canvas.request_fit_all();
        assert!(canvas.apply_fit_request(&mut project, viewport));
        assert_visible(&project, viewport, None);
        assert!(project.validate().is_ok());
    }
    canvas.selected = BTreeSet::from([0, 9999, 50_000]);
    let viewport = rect(640., 360.);
    canvas.request_fit_selection();
    assert!(canvas.apply_fit_request(&mut project, viewport));
    assert_visible(&project, viewport, Some(&canvas.selected));
    assert_eq!(project.graph, graph);
    let bytes = nodes::persistence::encode_normal_copy(&project).unwrap();
    let decoded = nodes::persistence::decode_project(&bytes).unwrap();
    assert_eq!(transform(&decoded), transform(&project));
    assert_eq!(decoded.graph, project.graph);

    let before_zoom = project.zoom;
    zoom_about(&mut project, viewport, viewport.center(), 100.);
    assert!(project.zoom > before_zoom && project.zoom < 0.1);
    assert!(project.validate().is_ok());
}

#[test]
fn persistence_rejects_invalid_scales_but_accepts_fit_floor() {
    let mut project = Project::new("scale validation", Graph::default());
    for zoom in [0., -1., MIN_CANVAS_ZOOM / 2., f32::NAN, f32::INFINITY] {
        project.zoom = zoom;
        assert!(project.validate().is_err());
    }
    project.zoom = MIN_CANVAS_ZOOM;
    assert!(project.validate().is_ok());
}
