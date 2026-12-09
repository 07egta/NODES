//! Full-canvas framing contract, independent of the framing implementation.
use super::*;

const EPSILON: f32 = 0.1;

fn fixture_viewport() -> Rect {
    Rect::from_min_size(egui::pos2(73., 41.), egui::vec2(640., 480.))
}

fn mixed_cards(dot: [f32; 2], large: [f32; 2]) -> Graph {
    let mut graph = Graph::default();
    graph.add(NodeKind::Reroute, dot).unwrap();
    graph.add(NodeKind::Box, large).unwrap();
    // These are actual rendered card sizes on the audited main, not
    // fabricated geometry bounds or two identical node origins.
    assert_eq!(node_size(&graph.nodes[0]), egui::vec2(34., 26.));
    assert_eq!(node_size(&graph.nodes[1]), egui::vec2(218., 154.));
    graph
}

fn assert_close(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < EPSILON,
        "expected {expected}, got {actual}"
    );
}

fn assert_padded_cards(project: &Project, viewport: Rect) -> [f32; 2] {
    let mut bounds = Rect::NOTHING;
    for node in &project.graph.nodes {
        let card = Rect::from_min_size(
            to_screen(node.position, viewport, project.pan, project.zoom),
            node_size(node) * project.zoom,
        );
        assert!(
            viewport.expand(EPSILON).contains_rect(card),
            "node {} card {card:?} is outside {viewport:?}",
            node.id
        );
        bounds = bounds.union(card);
    }
    assert!(bounds.is_positive());
    let left = bounds.min.x - viewport.min.x;
    let right = viewport.max.x - bounds.max.x;
    let top = bounds.min.y - viewport.min.y;
    let bottom = viewport.max.y - bounds.max.y;
    assert_close(left, right);
    assert_close(top, bottom);
    assert!(left >= 24. - EPSILON, "horizontal margin: {left}");
    assert!(top >= 32. - EPSILON, "vertical margin: {top}");
    [left, top]
}

#[test]
fn mixed_negative_cards_have_numeric_margins_on_both_limiting_axes() {
    // Independent oracle: bounds 618x194 or 318x724, usable area
    // 592x416. The non-limiting axis has more than the minimum margin.
    struct Case {
        dot: [f32; 2],
        large: [f32; 2],
        zoom: f32,
        margins: [f32; 2],
    }
    for case in [
        Case {
            dot: [-500., -240.],
            large: [-100., -200.],
            zoom: 592. / 618.,
            margins: [24., 147.081],
        },
        Case {
            dot: [-500., -600.],
            large: [-400., -30.],
            zoom: 416. / 724.,
            margins: [228.641, 32.],
        },
    ] {
        let graph = mixed_cards(case.dot, case.large);
        let selection = BTreeSet::from([graph.nodes[0].id]);
        let canvas = GraphCanvas {
            selected: selection.clone(),
            ..Default::default()
        };
        let mut project = Project::new("mixed negative cards", graph.clone());
        project.pan = [999., -888.];
        project.zoom = 0.75;
        let viewport = fixture_viewport();
        canvas.fit(&mut project, viewport);
        let margins = assert_padded_cards(&project, viewport);
        assert!((project.zoom - case.zoom).abs() < 1e-6);
        assert_close(margins[0], case.margins[0]);
        assert_close(margins[1], case.margins[1]);

        let first = (project.pan, project.zoom);
        canvas.fit(&mut project, viewport);
        assert_eq!((project.pan, project.zoom), first);
        assert_eq!(project.graph, graph);
        assert_eq!(canvas.selected, selection);
    }
}

fn request_all_in_frame(
    canvas: &mut GraphCanvas,
    project: &mut Project,
    ctx: &egui::Context,
) -> Rect {
    canvas.fit_requested = true;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(fixture_viewport()),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                canvas.show(ui, project, None, false);
            });
        },
    );
    assert!(!canvas.fit_requested);
    canvas.last_rect.unwrap()
}

#[test]
fn full_fit_request_resets_empty_canvas_after_previous_nonempty_fit() {
    let graph = mixed_cards([-500., -240.], [-100., -200.]);
    let mut project = Project::new("empty after fit", graph.clone());
    let mut canvas = GraphCanvas::default();
    let ctx = egui::Context::default();
    let viewport = request_all_in_frame(&mut canvas, &mut project, &ctx);
    assert_padded_cards(&project, viewport);
    assert_eq!(project.graph, graph);

    project.graph = Graph::default();
    request_all_in_frame(&mut canvas, &mut project, &ctx);
    assert_eq!((project.pan, project.zoom), ([40., 60.], 1.));
    request_all_in_frame(&mut canvas, &mut project, &ctx);
    assert_eq!((project.pan, project.zoom), ([40., 60.], 1.));
    assert!(project.graph.nodes.is_empty());
    assert!(canvas.selected.is_empty());
}

#[test]
#[ignore = "known main regression: enable after one existing framing fix is integrated"]
fn distant_mixed_cards_must_have_full_padding() {
    let graph = mixed_cards([-900_000., -800_000.], [900_000., 800_000.]);
    let mut project = Project::new("distant mixed cards", graph.clone());
    let viewport = fixture_viewport();
    GraphCanvas::default().fit(&mut project, viewport);

    // Full bounds are 1,800,218 x 1,600,154 world points. The height
    // determines the fit: 416 / 1,600,154, not the old 10% floor.
    let margins = assert_padded_cards(&project, viewport);
    assert!((project.zoom - 416. / 1_600_154.).abs() < 1e-7);
    assert_close(margins[0], 85.994);
    assert_close(margins[1], 32.);
    assert_eq!(project.graph, graph);
}
