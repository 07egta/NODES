//! Headless audit of the real desktop port and file-picker interactions.
//! RawInput is already in egui points; OS event delivery is not simulated.
use crate::{
    canvas::GraphCanvas,
    file_picker::{FilePicker, FileTask, PickerEvent, SaveDestination},
    theme,
};
use eframe::egui::{self, Pos2, Rect, Shape};
use nodes::{
    model::{Graph, NodeKind},
    persistence::Project,
};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

const NATIVE_SCALES: [f32; 5] = [1., 1.25, 1.5, 2., 1.];

fn physical_pixel(point: Pos2, scale: f32) -> Pos2 {
    egui::pos2((point.x * scale).round(), (point.y * scale).round())
}

fn pointer_at_pixel(point: Pos2, scale: f32) -> Pos2 {
    let pixel = physical_pixel(point, scale);
    let pointer = egui::pos2(pixel.x / scale, pixel.y / scale);
    assert!(((pointer.x - point.x) * scale).abs() <= 0.501);
    assert!(((pointer.y - point.y) * scale).abs() <= 0.501);
    pointer
}

#[test]
fn windows_hidpi_independent_pixel_oracle() {
    let point = egui::pos2(123.2, 77.6);
    for (scale, x, y) in [
        (1., 123., 78.),
        (1.25, 154., 97.),
        (1.5, 185., 116.),
        (2., 246., 155.),
        (1.5625, 193., 121.),
        (1.875, 231., 146.),
        (2.5, 308., 194.),
    ] {
        assert_eq!(physical_pixel(point, scale), egui::pos2(x, y));
        pointer_at_pixel(point, scale);
    }
    assert_eq!(
        physical_pixel(egui::pos2(-12.2, -9.6), 1.25),
        egui::pos2(-15., -12.)
    );
}

struct DpiInput {
    ctx: egui::Context,
    native: f32,
    app: f32,
    tick: u32,
}

impl DpiInput {
    fn new(app: f32) -> Self {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        ctx.set_zoom_factor(app);
        Self {
            ctx,
            native: 1.,
            app,
            tick: 0,
        }
    }

    fn scale(&self) -> f32 {
        self.native * self.app
    }

    fn frame(
        &mut self,
        events: Vec<egui::Event>,
        draw: impl FnMut(&egui::Context),
    ) -> egui::FullOutput {
        self.tick += 1;
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(2400., 1600.) / self.scale(),
            )),
            time: Some(f64::from(self.tick) * 0.15),
            events,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(self.native);
        self.ctx.run(raw, draw)
    }

    fn check_scale(&self) {
        assert!((self.ctx.pixels_per_point() - self.scale()).abs() < 0.001);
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

fn circle_at(shape: &Shape, expected: Pos2, radius: f32) -> bool {
    match shape {
        Shape::Circle(circle) => {
            circle.center.distance(expected) < 0.01 && (circle.radius - radius).abs() < 0.01
        }
        Shape::Vec(children) => children
            .iter()
            .any(|shape| circle_at(shape, expected, radius)),
        _ => false,
    }
}

fn assert_port(output: &egui::FullOutput, expected: Pos2, radius: f32) {
    assert!(
        output.shapes.iter().any(|clipped| {
            clipped.clip_rect.contains(expected) && circle_at(&clipped.shape, expected, radius)
        }),
        "painted port missing at {expected:?}, radius {radius}"
    );
}

fn text_center(shape: &Shape, label: &str) -> Option<Pos2> {
    match shape {
        Shape::Text(text) if text.galley.job.text == label => {
            let size = text.galley.size();
            assert!(size.x > 0. && size.y > 0.);
            Some(text.pos + size / 2.)
        }
        Shape::Vec(children) => children.iter().find_map(|shape| text_center(shape, label)),
        _ => None,
    }
}

fn painted_text(output: &egui::FullOutput, label: &str) -> Pos2 {
    output
        .shapes
        .iter()
        .find_map(|clipped| {
            text_center(&clipped.shape, label).filter(|pos| clipped.clip_rect.contains(*pos))
        })
        .unwrap_or_else(|| panic!("visible label missing: {label}"))
}

#[test]
fn windows_hidpi_painted_ports_connect_only_the_clicked_input() {
    for app in [1., 1.25] {
        let mut dpi = DpiInput::new(app);
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [45., 55.]).unwrap();
        let target = graph.add(NodeKind::Add, [430., 80.]).unwrap();
        let mut project = Project::new("DPI port audit", graph);
        project.pan = [17., 9.];
        project.zoom = 1.;
        let mut canvas = GraphCanvas::default();
        canvas.hide_minimap = true;
        canvas.hide_grid = true;
        for native in NATIVE_SCALES {
            dpi.native = native;
            let mut frame = |events| {
                dpi.frame(events, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let out = canvas.show(ui, &mut project, None, false);
                        assert!(out.error.is_none(), "{:?}", out.error);
                    });
                })
            };
            frame(vec![egui::Event::PointerGone]);
            frame(vec![]);
            let painted = frame(vec![]);
            let origin = canvas.last_rect.unwrap().min;
            // Independent fixed graph layout: Number's output is 218,85 from
            // its card origin; Add's two input rows are 57 and 85 below its origin.
            let output = origin + egui::vec2(280., 149.);
            let input_a = origin + egui::vec2(447., 146.);
            let input_b = origin + egui::vec2(447., 174.);
            assert_port(&painted, output, 6.);
            assert_port(&painted, input_a, 5.);
            assert_port(&painted, input_b, 5.);
            let label = painted_text(&painted, "数値");
            assert!(label.distance(origin + egui::vec2(115., 83.)) < 60.);
            dpi.check_scale();
            let scale = dpi.scale();

            for point in [output, input_b] {
                let hit = pointer_at_pixel(point, scale);
                for events in [
                    vec![egui::Event::PointerMoved(hit)],
                    vec![button(hit, true)],
                    vec![button(hit, false)],
                ] {
                    dpi.frame(events, |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let out = canvas.show(ui, &mut project, None, false);
                            assert!(out.error.is_none(), "{:?}", out.error);
                        });
                    });
                }
            }
            let node = project.graph.node(target).unwrap();
            assert_eq!(
                node.inputs.get("b"),
                Some(&source),
                "DPI {native}, UI {app}"
            );
            assert!(!node.inputs.contains_key("a"));
            assert!(canvas.connecting.is_none());
            assert_eq!(project.graph.nodes.len(), 2);
            assert_eq!(project.graph.node(source).unwrap().position, [45., 55.]);
            assert_eq!(node.position, [430., 80.]);
            assert_eq!((project.pan, project.zoom), ([17., 9.], 1.));
            project.graph.disconnect(target, "b");
        }
    }
}

struct EmptyDirectory(PathBuf);

impl EmptyDirectory {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("nodes-hidpi-picker-{}-{n}", std::process::id()));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("temporary directory: {error}"),
            }
        }
    }
}

impl Drop for EmptyDirectory {
    fn drop(&mut self) {
        // This test never writes any file. Do not recursively delete user data.
        let _ = std::fs::remove_dir(&self.0);
    }
}

#[test]
fn windows_hidpi_file_picker_painted_buttons_return_only_expected_action() {
    let directory = EmptyDirectory::new();
    let destination = directory.0.join("DPI確認.morph");
    for app in [1., 1.25] {
        for native in [1., 1.25, 1.5, 2.] {
            for (label, save) in [("保存", true), ("キャンセル", false)] {
                let mut dpi = DpiInput::new(app);
                dpi.native = native;
                let scale = dpi.scale();
                let mut picker =
                    FilePicker::new(FileTask::Save, directory.0.clone(), "DPI確認.morph".into());
                let mut frame = |events| {
                    let mut event = None;
                    let output = dpi.frame(events, |ctx| {
                        event = event.take().or_else(|| picker.show(ctx));
                    });
                    (output, event)
                };
                assert!(frame(vec![]).1.is_none());
                assert!(frame(vec![]).1.is_none());
                let (painted, event) = frame(vec![]);
                assert!(event.is_none());
                painted_text(&painted, FileTask::Save.title());
                let hit = pointer_at_pixel(painted_text(&painted, label), scale);
                assert!(frame(vec![egui::Event::PointerMoved(hit)]).1.is_none());
                assert!(frame(vec![button(hit, true)]).1.is_none());
                let (_, event) = frame(vec![button(hit, false)]);
                if save {
                    assert!(
                        matches!(event, Some(PickerEvent::SaveChosen(path, SaveDestination::Unused)) if path == destination),
                        "save action at DPI {native}, UI {app}"
                    );
                } else {
                    assert!(matches!(event, Some(PickerEvent::Cancelled)));
                }
                dpi.check_scale();
                assert!(!destination.exists(), "picker must not write a file");
            }
        }
    }
}
