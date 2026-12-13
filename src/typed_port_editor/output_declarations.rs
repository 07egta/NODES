//! Read-only declaration cards; the XYZ wiring controls retain their own contract.

use eframe::egui;
use nodes::model::{Node, NodeId};
use nodes::multi_port::{OutputPort, PortProject, PortRef, declared_outputs};
use std::collections::HashSet;

const MAX_CARDS: usize = 256;
pub(super) const TITLE: &str = "宣言順の出力一覧（表示のみ）";

pub(super) fn show(ui: &mut egui::Ui, doc: &PortProject, matches_filter: &impl Fn(&Node) -> bool) {
    egui::CollapsingHeader::new(TITLE)
        .default_open(false)
        .show(ui, |ui| show_cards(ui, doc, matches_filter));
}

pub(super) fn show_cards(
    ui: &mut egui::Ui,
    doc: &PortProject,
    matches_filter: &impl Fn(&Node) -> bool,
) {
    let mut cards = doc
        .project
        .graph
        .nodes
        .iter()
        .filter(|n| matches_filter(n))
        .filter_map(|node| {
            let ports = declared_outputs(node.kind);
            (ports.len() > 1).then_some((node, ports))
        })
        .peekable();
    if cards.peek().is_none() {
        ui.label("該当する複数出力ノードはありません。");
        return;
    }
    let connected: HashSet<_> = doc.wires.iter().map(|wire| wire.from).collect();
    for (index, (node, ports)) in cards.enumerate() {
        if index == MAX_CARDS {
            ui.label("複数出力ノードの表示は最大256件です。絞り込んで確認してください。");
            break;
        }
        show_card(
            ui,
            node.id,
            &format!("#{} {}", node.id, node.name),
            &ports,
            &connected,
        );
    }
}

fn show_card(
    ui: &mut egui::Ui,
    node: NodeId,
    title: &str,
    ports: &[OutputPort],
    connected: &HashSet<PortRef>,
) {
    ui.separator();
    ui.add(egui::Label::new(egui::RichText::new(title).strong()).wrap());
    // Preserve declaration order, including the primary and unwired outputs.
    // Never sort by the label, numeric ID, type, or connection state.
    for port in ports {
        let state = if connected.contains(&PortRef {
            node,
            port: port.id,
        }) {
            "接続済み"
        } else {
            "未接続"
        };
        let label = format!("{} · {} · {state}", port.label, port.kind.label());
        ui.add(egui::Label::new(label).wrap());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::{DataType, Graph, NodeKind};
    use nodes::multi_port::{DISPATCH_B_PORT, Z_PORT};
    use nodes::persistence::Project;

    fn paint(width: f32, draw: impl Fn(&mut egui::Ui)) -> egui::FullOutput {
        let ctx = egui::Context::default();
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 1000.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| draw(ui));
            },
        )
    }

    fn find_row(frame: &egui::FullOutput, expected: &str) -> Option<(egui::Pos2, usize)> {
        fn find(
            shape: &egui::Shape,
            clip: egui::Rect,
            expected: &str,
        ) -> Option<(egui::Pos2, usize)> {
            match shape {
                egui::Shape::Text(t)
                    if t.galley.text() == expected
                        && !t.galley.elided
                        && clip.contains(t.pos)
                        && clip.contains(t.pos + t.galley.size()) =>
                {
                    Some((t.pos + t.galley.size() * 0.5, t.galley.rows.len()))
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, clip, expected)),
                _ => None,
            }
        }
        frame
            .shapes
            .iter()
            .find_map(|s| find(&s.shape, s.clip_rect, expected))
    }

    fn visible_row(frame: &egui::FullOutput, expected: &str) -> (egui::Pos2, usize) {
        find_row(frame, expected).unwrap_or_else(|| panic!("missing or clipped row: {expected}"))
    }

    fn assert_order(frame: &egui::FullOutput, expected: &[&str]) {
        let positions: Vec<_> = expected
            .iter()
            .map(|label| visible_row(frame, label).0.y)
            .collect();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn real_declarations_preserve_order_and_unwired_ports_at_two_widths() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let dispatch = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let add = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let mut doc = PortProject::from_legacy(Project::new("display fixture", graph)).unwrap();
        doc.connect(
            PortRef {
                node: point,
                port: Z_PORT,
            },
            add,
            "a",
        )
        .unwrap();
        doc.connect(
            PortRef {
                node: dispatch,
                port: DISPATCH_B_PORT,
            },
            add,
            "b",
        )
        .unwrap();
        let before = doc.encode().unwrap();

        for width in [320., 720.] {
            let frame = paint(width, |ui| show_cards(ui, &doc, &|_| true));
            assert_order(
                &frame,
                &[
                    "Result · 点 · 未接続",
                    "X · 数値 · 未接続",
                    "Y · 数値 · 未接続",
                    "Z · 数値 · 接続済み",
                    "A · データ · 未接続",
                    "B · データ · 接続済み",
                ],
            );
            let filtered = paint(width, |ui| show_cards(ui, &doc, &|n| n.id == dispatch));
            assert_order(&filtered, &["A · データ · 未接続", "B · データ · 接続済み"]);
            assert!(find_row(&filtered, "Y · 数値 · 未接続").is_none());
            assert_eq!(doc.encode().unwrap(), before);
        }
    }

    #[test]
    fn nonmonotonic_ids_and_long_labels_wrap_without_elision_or_reordering() {
        const LONG: &str = "長い出力名 very long declared output name with several words";
        let ports = [
            OutputPort {
                id: 91,
                label: LONG,
                kind: DataType::Mesh,
            },
            OutputPort {
                id: 2,
                label: "Alpha",
                kind: DataType::Number,
            },
            OutputPort {
                id: 17,
                label: "Middle",
                kind: DataType::Curve,
            },
        ];
        let connected = HashSet::from([PortRef { node: 5, port: 2 }]);
        let long = format!("{LONG} · メッシュ · 未接続");
        for width in [240., 720.] {
            let frame = paint(width, |ui| show_card(ui, 5, "fixture", &ports, &connected));
            assert_order(
                &frame,
                &[&long, "Alpha · 数値 · 接続済み", "Middle · 曲線 · 未接続"],
            );
            if width == 240. {
                assert!(visible_row(&frame, &long).1 > 1);
            }
        }
    }
    #[test]
    fn disclosure_reveals_filtered_declarations_without_editing() {
        let mut graph = Graph::default();
        let dispatch = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let doc = PortProject::from_legacy(Project::new("disclosure", graph)).unwrap();
        let before = doc.encode().unwrap();
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.);
        let paint = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(360., 700.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show(ui, &doc, &|node| node.id == dispatch);
                    });
                },
            )
        };
        let initial = paint(vec![]);
        let at = visible_row(&initial, "宣言順の出力一覧（表示のみ）").0;
        assert!(find_row(&initial, "A · データ · 未接続").is_none());
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = paint(vec![egui::Event::PointerMoved(at), button(true)]);
        let _ = paint(vec![button(false)]);
        let opened = paint(vec![]);
        assert_order(&opened, &["A · データ · 未接続", "B · データ · 未接続"]);
        assert_eq!(doc.encode().unwrap(), before);
    }
}
