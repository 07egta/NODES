//! Independent geometry and interaction fixtures for the legacy canvas.
use super::*;

const ZOOMS: [f32; 6] = [0.1, 0.25, 0.5, 1., 1.75, 2.5];

fn visit_shapes(shape: &Shape, visit: &mut impl FnMut(&Shape)) {
    match shape {
        Shape::Vec(shapes) => {
            for child in shapes {
                visit_shapes(child, visit);
            }
        }
        _ => visit(shape),
    }
}

fn controls(output: &egui::FullOutput) -> Vec<[Pos2; 4]> {
    let mut curves = Vec::new();
    for clipped in &output.shapes {
        visit_shapes(&clipped.shape, &mut |shape| {
            if let Shape::CubicBezier(curve) = shape {
                curves.push(curve.points);
            }
        });
    }
    curves
}

// De Casteljau evaluation of the actual painter control points, not the
// production cubic sampler or segment projection.
fn reference_point([a, b, c, d]: [Pos2; 4], t: f32) -> Pos2 {
    let ab = a.lerp(b, t);
    let bc = b.lerp(c, t);
    let cd = c.lerp(d, t);
    ab.lerp(bc, t).lerp(bc.lerp(cd, t), t)
}

fn paint_wire(a: Pos2, b: Pos2, style: WireStyle, zoom: f32) -> egui::FullOutput {
    let ctx = egui::Context::default();
    ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(4200., 2400.))),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                wire(ui.painter(), a, b, Some(style), Color32::WHITE, false, zoom);
            });
        },
    )
}

#[test]
fn wire_hit_rendered_curve_matches_pointer_across_zoom() {
    let offsets = [
        Vec2::ZERO,
        egui::vec2(0., 6.),
        egui::vec2(0., 10.),
        egui::vec2(6., 0.),
        egui::vec2(10., 0.),
        egui::vec2(0., 30.),
    ];
    let mut checked = 0;
    for zoom in ZOOMS {
        for delta in [
            egui::vec2(500., 190.),
            egui::vec2(-180., 160.),
            egui::vec2(0., 250.),
            egui::vec2(4., 2.),
            Vec2::ZERO,
            egui::vec2(800., 500.),
        ] {
            let a = egui::pos2(800., 500.);
            let b = a + delta * zoom;
            let painted = paint_wire(a, b, WireStyle::Item, zoom);
            let curves = controls(&painted);
            assert_eq!(curves.len(), 1);
            let curve = curves[0];
            assert_eq!(curve[0], a);
            assert_eq!(curve[3], b);
            let bounds = wire_bounds(a, b);
            let dense: Vec<_> = (0..=4096)
                .map(|i| reference_point(curve, i as f32 / 4096.))
                .collect();
            for i in 0..=32 {
                let center = reference_point(curve, i as f32 / 32.);
                for offset in offsets {
                    let pointer = center + offset;
                    let expected = dense
                        .iter()
                        .map(|sample| sample.distance(pointer))
                        .fold(f32::INFINITY, f32::min);
                    let actual = wire_probe_distance(a, b, bounds, pointer);
                    // The existing logical centerline tolerance is 8 screen
                    // points; allow a one-point guard band for approximation.
                    if expected <= 7. {
                        let distance = actual.expect("visible curve must be hittable").sqrt();
                        assert!((distance - expected).abs() <= 1.);
                        checked += 1;
                    } else if expected >= 9. {
                        assert!(actual.is_none(), "off-curve hit at {pointer:?}");
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked > 6500);
}

#[test]
fn wire_hit_list_and_dashed_styles_share_the_logical_curve() {
    for zoom in ZOOMS {
        let a = egui::pos2(400., 300.);
        let b = a + egui::vec2(320., 90.) * zoom;
        let bounds = wire_bounds(a, b);
        let item = controls(&paint_wire(a, b, WireStyle::Item, zoom));
        let list = controls(&paint_wire(a, b, WireStyle::List, zoom));
        assert_eq!(item.len(), 1);
        assert_eq!(list, vec![item[0]; 2]);
        for style in [WireStyle::Tree, WireStyle::Empty] {
            let painted = paint_wire(a, b, style, zoom);
            let mut segments = 0;
            for clipped in &painted.shapes {
                visit_shapes(&clipped.shape, &mut |shape| {
                    if let Shape::LineSegment { points, .. } = shape {
                        let pointer = points[0].lerp(points[1], 0.5);
                        assert!(wire_probe_distance(a, b, bounds, pointer).is_some());
                        segments += 1;
                    }
                });
            }
            assert!(segments > 0, "expected visible dashes for {style:?}");
            // Dash gaps are part of the logical wire rather than dead zones.
            let center = reference_point(item[0], 0.5);
            assert!(wire_probe_distance(a, b, bounds, center).is_some());
        }
    }
}

fn candidate(a: Pos2, b: Pos2, pointer: Pos2, to: NodeId) -> WireProbe<'static> {
    WireProbe {
        from: to + 10,
        to,
        key: "a",
        distance: wire_probe_distance(a, b, wire_bounds(a, b), pointer).unwrap(),
        at_midpoint: Rect::from_center_size(a.lerp(b, 0.5), egui::vec2(18., 18.))
            .contains(pointer),
    }
}

fn nearest(candidates: [WireProbe<'static>; 2]) -> NodeId {
    let [first, second] = candidates;
    if second.is_closer_than(first) {
        second.to
    } else {
        first.to
    }
}

#[test]
fn wire_hit_nearby_and_crossing_ties_are_stable() {
    for zoom in ZOOMS {
        let a = egui::pos2(400., 300.);
        let b = a + egui::vec2(400., 0.) * zoom;
        let lower = egui::vec2(0., 6.);
        let middle = a.lerp(b, 0.5);
        for offset in [0., 2., 4., 6.] {
            let pointer = middle + egui::vec2(0., offset);
            let top = candidate(a, b, pointer, 8);
            let bottom = candidate(a + lower, b + lower, pointer, 2);
            let expected = if offset < 3. { 8 } else { 2 };
            assert_eq!(nearest([top, bottom]), expected);
            assert_eq!(nearest([bottom, top]), expected);
        }
        let up = egui::vec2(0., -40.) * zoom;
        let down = -up;
        let first = candidate(a + up, b + down, middle, 8);
        let second = candidate(a + down, b + up, middle, 2);
        assert_eq!(first.distance, 0.);
        assert_eq!(second.distance, 0.);
        assert_eq!(nearest([first, second]), 2);
        assert_eq!(nearest([second, first]), 2);
    }
}

#[test]
fn wire_hit_canvas_keeps_click_actions_at_midpoint() {
    for zoom in ZOOMS {
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas::default();
        let mut graph = Graph::default();
        let from = graph.add(NodeKind::Number, [30., 40.]).unwrap();
        let to = graph.add(NodeKind::Add, [1500., 160.]).unwrap();
        graph.connect(from, to, "a").unwrap();
        let mut project = Project::new("wire hit contract", graph);
        project.pan = [80., 100.];
        project.zoom = zoom;
        let frame = |canvas: &mut GraphCanvas, project: &mut Project, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(4200., 1800.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        canvas.show(ui, project, None, false);
                    });
                },
            )
        };
        let painted = frame(&mut canvas, &mut project, vec![]);
        let rect = canvas.last_rect.unwrap();
        let a = output_pos(project.graph.node(from).unwrap(), rect, project.pan, zoom);
        let b = input_pos(project.graph.node(to).unwrap(), 0, rect, project.pan, zoom);
        let curve = controls(&painted)
            .into_iter()
            .find(|curve| curve[0] == a && curve[3] == b)
            .expect("canvas must paint the connected wire");
        let quarter = reference_point(curve, 0.25);
        let middle = a.lerp(b, 0.5);
        assert!(quarter.distance(middle) > 14.);
        assert!(wire_probe_distance(a, b, wire_bounds(a, b), quarter).is_some());
        for pointer in [quarter, middle] {
            frame(
                &mut canvas,
                &mut project,
                vec![egui::Event::PointerMoved(pointer)],
            );
            for pressed in [true, false] {
                frame(
                    &mut canvas,
                    &mut project,
                    vec![egui::Event::PointerButton {
                        pos: pointer,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
            if pointer == quarter {
                assert_eq!(project.graph.nodes.len(), 2);
                assert_eq!(project.graph.node(to).unwrap().inputs["a"], from);
            } else {
                assert_eq!(project.graph.nodes.len(), 3);
                let reroute = project
                    .graph
                    .node(project.graph.node(to).unwrap().inputs["a"])
                    .unwrap();
                assert_eq!(reroute.kind, NodeKind::Reroute);
                assert_eq!(reroute.inputs.values().copied().collect::<Vec<_>>(), [from]);
            }
        }
    }
}
