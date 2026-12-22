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
            .vscroll(true)
            .open(&mut open)
            .show(ctx, |ui| {
                if rows.is_empty() {
                    ui.add_space(6.);
                    ui.label(theme::small(EMPTY_MESSAGE));
                    return;
                }
                let may_reveal_keyboard_focus = ui.input(|input| {
                    input.focused
                        && !input.pointer.any_down()
                        && !input.pointer.any_pressed()
                        && !input.pointer.any_released()
                        && input.raw_scroll_delta.y == 0.0
                });
                let mut keyboard_rows = Vec::new();
                for (index, row) in rows.iter().enumerate() {
                    let row_scope = ui.push_id(("operation_control_row", row.id), |ui| {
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
                    if may_reveal_keyboard_focus {
                        keyboard_rows.push(row_scope.response.rect);
                    }
                    ui.separator();
                }
                ui.label(theme::small(
                    "値は元の数値ノードと同じものです。並び順と表示は作品に保存されます。",
                ));
                // Resolve the actual focused widget after Tab/Shift+Tab have
                // registered the rows. A composite slider response may only
                // retain the track ID, not its separate numeric text field.
                if may_reveal_keyboard_focus
                    && let Some(id) = ctx.memory(|memory| memory.focused())
                    && let Some(focused) = ctx.read_response(id)
                    && focused.enabled()
                    && focused.gained_focus()
                    && focused.layer_id == ui.layer_id()
                    && let Some(row) = keyboard_rows
                        .iter()
                        .find(|row| row.contains(focused.rect.center()))
                {
                    let clip = ui.clip_rect();
                    let target = if row.height() <= clip.height() {
                        *row
                    } else {
                        focused.rect
                    };
                    if target.top() < clip.top() || target.bottom() > clip.bottom() {
                        ui.scroll_to_rect_animation(
                            target,
                            None,
                            egui::style::ScrollAnimation::none(),
                        );
                    }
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
    fn tab_reveals_controls_without_wheeling_or_editing() {
        use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, Shape, Vec2};

        fn painted(frame: &egui::FullOutput, label: &str) -> Option<Pos2> {
            fn find(shape: &Shape, clip: Rect, label: &str) -> Option<Pos2> {
                match shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        let pos = t.visual_bounding_rect().center();
                        clip.contains(pos).then_some(pos)
                    }
                    Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, clip, label)),
                    _ => None,
                }
            }
            frame
                .shapes
                .iter()
                .find_map(|shape| find(&shape.shape, shape.clip_rect, label))
        }

        let mut graph = Graph::default();
        let mut controls = Vec::new();
        for index in 1..=12 {
            let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
            let n = graph.node_mut(id).unwrap();
            n.name = format!("寸法{index:02}");
            n.params.insert("value".into(), 10. + f64::from(index));
            controls.push(id);
        }
        let mut project = Project::new("操作盤をキーボードで操作", graph);
        project.controls = controls;
        let before = project.clone();
        let mut window = ControlPanelWindow { open: true };
        let ctx = egui::Context::default();
        ctx.style_mut(|s| s.animation_time = 0.);
        let mut time = 0.;
        let mut frame = |events, modifiers| {
            time += 1. / 60.;
            ctx.run(
                RawInput {
                    focused: true,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(580., 360.))),
                    time: Some(time),
                    events,
                    modifiers,
                    ..Default::default()
                },
                |ctx| window.show(ctx, &mut project),
            )
        };
        let key = |pressed, modifiers| Event::Key {
            key: Key::Tab,
            physical_key: Some(Key::Tab),
            pressed,
            repeat: false,
            modifiers,
        };
        let _ = frame(Vec::new(), Modifiers::NONE);
        let warm = frame(Vec::new(), Modifiers::NONE);
        assert!(painted(&warm, "寸法01").is_some());
        assert!(painted(&warm, "寸法12").is_none());
        let mut forward_focus = std::collections::HashSet::new();
        let mut reached_last = false;
        for _ in 0..115 {
            let _ = frame(vec![key(true, Modifiers::NONE)], Modifiers::NONE);
            let _ = frame(vec![key(false, Modifiers::NONE)], Modifiers::NONE);
            let output = frame(Vec::new(), Modifiers::NONE);
            if let Some(id) = ctx.memory(|m| m.focused()) {
                forward_focus.insert(id);
                let numeric_focus = ctx.read_response(id).is_some_and(|response| {
                    painted(&output, "22").is_some_and(|pos| response.interact_rect.contains(pos))
                });
                if numeric_focus
                    && painted(&output, "寸法12").is_some()
                    && painted(&output, "寸法01").is_none()
                {
                    reached_last = true;
                    break;
                }
            }
        }
        // Multiple actual focus IDs distinguish a clipped navigation bug
        // from failure to inject Tab into the window at all.
        assert!(
            forward_focus.len() > 5,
            "focus traversal did not enter the panel"
        );
        assert!(
            reached_last,
            "Tab traversed the controls but did not reveal the last row"
        );
        let mut reached_first = false;
        for _ in 0..115 {
            let _ = frame(vec![key(true, Modifiers::SHIFT)], Modifiers::SHIFT);
            let _ = frame(vec![key(false, Modifiers::SHIFT)], Modifiers::SHIFT);
            let output = frame(Vec::new(), Modifiers::NONE);
            let numeric_focus = ctx
                .memory(|m| m.focused())
                .and_then(|id| ctx.read_response(id))
                .is_some_and(|response| {
                    painted(&output, "11").is_some_and(|pos| response.interact_rect.contains(pos))
                });
            if numeric_focus
                && painted(&output, "寸法01").is_some()
                && painted(&output, "寸法12").is_none()
            {
                reached_first = true;
                break;
            }
        }
        assert!(reached_first, "Shift+Tab did not reveal the first row");
        assert_eq!(project, before, "keyboard focus must not edit the project");
    }

    #[test]
    fn wheel_reaches_the_last_named_control_in_a_compact_window() {
        use egui::{Event, Modifiers, MouseWheelUnit, Pos2, Rect, Shape, Vec2};

        fn visible(frame: &egui::FullOutput, label: &str) -> Option<Pos2> {
            fn find(shape: &Shape, clip: Rect, label: &str) -> Option<Pos2> {
                match shape {
                    Shape::Text(text) if text.galley.text() == label => {
                        let pos = text.visual_bounding_rect().center();
                        clip.contains(pos).then_some(pos)
                    }
                    Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, clip, label)),
                    _ => None,
                }
            }
            frame
                .shapes
                .iter()
                .find_map(|shape| find(&shape.shape, shape.clip_rect, label))
        }

        let mut graph = Graph::default();
        let mut controls = Vec::new();
        for index in 1..=12 {
            let id = graph.add(NodeKind::Number, [0., 0.]).unwrap();
            graph.node_mut(id).unwrap().name = format!("寸法{index:02}");
            controls.push(id);
        }
        let mut project = Project::new("小窓の操作盤", graph);
        project.controls = controls;
        let before = project.clone();
        let mut window = ControlPanelWindow { open: true };
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.);
        let mut time = 0.;
        let mut frame = |events| {
            time += 1. / 60.;
            ctx.run(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(580., 360.))),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| window.show(ctx, &mut project),
            )
        };
        let _ = frame(vec![]);
        let before_wheel = frame(vec![]);
        let at = visible(&before_wheel, "寸法01").expect("first control is actually visible");
        assert!(
            visible(&before_wheel, "寸法12").is_none(),
            "the last row must be clipped before scrolling"
        );
        let _ = frame(vec![Event::PointerMoved(at)]);
        let mut after_wheel = frame(vec![Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: Vec2::new(0., -1500.),
            modifiers: Modifiers::NONE,
        }]);
        for _ in 0..30 {
            if visible(&after_wheel, "寸法12").is_some() {
                break;
            }
            after_wheel = frame(vec![]);
        }
        assert!(
            visible(&after_wheel, "寸法12").is_some(),
            "wheel could not reach the last registered control"
        );
        assert_eq!(project, before, "scrolling must not edit a control");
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
