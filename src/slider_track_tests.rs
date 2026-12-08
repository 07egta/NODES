//! Independent pointer-operation fixtures for the canvas and inspector tracks.
use super::{Graph, GraphCanvas, InputSpec, NodeId, NodeKind, Project};
use eframe::egui::{self, Event, Modifiers, Pos2, Rect, Shape};

#[derive(Clone, Copy, Debug)]
enum Surface {
    Canvas(f32),
    Inspector,
}

struct Fixture {
    context: egui::Context,
    canvas: GraphCanvas,
    project: Project,
    surface: Surface,
    id: NodeId,
    index: usize,
    track: Rect,
}

impl Fixture {
    fn new(surface: Surface, kind: NodeKind, index: usize, initial: f64) -> Self {
        let mut graph = Graph::default();
        let id = graph.add(kind, [40., 40.]).unwrap();
        let spec = &kind.spec().inputs[index];
        graph
            .node_mut(id)
            .unwrap()
            .params
            .insert(spec.key.into(), initial);
        let mut project = Project::new("slider pointer fixture", graph);
        project.pan = [0., 0.];
        project.zoom = match surface {
            Surface::Canvas(zoom) => zoom,
            Surface::Inspector => 1.,
        };
        Self {
            context: egui::Context::default(),
            canvas: GraphCanvas::default(),
            project,
            surface,
            id,
            index,
            track: Rect::NOTHING,
        }
    }

    fn value(&self) -> f64 {
        let node = self.project.graph.node(self.id).unwrap();
        node.params[node.kind.spec().inputs[self.index].key]
    }

    fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
        let Self {
            context,
            canvas,
            project,
            surface,
            id,
            index,
            track,
        } = self;
        context.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000., 800.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    match *surface {
                        Surface::Canvas(zoom) => {
                            canvas.show(ui, project, None, false);
                            let node = project.graph.node(*id).unwrap();
                            // Public card layout at this baseline: 43pt header,
                            // 28pt input rows, track at +88pt from the port.
                            let anchor = canvas.last_rect.unwrap().min
                                + egui::vec2(
                                    node.position[0],
                                    node.position[1] + 57. + *index as f32 * 28.,
                                ) * zoom;
                            *track = Rect::from_min_size(
                                anchor + egui::vec2(88., -9.) * zoom,
                                egui::vec2(60., 18.) * zoom,
                            );
                        }
                        Surface::Inspector => {
                            ui.spacing_mut().slider_width = 120.;
                            ui.spacing_mut().item_spacing.x = 8.;
                            let node = project.graph.node(*id).unwrap();
                            let own = &node.kind.spec().inputs[*index];
                            let control = super::inspector_numeric_spec(&project.graph, node, own);
                            let spec = control.as_ref().unwrap_or(own);
                            let node = project.graph.node_mut(*id).unwrap();
                            let response = super::inspector_numeric_parameter(
                                ui,
                                node,
                                spec,
                                own.default.unwrap(),
                            );
                            *track = Rect::from_min_size(
                                response.rect.min,
                                egui::vec2(120., response.rect.height()),
                            );
                        }
                    }
                });
            },
        )
    }

    fn start(&mut self) -> Rect {
        self.frame(vec![]);
        let track = self.track;
        let point = track.center();
        self.frame(vec![Event::PointerMoved(point)]);
        self.frame(vec![button(point, true)]);
        track
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn has_text(shape: &Shape, expected: &str) -> bool {
    match shape {
        Shape::Text(text) => text.galley.text() == expected,
        Shape::Vec(shapes) => shapes.iter().any(|shape| has_text(shape, expected)),
        _ => false,
    }
}

fn assert_live_value(output: &egui::FullOutput, value: f64) {
    let expected = value.to_string();
    assert!(
        output
            .shapes
            .iter()
            .any(|shape| has_text(&shape.shape, &expected)),
        "the adjacent numeric field must paint the current value: {expected}"
    );
}

fn assert_tick(value: f64, step: f64) {
    let ticks = value / step;
    assert!((ticks - ticks.round()).abs() < 1e-8, "{value} / {step}");
}

#[test]
fn slider_pointer_grid_keeps_exact_endpoints_and_decimal_display() {
    let mut spec: InputSpec = NodeKind::Number.spec().inputs[0];
    spec.step = 0.1;
    let snap = |v| super::track_pointer_value(v, &spec, (-0.35, 0.83));
    assert_eq!(snap(-1.), -0.35);
    assert_eq!(snap(1.), 0.83);
    assert_eq!(snap(-0.31), -0.3);
    assert_eq!(snap(0.29).to_string(), "0.3");
    assert_eq!(snap(0.83), 0.83);
    assert!(snap(f64::NAN).is_nan());
    assert!(snap(f64::INFINITY).is_infinite());

    spec.step = 0.01;
    assert_eq!(
        super::track_pointer_value(0.231, &spec, (0.05, 0.8)).to_string(),
        "0.23"
    );
    assert_eq!(super::track_pointer_value(0.231, &spec, (0.123, 0.8)), 0.23);
    spec.step = 0.;
    assert_eq!(super::track_pointer_value(0.231, &spec, (0., 1.)), 0.231);
}

#[test]
fn slider_friendly_range_respects_narrow_inherited_bounds() {
    assert_eq!(
        super::friendly_range("value", -900., -500., 1.),
        (-900., -500.)
    );
    assert_eq!(super::friendly_range("value", 500., 900., 1.), (500., 900.));
    assert_eq!(super::friendly_range("value", 2., 2., 5.), (2., 2.));
}

#[test]
fn slider_continuous_drag_updates_graph_and_display_at_each_zoom() {
    for surface in [
        Surface::Canvas(0.8),
        Surface::Canvas(1.),
        Surface::Canvas(1.6),
        Surface::Inspector,
    ] {
        for (index, min, max, step) in [(0, 0.1, 1000., 0.5), (1, 8., 192., 1.)] {
            let mut f = Fixture::new(surface, NodeKind::Sphere, index, max);
            let original = f.project.graph.node(f.id).unwrap().clone();
            let track = f.start();
            let y = track.center().y;
            let left = egui::pos2(track.left() - 40., y);
            let right = egui::pos2(track.right() + 40., y);
            f.frame(vec![Event::PointerMoved(left)]);
            assert_eq!(f.value(), min, "{surface:?}, input {index}");
            let mut previous = min;
            for fraction in [0.25, 0.5, 0.75] {
                let point = egui::pos2(track.left() + track.width() * fraction, y);
                let output = f.frame(vec![Event::PointerMoved(point)]);
                let value = f.value();
                assert!(value > previous && value < max, "{surface:?}: {value}");
                assert_tick(value, step);
                assert_live_value(&output, value);
                for _ in 0..3 {
                    let output = f.frame(vec![]);
                    assert_eq!(f.value().to_bits(), value.to_bits());
                    assert_live_value(&output, value);
                }
                previous = value;
            }
            f.frame(vec![Event::PointerMoved(right)]);
            assert_eq!(f.value(), max);
            f.frame(vec![Event::PointerMoved(left)]);
            assert_eq!(f.value(), min);
            f.frame(vec![Event::PointerMoved(left), button(left, false)]);
            assert_eq!(f.value(), min);
            let node = f.project.graph.node(f.id).unwrap();
            assert_eq!(node.position, original.position);
            assert_eq!(node.inputs, original.inputs);
            for (key, value) in &original.params {
                if key.as_str() != node.kind.spec().inputs[index].key {
                    assert_eq!(node.params[key].to_bits(), value.to_bits());
                }
            }
            f.project.graph.validate().unwrap();

            // A fresh gesture follows the now-smaller convenience range.
            let track = f.start();
            let right = egui::pos2(track.right() + 40., track.center().y);
            f.frame(vec![Event::PointerMoved(right)]);
            assert_eq!(f.value(), if index == 0 { 120. } else { 128. });
            f.frame(vec![button(right, false)]);
        }
    }
}

#[test]
fn slider_number_inherits_fractional_contract_without_rewriting_idle_value() {
    for surface in [Surface::Canvas(1.), Surface::Inspector] {
        let mut f = Fixture::new(surface, NodeKind::Number, 0, 1.234_567_89);
        let shell = f
            .project
            .graph
            .add(NodeKind::BioCoiledShell, [420., 40.])
            .unwrap();
        f.project.graph.connect(f.id, shell, "wall").unwrap();
        let original = f.project.graph.clone();
        for _ in 0..3 {
            f.frame(vec![]);
            assert_eq!(f.project.graph, original);
        }
        let track = f.start();
        let y = track.center().y;
        let left = egui::pos2(track.left() - 40., y);
        let right = egui::pos2(track.right() + 40., y);
        f.frame(vec![Event::PointerMoved(left)]);
        assert_eq!(f.value(), 0.05);
        let center = track.center();
        let output = f.frame(vec![Event::PointerMoved(center)]);
        assert!(f.value() > 0.05 && f.value() < 0.8);
        assert_tick(f.value(), 0.01);
        assert_live_value(&output, f.value());
        f.frame(vec![Event::PointerMoved(right)]);
        assert_eq!(f.value(), 0.8);
        f.frame(vec![button(right, false)]);
        assert_eq!(f.value(), 0.8);
        let node = f.project.graph.node(f.id).unwrap();
        assert!(!node.params.contains_key("wall"));
        assert_eq!(f.project.graph.node(shell), original.node(shell));
        f.project.graph.validate().unwrap();
    }
}

#[test]
fn slider_number_track_follows_live_integer_and_decimal_contracts() {
    for surface in [Surface::Canvas(1.), Surface::Inspector] {
        let mut f = Fixture::new(surface, NodeKind::Number, 0, 1000.);
        let sphere = f
            .project
            .graph
            .add(NodeKind::Sphere, [420., 40.])
            .unwrap();
        f.project.graph.connect(f.id, sphere, "radius").unwrap();
        let track = f.start();
        let y = track.center().y;
        let left = egui::pos2(track.left() - 40., y);
        let right = egui::pos2(track.right() + 40., y);
        f.frame(vec![Event::PointerMoved(left)]);
        assert_eq!(f.value(), 0.1);
        f.frame(vec![Event::PointerMoved(track.center())]);
        assert!(f.value() > 0.1 && f.value() < 1000.);
        assert_tick(f.value(), 0.5);
        f.frame(vec![Event::PointerMoved(right)]);
        assert_eq!(f.value(), 1000.);
        f.frame(vec![button(right, false)]);

        f.project.graph.disconnect(sphere, "radius");
        f.project.graph.connect(f.id, sphere, "segments").unwrap();
        let rewired = f.project.graph.clone();
        f.frame(vec![]);
        assert_eq!(f.project.graph, rewired, "{surface:?}: idle rewire");
        let track = f.start();
        let y = track.center().y;
        let left = egui::pos2(track.left() - 40., y);
        let right = egui::pos2(track.right() + 40., y);
        f.frame(vec![Event::PointerMoved(left)]);
        assert_eq!(f.value(), 8.);
        f.frame(vec![Event::PointerMoved(track.center())]);
        assert!(f.value() > 8. && f.value() < 192.);
        assert_tick(f.value(), 1.);
        f.frame(vec![Event::PointerMoved(right)]);
        assert_eq!(f.value(), 192.);
        f.frame(vec![button(right, false)]);
        assert_eq!(f.project.graph.node(sphere), rewired.node(sphere));

        f.project.graph.disconnect(sphere, "segments");
        let disconnected = f.project.graph.clone();
        f.frame(vec![]);
        assert_eq!(f.project.graph, disconnected);
        let track = f.start();
        let left = egui::pos2(track.left() - 40., track.center().y);
        f.frame(vec![Event::PointerMoved(left)]);
        assert_eq!(f.value(), -100.);
        f.frame(vec![Event::PointerMoved(track.center())]);
        assert!(f.value() > -100. && f.value() < 192.);
        assert_tick(f.value(), 0.1);
        let center = track.center();
        f.frame(vec![button(center, false)]);
        assert_eq!(f.project.graph.node(sphere), disconnected.node(sphere));
        f.project.graph.validate().unwrap();
    }
}
