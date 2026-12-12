//! Independent output-anchor coordinate witnesses. The ordinary canvas still
//! has one output per card; declared multi-row layouts below are geometry-only
//! fixtures, not a second graph, evaluator or native multi-output editor.
use super::*;
use nodes::multi_port::declared_outputs;

fn near(actual: Pos2, expected: Pos2) {
    assert!(
        actual.distance(expected) < 0.001,
        "actual {actual:?}, expected {expected:?}"
    );
}

#[test]
fn declared_multi_output_rows_follow_resized_card_and_camera() {
    let point_rows = [(0, 141.), (1, 169.), (2, 197.), (3, 225.)];
    let dispatch_rows = [(0, 113.), (1, 141.), (2, 169.)];
    for (kind, rows, base_height) in [
        (NodeKind::Point, point_rows.as_slice(), 238.),
        (NodeKind::SetDispatch, dispatch_rows.as_slice(), 182.),
    ] {
        let ports = declared_outputs(kind);
        assert_eq!(ports.len(), rows.len());
        // Independent world-space oracle: explicit offsets, varying the card
        // width/height, world translation, viewport origin, pan and zoom.
        for (world, pan, origin, zoom, dw, dh) in [
            ([80., 50.], [13., -9.], [31., 17.], 0.5, 0., 0.),
            ([-36., 72.], [110., -15.], [62., 29.], 1., 42., 28.),
            ([108., -24.], [-17., 100.], [14., 38.], 1.25, 20., 14.),
            ([36., 81.], [-90., -70.], [7., 11.], 2., 80., 56.),
        ] {
            let viewport = Rect::from_min_size(origin.into(), egui::vec2(1000., 700.));
            let card = Rect::from_min_size(
                to_screen(world, viewport, pan, zoom),
                egui::vec2(218. + dw, base_height + dh) * zoom,
            );
            let mut previous: Option<Pos2> = None;
            for (index, (port, &(id, y))) in ports.iter().zip(rows).enumerate() {
                assert_eq!(port.id, id);
                let actual = output_row_anchor(card, zoom, rows.len() - index - 1);
                near(
                    actual,
                    egui::pos2(
                        origin[0] + pan[0] + (world[0] + 218. + dw) * zoom,
                        origin[1] + pan[1] + (world[1] + y + dh) * zoom,
                    ),
                );
                assert_eq!(actual.x, card.right());
                if let Some(previous) = previous {
                    assert!((actual.y - previous.y - 28. * zoom).abs() < 0.001);
                }
                previous = Some(actual);
            }
        }
    }
}

#[test]
fn output_anchor_uses_the_painted_edge_even_at_large_world_coordinates() {
    let mut graph = Graph::default();
    let viewport = Rect::from_min_size(egui::pos2(17., 23.), egui::vec2(900., 700.));
    let pan = [-1_230_000., 1_230_000.];
    let zoom = 1.23;
    for kind in [NodeKind::Number, NodeKind::Add, NodeKind::Reroute] {
        let id = graph.add(kind, [999_800., -999_700.]).unwrap();
        let node = graph.node(id).unwrap();
        let (width, height) = if kind == NodeKind::Reroute {
            (34., 26.)
        } else {
            (218., 70. + 28. * kind.spec().inputs.len() as f32)
        };
        let card = Rect::from_min_size(egui::pos2(-229., 392.), egui::vec2(width, height) * zoom);
        let expected_y = if kind == NodeKind::Reroute {
            card.center().y
        } else {
            card.bottom() - 13. * zoom
        };
        let actual = output_pos(node, viewport, pan, zoom);
        // Exact equality with the rendered rectangle, not merely proximity.
        assert_eq!(actual, egui::pos2(card.right(), expected_y));
    }
}

fn frame(
    ctx: &egui::Context,
    canvas: &mut GraphCanvas,
    project: &mut Project,
    screen: Vec2,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)),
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

fn collect_curves(shape: &Shape, curves: &mut Vec<[Pos2; 4]>) {
    match shape {
        Shape::CubicBezier(curve) => curves.push(curve.points),
        Shape::Vec(shapes) => {
            for shape in shapes {
                collect_curves(shape, curves);
            }
        }
        _ => {}
    }
}

fn has_circle(shape: &Shape, center: Pos2, radius: f32) -> bool {
    match shape {
        Shape::Circle(circle) => {
            circle.center.distance(center) < 0.001 && (circle.radius - radius).abs() < 0.001
        }
        Shape::Vec(shapes) => shapes.iter().any(|shape| has_circle(shape, center, radius)),
        _ => false,
    }
}

fn assert_wire_and_marker(output: &egui::FullOutput, start: Pos2, end: Pos2, zoom: f32) {
    let mut curves = Vec::new();
    for clipped in &output.shapes {
        collect_curves(&clipped.shape, &mut curves);
    }
    let matching: Vec<_> = curves
        .iter()
        .filter(|curve| curve[3].distance(end) < 0.001)
        .collect();
    assert_eq!(matching.len(), 1, "expected exactly one curve to {end:?}");
    near(matching[0][0], start);
    assert!(
        output
            .shapes
            .iter()
            .any(|clipped| has_circle(&clipped.shape, start, 6. * zoom)),
        "no visible numeric output marker at {start:?}"
    );
}

fn oracle(rect: Rect, world: [f32; 2], pan: [f32; 2], zoom: f32, offset: [f32; 2]) -> Pos2 {
    egui::pos2(
        rect.left() + pan[0] + (world[0] + offset[0]) * zoom,
        rect.top() + pan[1] + (world[1] + offset[1]) * zoom,
    )
}

#[test]
fn actual_xyz_adapter_wires_follow_markers_after_move_zoom_and_pan() {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [-230., 260.]).unwrap();
    let xyz = insert_point_coordinates(&mut graph, point).unwrap();
    let targets = xyz.map(|id| {
        let target = graph.add(NodeKind::Add, [420., 40.]).unwrap();
        graph.connect(id, target, "a").unwrap();
        target
    });
    // A second wire from X must share its start, not the neighbouring Y row.
    graph.connect(xyz[0], targets[0], "b").unwrap();
    let mut project = Project::new("xyz anchor fixture", graph);
    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas::default();
    for (zoom, pan, dx, dy, screen) in [
        (1., [0., 0.], 0., 0., egui::vec2(1280., 860.)),
        (0.75, [90., 25.], 38., -12., egui::vec2(1040., 720.)),
        (1.25, [-35., 30.], -16., 24., egui::vec2(1320., 920.)),
    ] {
        project.zoom = zoom;
        project.pan = pan;
        for (axis, (&source, &target)) in xyz.iter().zip(&targets).enumerate() {
            let y = 60. + 170. * axis as f32;
            project.graph.node_mut(source).unwrap().position = [90. + dx, y + dy];
            project.graph.node_mut(target).unwrap().position = [470., y + 12.];
        }
        let painted = frame(&ctx, &mut canvas, &mut project, screen, vec![]);
        let rect = canvas.last_rect.unwrap();
        for (&source, &target) in xyz.iter().zip(&targets) {
            let node = project.graph.node(source).unwrap();
            let end_node = project.graph.node(target).unwrap();
            let start = oracle(
                rect,
                node.position,
                pan,
                zoom,
                [218., 57. + 28. * node.kind.spec().inputs.len() as f32],
            );
            let end = oracle(rect, end_node.position, pan, zoom, [0., 57.]);
            assert_wire_and_marker(&painted, start, end, zoom);
            if source == xyz[0] {
                let b = oracle(rect, end_node.position, pan, zoom, [0., 85.]);
                assert_wire_and_marker(&painted, start, b, zoom);
            }
        }
    }
}

#[test]
fn pending_wire_uses_the_visible_marker_during_a_real_header_drag() {
    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas::default();
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [100., 100.]).unwrap();
    let mut project = Project::new("pending output anchor", graph);
    project.zoom = 1.;
    project.pan = [0., 0.];
    let screen = egui::vec2(900., 600.);
    frame(&ctx, &mut canvas, &mut project, screen, vec![]);
    // Simulate the ordinary click-to-connect state, then drive the actual
    // header with raw egui pointer events. No graph contract is changed.
    canvas.connecting = Some(source);
    let rect = canvas.last_rect.unwrap();
    let header = rect.min + egui::vec2(160., 120.);
    frame(
        &ctx,
        &mut canvas,
        &mut project,
        screen,
        vec![egui::Event::PointerMoved(header)],
    );
    frame(
        &ctx,
        &mut canvas,
        &mut project,
        screen,
        vec![egui::Event::PointerButton {
            pos: header,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    let mut moved = false;
    for dx in [18., 36., 54.] {
        let before = project.graph.node(source).unwrap().position;
        let at = header + egui::vec2(dx, 8.);
        let painted = frame(
            &ctx,
            &mut canvas,
            &mut project,
            screen,
            vec![egui::Event::PointerMoved(at)],
        );
        let node = project.graph.node(source).unwrap();
        assert_eq!(canvas.connecting, Some(source));
        let offset = [218., 57. + 28. * node.kind.spec().inputs.len() as f32];
        let rect = canvas.last_rect.unwrap();
        // The card may be painted before or after this frame's drag step;
        // either way the wire must start at the marker that was painted.
        let candidates = [before, node.position]
            .map(|world| oracle(rect, world, project.pan, project.zoom, offset));
        let expected = candidates
            .into_iter()
            .find(|&anchor| {
                painted
                    .shapes
                    .iter()
                    .any(|clipped| has_circle(&clipped.shape, anchor, 6. * project.zoom))
            })
            .unwrap_or_else(|| panic!("no output marker at either {candidates:?}"));
        assert_wire_and_marker(&painted, expected, at, project.zoom);
        moved |= node.position != before;
    }
    assert!(moved, "fixture must exercise a real node position mutation");
}
