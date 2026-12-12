//! Headless input-to-canvas CPU baseline. No evaluator or 3D renderer is called.
use crate::{
    canvas::GraphCanvas,
    ui_polish::{self, NavPreset},
};
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect};
use nodes::{
    model::{Graph, NodeId, NodeKind},
    persistence::Project,
};
use std::{hint::black_box, time::Instant};

const WARMUP: usize = 16;
const SAMPLES: usize = 64;
const BUDGET_MS: f64 = 1000.0 / 60.0;

fn grid(count: usize, columns: usize) -> Graph {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let number = graph.nodes[0].clone();
    let add = graph.nodes[1].clone();
    graph.nodes = (0..count)
        .map(|i| {
            let mut node = if i % columns == 0 {
                number.clone()
            } else {
                let mut node = add.clone();
                node.inputs.insert("a".into(), (i - 1) as NodeId);
                if i >= columns {
                    node.inputs.insert("b".into(), (i - columns) as NodeId);
                }
                node
            };
            node.id = i as NodeId;
            node.position = [
                60. + (i % columns) as f32 * 300.,
                80. + (i / columns) as f32 * 165.,
            ];
            node
        })
        .collect();
    graph.next_id = count as NodeId;
    assert!(graph.validate().is_ok());
    graph
}

fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

#[derive(Clone, Copy, Debug)]
enum Gesture {
    Pan,
    Zoom,
    Marquee,
}

#[derive(Clone, Copy)]
struct Frame {
    update_ms: f64,
    tessellation_ms: f64,
    total_ms: f64,
}

struct Harness {
    ctx: egui::Context,
    canvas: GraphCanvas,
    project: Project,
    tick: usize,
}

impl Harness {
    fn new(graph: Graph, zoom: f32) -> Self {
        let mut project = Project::new("canvas interaction baseline", graph);
        project.pan = [40., 40.];
        project.zoom = zoom;
        Self {
            ctx: egui::Context::default(),
            canvas: GraphCanvas::default(),
            project,
            tick: 0,
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> Frame {
        self.tick += 1;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 800.))),
            time: Some(self.tick as f64 / 60.),
            predicted_dt: 1. / 60.,
            events,
            ..Default::default()
        };
        let start = Instant::now();
        let output = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                self.canvas.show(ui, &mut self.project, None, false);
            });
        });
        let update = start.elapsed();
        let tess_start = Instant::now();
        black_box(self.ctx.tessellate(output.shapes, output.pixels_per_point));
        Frame {
            update_ms: update.as_secs_f64() * 1000.,
            tessellation_ms: tess_start.elapsed().as_secs_f64() * 1000.,
            total_ms: start.elapsed().as_secs_f64() * 1000.,
        }
    }
}

fn percentile(values: &[Frame], field: impl Fn(&Frame) -> f64, percent: usize) -> f64 {
    let mut sorted: Vec<_> = values.iter().map(field).collect();
    sorted.sort_unstable_by(f64::total_cmp);
    sorted[(sorted.len() * percent).div_ceil(100) - 1]
}

fn measure(graph: Graph, zoom: f32, gesture: Gesture, repeat: usize) {
    let count = graph.nodes.len();
    let edges = graph.nodes.iter().map(|n| n.inputs.len()).sum::<usize>();
    let before = serde_json::to_value(&graph).unwrap();
    let first = graph.nodes[0].id;
    let mut h = Harness::new(graph, zoom);
    h.frame(vec![]);
    let rect = h.canvas.last_rect.unwrap();
    // Start in the empty upper-left gutter, outside the minimap and cards.
    let origin = rect.min + egui::vec2(20., 20.);
    let near = rect.min + egui::vec2(40. + 80. * zoom, 40. + 110. * zoom);
    let far = rect.min + egui::vec2(1000., 650.);
    h.frame(vec![Event::PointerMoved(origin)]);
    let held = match gesture {
        Gesture::Pan => Some(PointerButton::Middle),
        Gesture::Marquee => Some(PointerButton::Primary),
        Gesture::Zoom => None,
    };
    if let Some(b) = held {
        h.frame(vec![button(origin, b, true)]);
    }

    let mut samples = Vec::with_capacity(SAMPLES);
    let mut changed = 0;
    let mut zoom_in = 0;
    let mut zoom_out = 0;
    let mut min_selected = usize::MAX;
    let mut max_selected = 0;
    let mut min_zoom = h.project.zoom;
    let mut max_zoom = h.project.zoom;
    let mut last_pos = origin;
    for step in 0..WARMUP + SAMPLES {
        let old_pan = h.project.pan;
        let old_zoom = h.project.zoom;
        let old_selected = h.canvas.selected.len();
        let events = match gesture {
            Gesture::Pan => {
                last_pos = origin + egui::vec2(if step % 2 == 0 { 48. } else { 0. }, 0.);
                vec![Event::PointerMoved(last_pos)]
            }
            Gesture::Zoom => vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., if step % 16 < 8 { 24. } else { -24. }),
                modifiers: Modifiers::NONE,
            }],
            Gesture::Marquee => {
                last_pos = if step % 2 == 0 { far } else { near };
                vec![Event::PointerMoved(last_pos)]
            }
        };
        let sample = h.frame(events);
        if step >= WARMUP {
            samples.push(sample);
            let selected = h.canvas.selected.len();
            min_selected = min_selected.min(selected);
            max_selected = max_selected.max(selected);
            min_zoom = min_zoom.min(h.project.zoom);
            max_zoom = max_zoom.max(h.project.zoom);
            let did_change = match gesture {
                Gesture::Pan => h.project.pan != old_pan,
                Gesture::Zoom => h.project.zoom != old_zoom,
                Gesture::Marquee => selected != old_selected,
            };
            changed += usize::from(did_change);
            zoom_in += usize::from(h.project.zoom > old_zoom);
            zoom_out += usize::from(h.project.zoom < old_zoom);
            if matches!(gesture, Gesture::Marquee) {
                assert!(h.canvas.selected.contains(&first));
            }
        }
    }
    if let Some(b) = held {
        h.frame(vec![button(last_pos, b, false)]);
    }
    assert_eq!(serde_json::to_value(&h.project.graph).unwrap(), before);
    assert_eq!(samples.len(), SAMPLES);
    match gesture {
        Gesture::Pan => assert_eq!(changed, SAMPLES, "pan input was not consumed"),
        Gesture::Zoom => {
            assert!(zoom_in > 0 && zoom_out > 0, "both zoom directions required");
        }
        Gesture::Marquee => {
            assert_eq!(changed, SAMPLES, "marquee did not change selection");
            assert_eq!(min_selected, 1);
            assert!(max_selected > min_selected);
        }
    }

    let p50 = percentile(&samples, |f| f.total_ms, 50);
    let p95 = percentile(&samples, |f| f.total_ms, 95);
    let p99 = percentile(&samples, |f| f.total_ms, 99);
    let max = percentile(&samples, |f| f.total_ms, 100);
    let update95 = percentile(&samples, |f| f.update_ms, 95);
    let tess95 = percentile(&samples, |f| f.tessellation_ms, 95);
    let over = samples.iter().filter(|f| f.total_ms > BUDGET_MS).count();
    println!(
        "canvas_interaction nodes={count} edges={edges} start_zoom={zoom:.2} \
         gesture={gesture:?} repeat={repeat} frames={SAMPLES} changed={changed} \
         zoom_in={zoom_in} zoom_out={zoom_out} zoom_range={min_zoom:.4}..{max_zoom:.4} \
         selected_range={min_selected}..{max_selected} p50_ms={p50:.3} p95_ms={p95:.3} \
         p99_ms={p99:.3} max_ms={max:.3} update_p95_ms={update95:.3} \
         tessellation_p95_ms={tess95:.3} budget_ms={BUDGET_MS:.3} \
         p95_gap_ms={:.3} over_budget={over} cpu_capacity_fps={:.2}",
        p95 - BUDGET_MS,
        1000. / p50.max(f64::MIN_POSITIVE)
    );
}

struct RestorePreset(NavPreset);

impl Drop for RestorePreset {
    fn drop(&mut self) {
        ui_polish::set_nav_preset(self.0);
    }
}

/// Run alone because the navigation preset is process-global.
#[test]
#[ignore = "manual release CPU canvas interaction benchmark"]
fn benchmark_canvas_interaction_frames() {
    let _restore = RestorePreset(ui_polish::nav_preset());
    ui_polish::set_nav_preset(NavPreset::Standard);
    println!(
        "canvas_interaction_environment os={} arch={} logical_cpus={:?} \
         debug_assertions={} logical_size=1280x800 synthetic_time_step_s=1/60",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::thread::available_parallelism(),
        cfg!(debug_assertions)
    );
    for (count, columns) in [(100, 10), (1000, 32), (10_000, 100)] {
        let graph = grid(count, columns);
        for zoom in [0.8, 0.2] {
            for gesture in [Gesture::Pan, Gesture::Zoom, Gesture::Marquee] {
                for repeat in 1..=3 {
                    measure(graph.clone(), zoom, gesture, repeat);
                }
            }
        }
    }
}
