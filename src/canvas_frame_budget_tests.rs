//! Headless egui correctness and CPU frame timings at 100/1k/10k nodes.
use super::*;
use std::{hint::black_box, time::Instant};

fn graph(count: usize) -> Graph {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let number = graph.nodes[0].clone();
    let add = graph.nodes[1].clone();
    graph.nodes = (0..count)
        .map(|i| {
            let mut node = if i == 0 {
                number.clone()
            } else {
                let mut node = add.clone();
                node.inputs.insert("a".into(), (i - 1) as NodeId);
                node
            };
            node.id = i as NodeId;
            node.position = [(i % 100) as f32 * 300., (i / 100) as f32 * 185.];
            node
        })
        .collect();
    graph.nodes[count - 1].inputs.insert("b".into(), 0);
    graph.next_id = count as NodeId;
    assert_eq!(
        graph.nodes.iter().map(|n| n.inputs.len()).sum::<usize>(),
        count
    );
    assert!(graph.validate().is_ok());
    graph
}

#[derive(Clone, Copy)]
struct FrameSample {
    ms: f64,
    shapes: usize,
    primitives: usize,
}

struct Fixture {
    ctx: egui::Context,
    canvas: GraphCanvas,
    project: Project,
    time: f64,
}

impl Fixture {
    fn new(count: usize) -> Self {
        let mut project = Project::new("frame-budget", graph(count));
        project.pan = [40., 40.];
        project.zoom = 1.;
        Self {
            ctx: egui::Context::default(),
            canvas: GraphCanvas::default(),
            project,
            time: 0.,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> FrameSample {
        self.time += 0.016;
        let started = Instant::now();
        let output = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 800.))),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    self.canvas.show(ui, &mut self.project, None, false);
                });
            },
        );
        let shapes = output.shapes.len();
        let primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        let primitive_count = primitives.len();
        black_box(primitives);
        FrameSample {
            ms: started.elapsed().as_secs_f64() * 1_000.,
            shapes,
            primitives: primitive_count,
        }
    }

    fn focus(&mut self, id: NodeId) {
        let p = self.project.graph.node(id).unwrap().position;
        self.project.pan = [
            40. - p[0] * self.project.zoom,
            40. - p[1] * self.project.zoom,
        ];
    }

    fn header(&self, id: NodeId) -> Pos2 {
        to_screen(
            self.project.graph.node(id).unwrap().position,
            self.canvas.last_rect.unwrap(),
            self.project.pan,
            self.project.zoom,
        ) + egui::vec2(50., 20.) * self.project.zoom
    }

    fn click(&mut self, at: Pos2) -> [FrameSample; 3] {
        self.time += 0.5; // independent click, not a double-click
        [
            self.frame(vec![egui::Event::PointerMoved(at)]),
            self.frame(vec![button(at, true)]),
            self.frame(vec![button(at, false)]),
        ]
    }

    fn drag(&mut self, at: Pos2, delta: Vec2) -> [FrameSample; 4] {
        self.time += 0.5;
        [
            self.frame(vec![egui::Event::PointerMoved(at)]),
            self.frame(vec![button(at, true)]),
            self.frame(vec![egui::Event::PointerMoved(at + delta)]),
            self.frame(vec![button(at + delta, false)]),
        ]
    }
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
fn ten_thousand_nodes_keep_selection_and_drag_correct_after_camera_changes() {
    let mut test = Fixture::new(10_000);
    let before: Vec<_> = test
        .project
        .graph
        .nodes
        .iter()
        .map(|n| n.position)
        .collect();
    for (zoom, id) in [(1., 0), (0.5, 5_000), (0.3, 9_999), (1., 9_999)] {
        test.project.zoom = zoom;
        test.focus(id);
        test.frame(vec![]);
        let at = test.header(id);
        test.click(at);
        assert_eq!(test.canvas.selected, BTreeSet::from([id]));
    }
    let at = test.header(9_999);
    test.drag(at, egui::vec2(35., 22.));
    assert_eq!(test.canvas.selected, BTreeSet::from([9_999]));
    assert_ne!(test.project.graph.nodes[9_999].position, before[9_999]);
    assert!(
        test.project.graph.nodes[..9_999]
            .iter()
            .zip(&before)
            .all(|(n, p)| n.position == *p)
    );
    assert_eq!(test.project.graph.nodes[9_999].inputs["b"], 0);
    assert_eq!(test.project.graph.nodes[9_999].inputs["a"], 9_998);
    assert!(test.project.graph.validate().is_ok());
}

fn report(count: usize, mode: &str, samples: &mut [FrameSample]) {
    samples.sort_unstable_by(|a, b| a.ms.total_cmp(&b.ms));
    let q = |p: usize| samples[(samples.len() * p).div_ceil(100) - 1].ms;
    let shapes = samples.iter().map(|s| s.shapes).sum::<usize>();
    let primitives = samples.iter().map(|s| s.primitives).sum::<usize>();
    println!(
        "canvas nodes={count} edges={count} mode={mode} frames={} p50_ms={:.3} p95_ms={:.3} p99_ms={:.3} shapes_mean={:.1} primitives_mean={:.1}",
        samples.len(),
        q(50),
        q(95),
        q(99),
        shapes as f64 / samples.len() as f64,
        primitives as f64 / samples.len() as f64,
    );
}

/// CPU egui draw + tessellation. No OS/GPU presentation or evaluator timing.
#[test]
#[ignore = "manual paired release canvas benchmark"]
fn benchmark_canvas_frame_budget_100_1000_10000() {
    let requested = std::env::var("NODES_CANVAS_BENCH_COUNT")
        .ok()
        .map(|value| value.parse::<usize>().expect("invalid benchmark count"));
    assert!(requested.is_none_or(|count| [100, 1_000, 10_000].contains(&count)));
    for count in [100, 1_000, 10_000] {
        if requested.is_some_and(|wanted| wanted != count) {
            continue;
        }
        let mut test = Fixture::new(count);
        for _ in 0..10 {
            test.frame(vec![]);
        }
        let mut pan = Vec::new();
        let mut zoom = Vec::new();
        let mut click = Vec::new();
        let mut drag = Vec::new();
        for i in 0..100 {
            test.project.zoom = 1.;
            test.project.pan = [40. - (i % 25) as f32 * 37., 40.];
            pan.push(test.frame(vec![]));
            test.project.zoom = [0.3, 0.5, 1.][i % 3];
            zoom.push(test.frame(vec![]));
        }
        test.project.zoom = 1.;
        let id = (count - 1) as NodeId;
        test.focus(id);
        test.frame(vec![]);
        for i in 0..40 {
            let at = test.header(id);
            click.extend(test.click(at));
            assert_eq!(test.canvas.selected, BTreeSet::from([id]));
            let delta = if i % 2 == 0 {
                egui::vec2(24., 16.)
            } else {
                egui::vec2(-24., -16.)
            };
            let at = test.header(id);
            drag.extend(test.drag(at, delta));
            assert_eq!(test.canvas.selected, BTreeSet::from([id]));
        }
        for (mode, samples) in [
            ("pan", &mut pan),
            ("zoom", &mut zoom),
            ("select", &mut click),
            ("drag", &mut drag),
        ] {
            report(count, mode, samples);
        }
    }
}
