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

// UI-only translations. These are not node registration names or project IDs.
#[derive(Clone, Copy, Debug)]
enum TextKey {
    Title,
    Empty,
    Remove,
    MoveDown,
    MoveUp,
    Range,
    Integer,
    Real,
    SharedValues,
}

impl TextKey {
    const fn pair(self) -> (&'static str, &'static str) {
        match self {
            Self::Title => ("操作盤", "Control Panel"),
            Self::Empty => (
                "操作盤に登録された数値はありません。数値ノードを選び「操作盤に出す」を押してください。",
                "No numbers are registered. Select a Number node and add it to the Control Panel.",
            ),
            Self::Remove => ("操作盤から外す", "Remove from Control Panel"),
            Self::MoveDown => ("下へ移動", "Move down"),
            Self::MoveUp => ("上へ移動", "Move up"),
            Self::Range => ("範囲", "Range"),
            Self::Integer => ("整数", "Integer"),
            Self::Real => ("実数", "Real"),
            Self::SharedValues => (
                "値は元の数値ノードと共通です。並び順と表示は作品に保存されます。",
                "Values are shared with the original Number nodes. Order and visibility are saved in the project.",
            ),
        }
    }

    fn bilingual(self) -> String {
        let (ja, en) = self.pair();
        format!("{ja} ({en})")
    }
}

pub(crate) const EMPTY_MESSAGE: &str = TextKey::Empty.pair().0;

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
    format!(
        "{}: {} 〜 {} · {}",
        TextKey::Range.bilingual(),
        row.spec.min,
        row.spec.max,
        if row.spec.integer {
            TextKey::Integer.bilingual()
        } else {
            TextKey::Real.bilingual()
        }
    )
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
        egui::Window::new(TextKey::Title.bilingual())
            .id(egui::Id::new("operation_control_panel"))
            .open(&mut open)
            .default_width(430.)
            .default_height(360.)
            .min_width(300.)
            .resizable(true)
            .show(ctx, |ui| {
                if rows.is_empty() {
                    ui.add_space(6.);
                    for line in [EMPTY_MESSAGE, TextKey::Empty.pair().1] {
                        ui.add(egui::Label::new(theme::small(line)).wrap());
                    }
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
                                        .on_hover_text(TextKey::Remove.bilingual())
                                        .clicked()
                                    {
                                        pending = Some(Pending::Remove(row.id));
                                    }
                                    if ui
                                        .add_enabled(
                                            index + 1 < rows.len(),
                                            egui::Button::new("↓").small(),
                                        )
                                        .on_hover_text(TextKey::MoveDown.bilingual())
                                        .clicked()
                                    {
                                        pending = Some(Pending::Move(row.id, 1));
                                    }
                                    if ui
                                        .add_enabled(index > 0, egui::Button::new("↑").small())
                                        .on_hover_text(TextKey::MoveUp.bilingual())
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
                let (ja, en) = TextKey::SharedValues.pair();
                for line in [ja, en] {
                    ui.add(egui::Label::new(theme::small(line)).wrap());
                }
            });
        self.open = open;
        match pending {
            Some(Pending::Move(id, offset)) => {
                project.move_control(id, offset);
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
    fn control_panel_translation_keys_are_complete() {
        for key in [
            TextKey::Title,
            TextKey::Empty,
            TextKey::Remove,
            TextKey::MoveDown,
            TextKey::MoveUp,
            TextKey::Range,
            TextKey::Integer,
            TextKey::Real,
            TextKey::SharedValues,
        ] {
            let (ja, en) = key.pair();
            assert!(ja.chars().any(|ch| !ch.is_ascii()), "{key:?}: JA missing");
            assert!(
                en.chars().any(|ch| ch.is_ascii_alphabetic()),
                "{key:?}: EN missing"
            );
            assert!(!ja.contains('\u{fffd}') && !en.contains('\u{fffd}'));
        }
        assert_eq!(TextKey::Title.bilingual(), "操作盤 (Control Panel)");
    }

    #[test]
    fn range_translation_distinguishes_integer_and_real_values() {
        let (project, _, _) = marked_project();
        let mut row = control_rows(&project).remove(0);
        row.spec.integer = false;
        assert!(range_text(&row).contains("実数 (Real)"));
        row.spec.integer = true;
        assert!(range_text(&row).contains("整数 (Integer)"));
        assert!(range_text(&row).starts_with("範囲 (Range): "));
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
