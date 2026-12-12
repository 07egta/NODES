//! Read-only node badge presentation. No evaluation or diagnostic work here.
use eframe::egui;
use nodes::{
    diagnostics::{DiagnosticReport, NodeFailure},
    model::{Graph, NodeId},
};

const MAX_MESSAGE_CHARS: usize = 512;
const MAX_ROOT_MESSAGE_CHARS: usize = 160;
const MAX_ROOT_PREVIEWS: usize = 3;

pub(super) fn failure(report: &DiagnosticReport, id: NodeId) -> Option<&NodeFailure> {
    if report.graph_error.is_some() {
        return None;
    }
    report
        .root_failures
        .binary_search_by_key(&id, |entry| entry.node.id)
        .ok()
        .map(|i| &report.root_failures[i])
        .or_else(|| {
            report
                .blocked_nodes
                .binary_search_by_key(&id, |entry| entry.node.id)
                .ok()
                .map(|i| &report.blocked_nodes[i])
        })
}

// Bound UI work in Unicode scalar values; flatten line breaks to avoid a tooltip
// made of hundreds of blank lines. The original evaluation/report is untouched.
fn preview(message: &str, limit: usize) -> (String, bool) {
    let mut chars = message.chars();
    let text = chars
        .by_ref()
        .take(limit)
        .map(|ch| if ch.is_whitespace() { ' ' } else { ch })
        .collect();
    (text, chars.next().is_some())
}

fn message_label(ui: &mut egui::Ui, message: &str, limit: usize, already_truncated: bool) {
    let (text, truncated) = preview(message, limit);
    ui.add(egui::Label::new(text).wrap());
    if truncated || already_truncated {
        ui.label(crate::theme::small(
            "長いメッセージの一部を省略しています。",
        ));
    }
}

pub(super) fn show_details(
    ui: &mut egui::Ui,
    graph: &Graph,
    report: &DiagnosticReport,
    entry: &NodeFailure,
) {
    ui.set_max_width(360.);
    if entry.upstream_root_count == 0 {
        ui.label("エラー · このノード");
    } else {
        ui.label("上流のエラーで停止しています。");
    }
    message_label(
        ui,
        &entry.message,
        MAX_MESSAGE_CHARS,
        entry.message_truncated,
    );
    if entry.upstream_root_count > 0 {
        ui.separator();
        ui.label(format!("上流の原因候補: {} 件", entry.upstream_root_count));
        let mut shown = 0;
        for id in entry.upstream_roots.iter().take(MAX_ROOT_PREVIEWS) {
            let Some(root) = failure(report, *id) else {
                continue;
            };
            let name = graph
                .node(*id)
                .map_or(root.node.name.as_str(), |n| n.name.as_str());
            let (name, _) = preview(name, 80);
            ui.label(format!("原因候補: 「{name}」 (#{id})"));
            message_label(
                ui,
                &root.message,
                MAX_ROOT_MESSAGE_CHARS,
                root.message_truncated,
            );
            shown += 1;
        }
        if entry.upstream_root_count > shown {
            ui.label(crate::theme::small(format!(
                "ほか {} 件の原因候補があります。詳細は診断ウィンドウへ。",
                entry.upstream_root_count - shown
            )));
        }
    }
    ui.label(crate::theme::small(if entry.upstream_root_count > 0 {
        "原因候補の入力と設定を確認してください。"
    } else {
        "このノードの入力と設定を確認してください。"
    }));
}

pub(super) fn show_fallback(ui: &mut egui::Ui, blocked: bool, name: &str, message: &str) {
    ui.set_max_width(360.);
    if blocked {
        ui.label("上流のエラーで停止しています。");
    } else {
        ui.label("エラー · このノード");
    }
    let (name, _) = preview(name, 80);
    let (text, truncated) = preview(message, MAX_MESSAGE_CHARS);
    ui.add(egui::Label::new(format!("原因: 「{name}」{text}")).wrap());
    if truncated {
        ui.label(crate::theme::small(
            "長いメッセージの一部を省略しています。",
        ));
    }
    ui.label(crate::theme::small(if blocked {
        "原因ノードの入力と設定を確認してください。"
    } else {
        "このノードの入力と設定を確認してください。"
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{GraphCanvas, node_size, to_screen};
    use eframe::egui::{Color32, Pos2, Rect, Shape};
    use nodes::{
        diagnostics::diagnose,
        engine::{Evaluation, Evaluator},
        model::NodeKind,
        persistence::Project,
    };

    #[derive(Default)]
    struct Paint {
        labels: Vec<String>,
        circles: Vec<(Color32, f32, Pos2)>,
        triangles: Vec<(Color32, Pos2)>,
    }

    impl Paint {
        fn collect(&mut self, shape: &Shape) {
            match shape {
                Shape::Text(shape) => self.labels.push(shape.galley.text().to_owned()),
                Shape::Circle(shape) => self.circles.push((shape.fill, shape.radius, shape.center)),
                Shape::Path(shape) if shape.points.len() == 3 => {
                    self.triangles.push((shape.fill, shape.points[0]));
                }
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        self.collect(shape);
                    }
                }
                _ => {}
            }
        }

        fn from_frame(frame: &egui::FullOutput) -> Self {
            let mut paint = Self::default();
            for shape in &frame.shapes {
                paint.collect(&shape.shape);
            }
            paint
        }
    }

    fn render(
        ctx: &egui::Context,
        canvas: &mut GraphCanvas,
        project: &mut Project,
        evaluation: &Evaluation,
        report: &DiagnosticReport,
        stale: bool,
    ) -> Paint {
        let frame = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(950., 650.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    canvas.show_with_diagnostics(
                        ui,
                        project,
                        Some(evaluation),
                        stale,
                        false,
                        Some(report),
                    );
                });
            },
        );
        Paint::from_frame(&frame)
    }

    #[test]
    fn badge_fixture_severity_count_and_recovery() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Divide, [40., 60.]).unwrap();
        let b = graph.add(NodeKind::Divide, [40., 270.]).unwrap();
        let joined = graph.add(NodeKind::Add, [440., 160.]).unwrap();
        for id in [a, b] {
            graph.node_mut(id).unwrap().params.insert("b".into(), 0.);
        }
        graph.connect(a, joined, "a").unwrap();
        graph.connect(b, joined, "b").unwrap();
        let mut project = Project::new("badge display fixture", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let mut canvas = GraphCanvas::default();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut evaluator = Evaluator::default();
        let failed = evaluator.evaluate(&project.graph, &|| false);
        let report = diagnose(&project.graph, &failed);
        assert_eq!(failure(&report, a).unwrap().upstream_root_count, 0);
        assert_eq!(failure(&report, b).unwrap().upstream_root_count, 0);
        assert_eq!(failure(&report, joined).unwrap().upstream_root_count, 2);

        for stale in [false, true] {
            let paint = render(&ctx, &mut canvas, &mut project, &failed, &report, stale);
            assert_eq!(
                paint.labels.iter().any(|s| s == "×2"),
                !stale,
                "{:?}",
                paint.labels
            );
            let corner = |id| {
                let node = project.graph.node(id).unwrap();
                to_screen(
                    node.position,
                    canvas.last_rect.unwrap(),
                    project.pan,
                    project.zoom,
                ) + egui::vec2(node_size(node).x, 0.)
            };
            let center = corner(a) - egui::vec2(7.5, 7.5);
            assert_eq!(
                paint.circles.iter().any(|(fill, radius, pos)| {
                    *fill == crate::theme::error()
                        && (*radius - 5.5).abs() < 0.01
                        && pos.distance(center) < 0.1
                }),
                !stale
            );
            let triangle_tip = corner(joined) - egui::vec2(7.5, 13.);
            assert_eq!(
                paint.triangles.iter().any(|(fill, tip)| {
                    *fill == crate::theme::muted() && tip.distance(triangle_tip) < 0.1
                }),
                !stale
            );
        }
        // Reuse the canvas, evaluator and context: no badge state may survive a
        // successful fresh snapshot, and a single remaining cause has no count.
        for (index, id) in [a, b].into_iter().enumerate() {
            project
                .graph
                .node_mut(id)
                .unwrap()
                .params
                .insert("b".into(), 2.);
            let evaluation = evaluator.evaluate(&project.graph, &|| false);
            let report = diagnose(&project.graph, &evaluation);
            let paint = render(&ctx, &mut canvas, &mut project, &evaluation, &report, false);
            assert!(
                !paint.labels.iter().any(|s| s == "×2"),
                "{:?}",
                paint.labels
            );
            let red_badges = paint
                .circles
                .iter()
                .filter(|(fill, radius, _)| {
                    *fill == crate::theme::error() && (*radius - 5.5).abs() < 0.01
                })
                .count();
            assert_eq!(red_badges, 1 - index);
            let node = project.graph.node(joined).unwrap();
            let triangle_tip = to_screen(
                node.position,
                canvas.last_rect.unwrap(),
                project.pan,
                project.zoom,
            ) + egui::vec2(node_size(node).x - 7.5, -13.);
            assert_eq!(
                paint.triangles.iter().any(|(fill, tip)| {
                    *fill == crate::theme::muted() && tip.distance(triangle_tip) < 0.1
                }),
                index == 0
            );
            assert_eq!(
                failure(&report, joined).map(|entry| entry.upstream_root_count),
                (index == 0).then_some(1)
            );
        }
    }

    #[test]
    fn badge_fixture_long_multilingual_message_is_bounded() {
        let raw = "日本語🚀\n".repeat(2_000);
        let (short, truncated) = preview(&raw, MAX_MESSAGE_CHARS);
        assert!(truncated);
        assert_eq!(short.chars().count(), MAX_MESSAGE_CHARS);
        assert!(short.contains("日本語🚀"));
        assert!(!short.contains('\n'));
        assert_eq!(preview("短文", MAX_MESSAGE_CHARS), ("短文".into(), false));

        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Divide, [0., 0.]).unwrap();
        // Exercise the real report's bounded message as well as the raw fallback.
        let mut evaluation = Evaluation::default();
        evaluation.outputs.insert(id, Err(raw.clone()));
        let report = diagnose(&graph, &evaluation);
        let entry = failure(&report, id).unwrap();
        assert!(entry.message_truncated);

        let ctx = egui::Context::default();
        let frame = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(950., 850.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show_details(ui, &graph, &report, entry);
                    show_fallback(ui, false, "長文テスト", &raw);
                });
            },
        );
        let paint = Paint::from_frame(&frame);
        assert!(paint.labels.iter().any(|s| s.contains("一部を省略")));
        let detail = paint
            .labels
            .iter()
            .find(|s| s.starts_with("日本語"))
            .unwrap();
        assert_eq!(detail.chars().count(), MAX_MESSAGE_CHARS);
        let message = paint
            .labels
            .iter()
            .find(|s| s.starts_with("原因:"))
            .unwrap();
        assert!(message.chars().count() < MAX_MESSAGE_CHARS + 100);
        assert_eq!(evaluation.outputs[&id].as_ref().unwrap_err(), &raw);
        assert_eq!(raw.chars().count(), 10_000);
    }

    #[test]
    fn badge_fixture_small_zoom_and_theme_geometry() {
        for mode in crate::theme::Mode::ALL {
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, mode);
            for zoom in [0.2, 1., 2.] {
                let frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 700.))),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let card = Rect::from_min_size(
                                egui::pos2(100., 100.),
                                egui::vec2(218., 100.) * zoom,
                            );
                            let hit = crate::melt::error_badge(ui.painter(), card, zoom, true, 12);
                            assert!(hit.bottom() <= card.top() + 0.1);
                            assert!(hit.right() <= card.right() + 0.1);
                        });
                    },
                );
                let paint = Paint::from_frame(&frame);
                assert_eq!(paint.labels.iter().any(|s| s == "×12"), zoom >= 0.62);
                assert!(
                    paint
                        .triangles
                        .iter()
                        .any(|(fill, _)| *fill == crate::theme::muted())
                );
            }
        }
    }

    #[test]
    fn badge_fixture_disabled_and_cancelled_snapshots() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Divide, [40., 60.]).unwrap();
        graph.node_mut(id).unwrap().params.insert("b".into(), 0.);
        let mut project = Project::new("badge cancellation fixture", graph);
        project.zoom = 1.;
        let mut canvas = GraphCanvas::default();
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let mut evaluator = Evaluator::default();
        let mut evaluation = evaluator.evaluate(&project.graph, &|| false);
        assert!(evaluation.outputs[&id].is_err());

        evaluation.cancelled = true;
        let report = diagnose(&project.graph, &evaluation);
        let paint = render(&ctx, &mut canvas, &mut project, &evaluation, &report, false);
        assert!(
            !paint
                .circles
                .iter()
                .any(|(fill, r, _)| { *fill == crate::theme::error() && (*r - 5.5).abs() < 0.01 })
        );

        project.graph.node_mut(id).unwrap().off = true;
        let evaluation = evaluator.evaluate(&project.graph, &|| false);
        let report = diagnose(&project.graph, &evaluation);
        let paint = render(&ctx, &mut canvas, &mut project, &evaluation, &report, false);
        assert!(failure(&report, id).is_none());
        assert!(
            !paint
                .circles
                .iter()
                .any(|(fill, r, _)| { *fill == crate::theme::error() && (*r - 5.5).abs() < 0.01 })
        );
    }
}
