//! A small, graph-free panel for the Number nodes a finished model exposes.
//!
//! The panel never owns a second copy of a value: every edit writes the same
//! `params["value"]` that the Number node itself uses. Stale and non-Number
//! marks are skipped at display time, so opening or drawing the panel cannot
//! mutate the saved graph.
use crate::{app, persistence::Project, theme};
use eframe::egui::{self, RichText};
use nodes::model::{DataType, InputSpec, NodeId, NodeKind};
use std::collections::BTreeSet;

pub(crate) const EMPTY_MESSAGE: &str =
    "操作盤に登録された数値はありません。数値ノードを選び「操作盤に出す」を押してください。";

pub(crate) const PANEL_TITLE: &str = "操作盤（Control Panel）";
const RANGE_KIND_LABELS: [(&str, &str); 2] = [("実数", "Real"), ("整数", "Integer")];

fn range_kind_label(integer: bool) -> (&'static str, &'static str) {
    RANGE_KIND_LABELS[if integer { 1 } else { 0 }]
}

#[derive(Default)]
pub struct ControlPanelWindow {
    pub open: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ControlRow {
    pub id: NodeId,
    pub name: String,
    pub value: f64,
    /// The Number's downstream contract when one exists, otherwise its own spec.
    pub spec: InputSpec,
}

/// The Number node's own `value` input supplies the display and editing range.
/// The fallback only guards a broken spec table; it is never expected in use.
pub(crate) fn number_spec() -> &'static InputSpec {
    static FALLBACK: InputSpec = InputSpec {
        key: "value",
        label: "値",
        kind: DataType::Number,
        default: Some(1.0),
        min: -1.0e6,
        max: 1.0e6,
        step: 0.1,
        integer: false,
    };
    NodeKind::Number.spec().inputs.first().unwrap_or(&FALLBACK)
}

/// Rows in saved order, with duplicate, missing and non-Number IDs skipped.
/// Each row uses the Number's agreed downstream contract when there is one.
pub(crate) fn control_rows(project: &Project) -> Vec<ControlRow> {
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    for &id in &project.controls {
        if !seen.insert(id) {
            continue;
        }
        let Some(node) = project.graph.node(id) else {
            continue;
        };
        if node.kind != NodeKind::Number {
            continue;
        }
        let spec = project
            .graph
            .number_control_spec(id)
            .unwrap_or_else(|| *number_spec());
        rows.push(ControlRow {
            id,
            name: display_name(&node.name, id),
            value: node
                .params
                .get("value")
                .copied()
                .unwrap_or_else(|| spec.default.unwrap_or(1.0)),
            spec,
        });
    }
    rows
}

/// Use the node's own name, falling back to an ID-bearing label for the default
/// "数値" name so several Number rows remain distinguishable.
pub(crate) fn display_name(name: &str, id: NodeId) -> String {
    let name = name.trim();
    if name.is_empty() || name == NodeKind::Number.spec().label {
        format!("数値 #{id:02}")
    } else {
        name.to_string()
    }
}

pub(crate) fn range_text(row: &ControlRow) -> String {
    // A non-integer-only range accepts both integral and fractional real values.
    let (ja, en) = range_kind_label(row.spec.integer);
    format!("範囲 {} 〜 {}（{ja} / {en}）", row.spec.min, row.spec.max)
}

/// Clamp to the Number's agreed downstream range and write its single canonical
/// value key. Returns whether the stored bits changed.
pub(crate) fn set_control_value(project: &mut Project, id: NodeId, value: f64) -> bool {
    // Copy the spec before borrowing the graph mutably below.
    let spec = project
        .graph
        .number_control_spec(id)
        .unwrap_or_else(|| *number_spec());
    if !value.is_finite() {
        return false;
    }
    let value = (if spec.integer { value.round() } else { value }).clamp(spec.min, spec.max);
    let Some(node) = project.graph.node_mut(id) else {
        return false;
    };
    if node.kind != NodeKind::Number {
        return false;
    }
    let previous = node
        .params
        .get("value")
        .copied()
        .unwrap_or_else(|| spec.default.unwrap_or(1.0));
    if previous.to_bits() == value.to_bits() {
        return false;
    }
    node.params.insert("value".into(), value);
    true
}

enum Pending {
    Move(NodeId, isize),
    Remove(NodeId),
}

impl ControlPanelWindow {
    pub fn show(&mut self, ctx: &egui::Context, project: &mut Project) {
        if !self.open {
            return;
        }
        let rows = control_rows(project);
        let mut open = self.open;
        let mut pending = None;
        crate::panel_layout::FloatingPanel::Control
            .window(ctx)
            .open(&mut open)
            .show(ctx, |ui| {
                if rows.is_empty() {
                    ui.add_space(6.);
                    ui.label(theme::small(EMPTY_MESSAGE));
                    return;
                }
                for (index, row) in rows.iter().enumerate() {
                    ui.push_id(("operation_control_row", row.id), |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&row.name).strong().size(13.));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .small_button("×")
                                        .on_hover_text("操作盤から外す")
                                        .clicked()
                                    {
                                        pending = Some(Pending::Remove(row.id));
                                    }
                                    if ui
                                        .add_enabled(
                                            index + 1 < rows.len(),
                                            egui::Button::new("↓").small(),
                                        )
                                        .on_hover_text("下へ移動")
                                        .clicked()
                                    {
                                        pending = Some(Pending::Move(row.id, 1));
                                    }
                                    if ui
                                        .add_enabled(index > 0, egui::Button::new("↑").small())
                                        .on_hover_text("上へ移動")
                                        .clicked()
                                    {
                                        pending = Some(Pending::Move(row.id, -1));
                                    }
                                },
                            );
                        });
                        ui.horizontal(|ui| {
                            let mut value = row.value;
                            let before = value.to_bits();
                            let response = app::parameter_editor(ui, &mut value, &row.spec);
                            if response.changed() || value.to_bits() != before {
                                set_control_value(project, row.id, value);
                            }
                        });
                        ui.add(egui::Label::new(theme::small(range_text(row))).wrap());
                    });
                    ui.separator();
                }
                ui.label(theme::small(
                    "値は元の数値ノードと同じものです。並び順と表示は作品に保存されます。",
                ));
            });
        self.open = open;
        match pending {
            Some(Pending::Move(id, offset)) => {
                project.move_visible_control(id, offset);
            }
            Some(Pending::Remove(id)) => {
                project.remove_control(id);
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::Graph;

    fn marked_project() -> (Project, NodeId, NodeId) {
        let mut graph = Graph::default();
        let first = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let second = graph.add(NodeKind::Number, [0., 120.]).unwrap();
        graph.node_mut(second).unwrap().name = "高さ".into();
        graph
            .node_mut(first)
            .unwrap()
            .params
            .insert("value".into(), 42.);
        let mut project = Project::new("操作盤", graph);
        project.controls = vec![second, first, second];
        (project, first, second)
    }

    #[test]
    fn rows_follow_saved_order_once_and_skip_stale_or_non_number_ids() {
        let (mut project, first, second) = marked_project();
        let add = project.graph.add(NodeKind::Add, [0., 240.]).unwrap();
        project.controls.push(999_999);
        project.controls.push(add);
        let rows = control_rows(&project);
        assert_eq!(
            rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            vec![second, first]
        );
        assert_eq!(rows[0].name, "高さ");
        assert_eq!(rows[1].name, format!("数値 #{first:02}"));
    }

    #[test]
    fn control_reorder_arrows_move_between_visible_rows_across_hidden_marks() {
        let mut graph = Graph::default();
        let width = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let height = graph.add(NodeKind::Number, [0., 120.]).unwrap();
        let ignored = graph.add(NodeKind::Add, [0., 240.]).unwrap();
        let deleted = graph.add(NodeKind::Number, [0., 360.]).unwrap();
        graph.remove(deleted);
        graph.node_mut(width).unwrap().name = "幅".into();
        graph.node_mut(height).unwrap().name = "高さ".into();
        let before_graph = graph.clone();
        let mut project = Project::new("操作盤", graph);
        let original = vec![width, deleted, ignored, height];
        project.controls.clone_from(&original);
        project.validate().unwrap();
        let roundtrip = nodes::persistence::decode_project(
            &nodes::persistence::encode_normal_copy(&project).unwrap(),
        )
        .unwrap();
        assert_eq!(roundtrip.controls, original);

        fn find_text(output: &egui::FullOutput, label: &str) -> Vec<egui::Pos2> {
            fn visit(shape: &egui::Shape, label: &str, out: &mut Vec<egui::Pos2>) {
                match shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        out.push(text.pos + text.galley.size() * 0.5);
                    }
                    egui::Shape::Vec(items) => {
                        for item in items {
                            visit(item, label, out);
                        }
                    }
                    _ => {}
                }
            }
            output
                .shapes
                .iter()
                .flat_map(|shape| {
                    let mut centers = Vec::new();
                    visit(&shape.shape, label, &mut centers);
                    centers
                        .into_iter()
                        .filter(move |&pos| shape.clip_rect.contains(pos))
                })
                .collect()
        }

        let ctx = egui::Context::default();
        let time = std::cell::Cell::new(0.0);
        let mut window = ControlPanelWindow { open: true };
        let frame = |window: &mut ControlPanelWindow, project: &mut Project, events| {
            time.set(time.get() + 0.2);
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 900.0),
                    )),
                    time: Some(time.get()),
                    events,
                    ..Default::default()
                },
                |ctx| window.show(ctx, project),
            )
        };
        let click = |window: &mut ControlPanelWindow, project: &mut Project, row, arrow| {
            let _ = frame(window, project, vec![]);
            let output = frame(window, project, vec![]);
            let y = find_text(&output, row)[0].y;
            let arrow = find_text(&output, arrow)
                .into_iter()
                .min_by(|a, b| (a.y - y).abs().total_cmp(&(b.y - y).abs()))
                .expect("visible row arrow");
            for pressed in [true, false] {
                let _ = frame(
                    window,
                    project,
                    vec![
                        egui::Event::PointerMoved(arrow),
                        egui::Event::PointerButton {
                            pos: arrow,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };

        click(&mut window, &mut project, "幅", "↓");
        assert_eq!(
            project.controls,
            vec![height, deleted, ignored, width],
            "Control Panel Down did not move the visible row"
        );
        let drawn = frame(&mut window, &mut project, vec![]);
        assert!(find_text(&drawn, "高さ")[0].y < find_text(&drawn, "幅")[0].y);
        assert_eq!(project.graph, before_graph);

        click(&mut window, &mut project, "幅", "↑");
        assert_eq!(project.controls, original);
        let drawn = frame(&mut window, &mut project, vec![]);
        assert!(find_text(&drawn, "幅")[0].y < find_text(&drawn, "高さ")[0].y);
        assert_eq!(project.graph, before_graph);
    }

    #[test]
    fn editing_a_row_writes_the_nodes_own_value() {
        let (mut project, first, _) = marked_project();
        assert!(set_control_value(&mut project, first, 7.5));
        assert_eq!(project.graph.node(first).unwrap().params["value"], 7.5);
        assert!(!set_control_value(&mut project, first, 7.5));
    }

    #[test]
    fn row_and_edit_follow_the_downstream_wall_contract() {
        let mut graph = Graph::default();
        let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let shell = graph.add(NodeKind::BioCoiledShell, [260., 0.]).unwrap();
        graph.connect(number, shell, "wall").unwrap();
        let mut project = Project::new("肉厚", graph);
        project.controls = vec![number];

        let rows = control_rows(&project);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].spec.min, rows[0].spec.max), (0.05, 0.8));
        assert_eq!(rows[0].spec.step, 0.01);
        assert!(!rows[0].spec.integer);

        assert!(set_control_value(&mut project, number, 102.7));
        let node = project.graph.node(number).unwrap();
        assert_eq!(node.params["value"], 0.8);
        assert!(!node.params.contains_key("wall"));
    }

    #[test]
    fn editing_clamps_to_the_number_range_and_rejects_non_finite_values() {
        let (mut project, first, _) = marked_project();
        let spec = number_spec();
        assert!(set_control_value(&mut project, first, spec.max + 10.));
        assert_eq!(project.graph.node(first).unwrap().params["value"], spec.max);
        assert!(!set_control_value(&mut project, first, f64::NAN));
        assert_eq!(project.graph.node(first).unwrap().params["value"], spec.max);
    }

    #[test]
    fn numeric_range_translations_cover_both_kinds_without_calling_reals_decimals() {
        assert_eq!(range_kind_label(false), ("実数", "Real"));
        assert_eq!(range_kind_label(true), ("整数", "Integer"));
        let (project, _, _) = marked_project();
        let mut row = control_rows(&project).remove(0);
        row.spec.min = -2.0;
        row.spec.max = 3.0;
        row.spec.integer = false;
        assert_eq!(range_text(&row), "範囲 -2 〜 3（実数 / Real）");
        row.spec.integer = true;
        assert_eq!(range_text(&row), "範囲 -2 〜 3（整数 / Integer）");
        assert_eq!(PANEL_TITLE, "操作盤（Control Panel）");
    }

    #[test]
    fn empty_panel_reports_the_japanese_empty_state() {
        let project = Project::new("空", Graph::default());
        assert!(control_rows(&project).is_empty());
        assert!(EMPTY_MESSAGE.contains("操作盤に登録された数値はありません"));
    }

    #[test]
    fn window_draws_without_editing_the_project() {
        let (mut project, _, _) = marked_project();
        let before = project.clone();
        let mut window = ControlPanelWindow { open: true };
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            window.show(ctx, &mut project);
        });
        assert_eq!(project, before);
    }
}
