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
        ui.label(crate::theme::small("長いメッセージの一部を省略しています。"));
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
        ui.label(crate::theme::small("長いメッセージの一部を省略しています。"));
    }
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

    type PaintedCircle = (Color32, f32, Pos2);

    fn collect(shape: &Shape, text: &mut Vec<String>, colors: &mut Vec<PaintedCircle>) {
        match shape {
            Shape::Text(shape) => text.push(shape.galley.text().to_owned()),
            Shape::Circle(shape) => colors.push((shape.fill, shape.radius, shape.center)),
            Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, text, colors);
                }
            }
            _ => {}
        }
    }

    fn render(
        ctx: &egui::Context,
        canvas: &mut GraphCanvas,
        project: &mut Project,
        evaluation: &Evaluation,
        report: &DiagnosticReport,
        stale: bool,
    ) -> (Vec<String>, Vec<PaintedCircle>) {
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
        let mut labels = Vec::new();
        let mut colors = Vec::new();
        for shape in &frame.shapes {
            collect(&shape.shape, &mut labels, &mut colors);
        }
        (labels, colors)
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
            let (labels, colors) =
                render(&ctx, &mut canvas, &mut project, &failed, &report, stale);
            assert_eq!(labels.iter().any(|s| s == "×2"), !stale, "{labels:?}");
            let node = project.graph.node(a).unwrap();
            let corner = to_screen(
                node.position,
                canvas.last_rect.unwrap(),
                project.pan,
                project.zoom,
            ) + egui::vec2(node_size(node).x, 0.);
            let center = corner - egui::vec2(7.5, 7.5);
            assert_eq!(
                colors.iter().any(|(fill, radius, pos)| {
                    *fill == crate::theme::error()
                        && (*radius - 5.5).abs() < 0.01
                        && pos.distance(center) < 0.1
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
            let (labels, colors) = render(
                &ctx,
                &mut canvas,
                &mut project,
                &evaluation,
                &report,
                false,
            );
            assert!(!labels.iter().any(|s| s == "×2"), "{labels:?}");
            let red_badges = colors
                .iter()
                .filter(|(fill, radius, _)| {
                    *fill == crate::theme::error() && (*radius - 5.5).abs() < 0.01
                })
                .count();
            assert_eq!(red_badges, 1 - index);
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
        assert_eq!(
            preview("短文", MAX_MESSAGE_CHARS),
            ("短文".into(), false)
        );

        let ctx = egui::Context::default();
        let frame = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(950., 850.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show_fallback(ui, false, "長文テスト", &raw);
                });
            },
        );
        let mut labels = Vec::new();
        let mut colors = Vec::new();
        for shape in &frame.shapes {
            collect(&shape.shape, &mut labels, &mut colors);
        }
        assert!(labels.iter().any(|s| s.contains("一部を省略")));
        let message = labels.iter().find(|s| s.starts_with("原因:")).unwrap();
        assert!(message.chars().count() < MAX_MESSAGE_CHARS + 100);
        assert_eq!(raw.chars().count(), 10_000);
    }
}
