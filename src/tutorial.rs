//! Offline beginner exercise: build, transform, and export a simple shape.
//! Progress follows the actual connected graph, not counts or parameter hashes.

use crate::theme::CompactButton as _;
use crate::{theme, ui_polish};
use eframe::egui::{self, RichText};
use nodes::engine::Evaluation;
use nodes::model::{Graph, Node, NodeId, NodeKind, Value};
use std::collections::BTreeSet;

const SETTING_KEY: &str = "tutorial";

const STEPS: [(&str, &str); 5] = [
    (
        "箱を作ろう",
        "空いている所で Tab を押し、「箱」または box を検索して追加します。右の 3D 画面に形が出ます。",
    ),
    (
        "移動につなごう",
        "箱を選び「つないで追加」または Ctrl+Shift+K。「移動」を検索して Enter でつながります。丸から丸へのドラッグでも接続できます。",
    ),
    (
        "位置を変えてみよう",
        "移動を選び、右の設定で X を 20 など 0 以外に変えます。Ctrl+Z で戻せます。",
    ),
    (
        "完成形を指定しよう",
        "移動を選び Ctrl+Shift+K で「出力」を検索して Enter。移動の右の丸から出力の「形状」にドラッグしても接続できます。",
    ),
    (
        "STL に書き出そう",
        "計算が終わったら書き出し画面で形状を確認し、STL の保存先を選びます。ファイルが作成されたらこの実習は完了です。",
    ),
];

const STEPS_EN: [(&str, &str); 5] = [
    (
        "Create a box",
        "Press Tab in an empty area, search for box and add it.",
    ),
    (
        "Connect a Move node",
        "Select the box and use Ctrl+Shift+K, or drag its output to Move.",
    ),
    (
        "Change its position",
        "Set X on Move to 20 or another nonzero value. Ctrl+Z undoes the edit.",
    ),
    (
        "Choose the final shape",
        "Connect Move to the geometry input of Output.",
    ),
    (
        "Export an STL",
        "Open the export panel, check the result and choose an STL destination.",
    ),
];

const GEOMETRY_STEPS: [(&str, &str); 7] = [
    (
        "点を作ろう",
        "「点」を追加し、X・Y・Z のどれかを変更して3Dビューを確認します。",
    ),
    (
        "曲線を作ろう",
        "「円」を追加し、半径を変えて曲線を確認します。",
    ),
    (
        "曲面を作ろう",
        "「平面曲面」を追加します。幅または奥行を変えて数学曲面を確認します。",
    ),
    (
        "閉じた形にしよう",
        "円の出力を「押し出し」の断面に接続します。表示される立体メッシュを確認します。",
    ),
    (
        "数値で設計を制御しよう",
        "「数値」を追加して値を25にし、押し出しの高さに接続します。",
    ),
    (
        "完成形を指定しよう",
        "押し出しの出力を「出力」の形状入力につなぎます。",
    ),
    (
        "STL に書き出そう",
        "計算結果を確認して STL として保存します。失敗した場合は設定や接続を見直してください。",
    ),
];

const GEOMETRY_STEPS_EN: [(&str, &str); 7] = [
    (
        "Create a point",
        "Add Point, change X, Y or Z, then inspect the 3D view.",
    ),
    (
        "Create a curve",
        "Add Circle, change the radius and inspect the curve.",
    ),
    (
        "Create a surface",
        "Add Plane Surface, change its width or depth and inspect it.",
    ),
    (
        "Make a closed shape",
        "Connect Circle to the section input of Extrude and inspect the mesh.",
    ),
    (
        "Control the design with a parameter",
        "Add Number, set its value to 25 and connect it to Extrude height.",
    ),
    (
        "Choose the final shape",
        "Connect Extrude to the geometry input of Output.",
    ),
    (
        "Export an STL",
        "Inspect the evaluated result and save it as STL. Check the connection or settings if export fails.",
    ),
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Lesson {
    #[default]
    Box,
    Geometry,
}

fn translated(english: bool, ja: &'static str, en: &'static str) -> &'static str {
    if english { en } else { ja }
}

/// The first unmet milestone on a single Box -> Move -> Output chain.
/// Undo, disconnection and deletion immediately move progress backwards.
fn practice_progress(graph: &Graph) -> (usize, Vec<NodeId>) {
    let boxes: BTreeSet<NodeId> = graph
        .nodes
        .iter()
        .filter(|node| node.kind == NodeKind::Box && !node.off)
        .map(|node| node.id)
        .collect();
    if boxes.is_empty() {
        return (0, Vec::new());
    }
    let mut connected = false;
    let mut moved = BTreeSet::new();
    for node in &graph.nodes {
        if node.kind != NodeKind::Move
            || node.off
            || !node
                .inputs
                .get("geometry")
                .is_some_and(|id| boxes.contains(id))
        {
            continue;
        }
        connected = true;
        if !node.inputs.contains_key("x")
            && node
                .params
                .get("x")
                .is_some_and(|x| x.is_finite() && *x != 0.)
        {
            moved.insert(node.id);
        }
    }
    if !connected {
        return (1, Vec::new());
    }
    if moved.is_empty() {
        return (2, Vec::new());
    }
    let outputs: Vec<_> = graph
        .nodes
        .iter()
        .filter(|node| {
            node.kind == NodeKind::Output
                && !node.off
                && node
                    .inputs
                    .get("geometry")
                    .is_some_and(|id| moved.contains(id))
        })
        .map(|node| node.id)
        .collect();
    (if outputs.is_empty() { 3 } else { 4 }, outputs)
}

/// An editable, locally changed numeric input, not just a node with defaults.
fn edited_parameter(node: &Node, keys: &[&str]) -> bool {
    node.baked.is_none()
        && node.kind.spec().inputs.iter().any(|input| {
            keys.contains(&input.key)
                && !node.inputs.contains_key(input.key)
                && input.default.is_some_and(|default| {
                    node.params.get(input.key).is_some_and(|value| {
                        value.is_finite()
                            && *value >= input.min
                            && *value <= input.max
                            && *value != default
                    })
                })
        })
}

/// Check enabled nodes, their actual connected sources, and fresh evaluated values.
/// With no evaluation, structural progress is only a hint; export stays disabled.
fn geometry_progress(graph: &Graph, evaluation: Option<&Evaluation>) -> (usize, Vec<NodeId>) {
    use nodes::model::DataType;

    let valid = |id: NodeId, expected: DataType| {
        evaluation.is_none_or(|e| {
            !e.cancelled
                && e.outputs
                    .get(&id)
                    .and_then(|result| result.as_ref().ok())
                    .is_some_and(|tree| {
                        tree.branches.values().flatten().any(|value| {
                            value.kind() == expected
                                && !matches!(value, Value::Mesh(mesh) if mesh.triangles.is_empty())
                        })
                    })
        })
    };
    let ids = |kind, expected, keys: &[&str]| -> BTreeSet<NodeId> {
        graph
            .nodes
            .iter()
            .filter(|n| {
                !n.off && n.kind == kind && edited_parameter(n, keys) && valid(n.id, expected)
            })
            .map(|n| n.id)
            .collect()
    };
    if ids(NodeKind::Point, DataType::Point, &["x", "y", "z"]).is_empty() {
        return (0, Vec::new());
    }
    let circles = ids(NodeKind::Circle, DataType::Curve, &["radius"]);
    if circles.is_empty() {
        return (1, Vec::new());
    }
    if ids(
        NodeKind::PlaneSurface,
        DataType::Surface,
        &["width", "depth"],
    )
    .is_empty()
    {
        return (2, Vec::new());
    }
    let number_ids = ids(NodeKind::Number, DataType::Number, &["value"]);
    let numbers: BTreeSet<_> = graph
        .nodes
        .iter()
        .filter(|node| {
            number_ids.contains(&node.id)
                && !node.inputs.contains_key("value")
                && node.params.get("value").is_some_and(|value| {
                    value.is_finite() && *value >= 0.1 && *value <= 2000.0 && *value != 1.0
                })
        })
        .map(|node| node.id)
        .collect();
    let mut extruded = false;
    let mut parameterized = BTreeSet::new();
    for node in &graph.nodes {
        if node.off
            || node.baked.is_some()
            || node.kind != NodeKind::Extrude
            || !node
                .inputs
                .get("curve")
                .is_some_and(|id| circles.contains(id))
            || !valid(node.id, DataType::Mesh)
        {
            continue;
        }
        extruded = true;
        if node
            .inputs
            .get("height")
            .is_some_and(|id| numbers.contains(id))
        {
            parameterized.insert(node.id);
        }
    }
    if !extruded {
        return (3, Vec::new());
    }
    if parameterized.is_empty() {
        return (4, Vec::new());
    }
    let outputs: Vec<_> = graph
        .nodes
        .iter()
        .filter(|node| {
            !node.off
                && node.baked.is_none()
                && node.kind == NodeKind::Output
                && node
                    .inputs
                    .get("geometry")
                    .is_some_and(|id| parameterized.contains(id))
                && valid(node.id, DataType::Mesh)
        })
        .map(|node| node.id)
        .collect();
    (if outputs.is_empty() { 5 } else { 6 }, outputs)
}

fn has_evaluated_mesh(evaluation: &Evaluation, outputs: &[NodeId]) -> bool {
    !evaluation.cancelled
        && outputs.iter().any(|id| {
            evaluation
                .outputs
                .get(id)
                .and_then(|result| result.as_ref().ok())
                .is_some_and(|tree| {
                    tree.branches.values().flatten().any(
                        |value| matches!(value, Value::Mesh(mesh) if !mesh.triangles.is_empty()),
                    )
                })
        })
}

pub enum Action {
    Examples,
    NewPractice,
    ExportStl,
}

#[derive(Default)]
pub struct Tutorial {
    active: bool,
    practice_started: bool,
    exported: bool,
    lesson: Lesson,
    english: bool,
    language_error: Option<String>,
}

impl Tutorial {
    /// Active on the first launch only (and never when a file or screenshot was requested).
    pub fn first_run_from(allowed: bool, settings: &ui_polish::SettingsSnapshot) -> Self {
        let done = settings.get(SETTING_KEY).is_some_and(|v| v == "done");
        Self {
            active: allowed && !done,
            english: settings.get("tutorial_language").as_deref() == Some("en"),
            ..Self::default()
        }
    }

    pub fn start(&mut self) {
        self.active = true;
        self.project_changed();
    }

    /// A different document cannot satisfy milestones in an earlier exercise.
    pub fn project_changed(&mut self) {
        self.practice_started = false;
        self.exported = false;
    }

    fn observe_graph(&mut self, graph: &Graph) -> Option<usize> {
        if !self.active {
            return None;
        }
        if graph.nodes.is_empty() {
            self.practice_started = true;
        }
        self.practice_started.then(|| match self.lesson {
            Lesson::Box => practice_progress(graph).0,
            Lesson::Geometry => geometry_progress(graph, None).0,
        })
    }

    /// Called only after the exporter has successfully written an explicit Output STL.
    pub fn record_stl_export(&mut self, graph: &Graph, evaluation: &Evaluation) {
        if !self.active || !self.practice_started || evaluation.cancelled {
            return;
        }
        let (_, outputs) = match self.lesson {
            Lesson::Box => practice_progress(graph),
            Lesson::Geometry => geometry_progress(graph, Some(evaluation)),
        };
        // A different output may also have been exported. Require actual triangles
        // from the exercise's own Output, not just a successful file notification.
        if has_evaluated_mesh(evaluation, &outputs) {
            self.exported = true;
        }
    }

    fn finish(&mut self) {
        self.active = false;
        // A failed write only means the guide may show again next time.
        let _ = ui_polish::save_setting_line(&format!("{SETTING_KEY}=done"));
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        graph: &Graph,
        evaluation: Option<&Evaluation>,
    ) -> Option<Action> {
        if !self.active {
            return None;
        }
        let evaluation = evaluation.filter(|e| !e.cancelled);
        let step = self.observe_graph(graph).map(|step| {
            if self.lesson == Lesson::Geometry {
                geometry_progress(graph, evaluation).0
            } else {
                step
            }
        });
        let mut action = None;
        let mut close = false;
        egui::Area::new(egui::Id::new("tutorial_card"))
            .anchor(egui::Align2::LEFT_BOTTOM, [16., -66.])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::panel_bg())
                    .stroke(egui::Stroke::new(1_f32, theme::card_border()))
                    .corner_radius(10)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.set_max_width(
                            300.0_f32.min((ctx.content_rect().width() - 48.0).max(120.0)),
                        );
                        egui::ScrollArea::vertical()
                            .id_salt("tutorial_scroll")
                            .max_height((ctx.content_rect().height() - 118.0).max(80.0))
                            .show(ui, |ui| {
                                let mut english = self.english;
                                ui.horizontal_wrapped(|ui| {
                                    ui.selectable_value(&mut english, false, "日本語");
                                    ui.selectable_value(&mut english, true, "English");
                                });
                                if english != self.english {
                                    match ui_polish::save_setting_line(if english {
                                        "tutorial_language=en"
                                    } else {
                                        "tutorial_language=ja"
                                    }) {
                                        Ok(()) => {
                                            self.english = english;
                                            self.language_error = None;
                                        }
                                        Err(error) => self.language_error = Some(error),
                                    }
                                }
                                if let Some(error) = &self.language_error {
                                    ui.label(RichText::new(error).color(theme::error()));
                                }
                                let english = self.english;
                                let tr = |ja, en| translated(english, ja, en);
                                if !self.exported && (step.is_none() || graph.nodes.is_empty()) {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.selectable_value(&mut self.lesson, Lesson::Box, tr("箱と移動", "Box and Move"));
                                        ui.selectable_value(&mut self.lesson, Lesson::Geometry, tr("形状と数値", "Geometry and parameters"));
                                    });
                                }
                                if self.exported {
                                    ui.label(
                                        RichText::new(tr("STL を書き出しました！", "STL exported!"))
                                            .strong()
                                            .color(theme::teal()),
                                    );
                                    ui.label(tr("形状を書き出せました。編集を続けるには作品も .morph で保存しましょう。", "Your shape was exported. Save the editable project as .morph too."));
                                    ui.add_space(8.);
                                    ui.horizontal(|ui| {
                                        if ui.button(tr("作品例を見る", "View examples")).clicked() {
                                            action = Some(Action::Examples);
                                            close = true;
                                        }
                                        if ui.button(tr("閉じる", "Close")).clicked() {
                                            close = true;
                                        }
                                    });
                                } else if let Some(step) = step {
                                    let steps: &[(&str, &str)] = match (self.lesson, english) {
                                        (Lesson::Box, false) => &STEPS,
                                        (Lesson::Box, true) => &STEPS_EN,
                                        (Lesson::Geometry, false) => &GEOMETRY_STEPS,
                                        (Lesson::Geometry, true) => &GEOMETRY_STEPS_EN,
                                    };
                                    // Recompute after selecting a lesson on an empty graph.
                                    let step = step.min(steps.len() - 1);
                                    ui.label(theme::small(format!(
                                        "{} · {}/{}",
                                        tr("はじめの実習", "First practice"),
                                        step + 1,
                                        steps.len()
                                    )));
                                    let (title, body) = steps[step];
                                    ui.label(RichText::new(title).strong().size(14.));
                                    ui.label(body);
                                    let ready = step == steps.len() - 1 && evaluation.is_some_and(|e| {
                                        let (_, outputs) = match self.lesson {
                                            Lesson::Box => practice_progress(graph),
                                            Lesson::Geometry => geometry_progress(graph, Some(e)),
                                        };
                                        has_evaluated_mesh(e, &outputs)
                                    });
                                    if evaluation.is_none() {
                                        ui.label(tr("計算結果を確認中（進捗は仮表示）", "Waiting for current evaluation (provisional progress)"));
                                    } else if step == steps.len() - 1 && !ready {
                                        ui.label(tr("書き出せる形状がありません。接続やエラーを確認してください。", "No exportable shape. Check connections and errors."));
                                    }
                                    if step == steps.len() - 1
                                        && ui.add_enabled(ready, egui::Button::new(tr("STL 書き出し画面を開く", "Open STL export"))).clicked()
                                    {
                                        action = Some(Action::ExportStl);
                                    }
                                } else {
                                    ui.label(RichText::new(tr("はじめての形づくり", "Your first shape")).strong().size(14.));
                                    for line in [
                                        tr("1. 作品例を開いて形を見る。", "1. Open an example and inspect the shape."),
                                        tr("2. ノードの数値を変えてみる。", "2. Change the numbers."),
                                        tr("3. 丸から丸へドラッグしてノードをつなぐ。", "3. Drag from output to input to connect nodes."),
                                    ] {
                                        ui.label(theme::small(line));
                                    }
                                    ui.add_space(8.);
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.button(tr("作品例を見る", "View examples")).clicked() {
                                            action = Some(Action::Examples);
                                        }
                                        if ui.button(tr("新規作品で練習", "Start a new practice")).clicked() {
                                            action = Some(Action::NewPractice);
                                        }
                                    });
                                    ui.label(theme::small(tr("空の作品から形状を作り、STL に書き出すまでを案内します。", "Build a shape in an empty project, then export STL.")));
                                }
                                if !self.exported {
                                    ui.add_space(8.);
                                    if ui.compact_button(tr("あとで（もう出さない）", "Dismiss first-run guide")).clicked() {
                                        close = true;
                                    }
                                }
                            });
                    });
            });
        if close {
            self.finish();
        } else if matches!(action, Some(Action::Examples)) {
            // Give the picker the foreground without marking the exercise complete.
            self.active = false;
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guide() -> Tutorial {
        Tutorial {
            active: true,
            ..Tutorial::default()
        }
    }

    fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
        graph.add(kind, [0., 0.]).unwrap()
    }

    fn edit(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
        let node = graph.node_mut(id).unwrap();
        node.params.insert(key.into(), value);
    }

    #[test]
    fn exercise_requires_a_connected_shape_and_real_stl_success() {
        let mut graph = Graph::default();
        let mut t = guide();
        assert_eq!(t.observe_graph(&graph), Some(0));
        let b = add(&mut graph, NodeKind::Box);
        assert_eq!(t.observe_graph(&graph), Some(1));
        let m = add(&mut graph, NodeKind::Move);
        assert_eq!(t.observe_graph(&graph), Some(1));
        graph.connect(b, m, "geometry").unwrap();
        assert_eq!(t.observe_graph(&graph), Some(2));
        graph.node_mut(m).unwrap().params.insert("x".into(), 20.);
        assert_eq!(t.observe_graph(&graph), Some(3));
        let o = add(&mut graph, NodeKind::Output);
        graph.connect(m, o, "geometry").unwrap();
        assert_eq!(t.observe_graph(&graph), Some(4));
        assert!(!t.exported);
        t.record_stl_export(&graph, &Evaluation::default());
        assert!(!t.exported);
        let evaluation = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        let tree = evaluation.outputs.get(&o).unwrap().as_ref().unwrap();
        let value = tree.branches.values().flatten().next().unwrap();
        let Value::Mesh(mesh) = value else {
            panic!("expected a mesh");
        };
        assert_eq!(mesh.triangles.len(), 12);
        let min_x = mesh
            .vertices
            .iter()
            .map(|p| p[0])
            .fold(f64::INFINITY, f64::min);
        let max_x = mesh
            .vertices
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max);
        assert_eq!((min_x, max_x), (0., 40.));
        t.record_stl_export(&graph, &evaluation);
        assert!(t.exported);
    }

    #[test]
    fn unrelated_edits_and_unrelated_output_do_not_advance() {
        let mut graph = Graph::default();
        let b = add(&mut graph, NodeKind::Box);
        let m = add(&mut graph, NodeKind::Move);
        graph.connect(b, m, "geometry").unwrap();
        let number = add(&mut graph, NodeKind::Number);
        graph
            .node_mut(number)
            .unwrap()
            .params
            .insert("value".into(), 42.);
        graph.node_mut(m).unwrap().position = [40., 50.];
        assert_eq!(practice_progress(&graph).0, 2);
        graph.node_mut(m).unwrap().params.insert("x".into(), 20.);
        graph.connect(number, m, "x").unwrap();
        assert_eq!(practice_progress(&graph).0, 2);
        graph.node_mut(m).unwrap().inputs.remove("x");
        let o = add(&mut graph, NodeKind::Output);
        graph.connect(b, o, "geometry").unwrap();
        assert_eq!(practice_progress(&graph).0, 3);
        graph.connect(m, o, "geometry").unwrap();
        assert_eq!(practice_progress(&graph).0, 4);
        graph.node_mut(m).unwrap().off = true;
        assert_eq!(practice_progress(&graph).0, 1);
        graph.remove(b);
        assert_eq!(practice_progress(&graph).0, 0);
    }

    #[test]
    fn geometry_lesson_checks_evaluated_connected_mesh_and_parameter() {
        let mut graph = Graph::default();
        let mut guide = guide();
        guide.lesson = Lesson::Geometry;
        assert_eq!(guide.observe_graph(&graph), Some(0));
        let point = add(&mut graph, NodeKind::Point);
        let circle = add(&mut graph, NodeKind::Circle);
        let surface = add(&mut graph, NodeKind::PlaneSurface);
        assert_eq!(geometry_progress(&graph, None).0, 0);
        edit(&mut graph, point, "x", 10.);
        assert_eq!(geometry_progress(&graph, None).0, 1);
        edit(&mut graph, circle, "radius", 20.);
        assert_eq!(geometry_progress(&graph, None).0, 2);
        edit(&mut graph, surface, "width", 60.);
        assert_eq!(geometry_progress(&graph, None).0, 3);
        let extrusion = add(&mut graph, NodeKind::Extrude);
        graph.connect(circle, extrusion, "curve").unwrap();
        assert_eq!(geometry_progress(&graph, None).0, 4);
        let number = add(&mut graph, NodeKind::Number);
        graph.connect(number, extrusion, "height").unwrap();
        assert_eq!(geometry_progress(&graph, None).0, 4);
        graph
            .node_mut(number)
            .unwrap()
            .params
            .insert("value".into(), 25.0);
        let output = add(&mut graph, NodeKind::Output);
        graph.connect(extrusion, output, "geometry").unwrap();
        assert_eq!(geometry_progress(&graph, Some(&Evaluation::default())).0, 0);
        let evaluated = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        assert_eq!(
            geometry_progress(&graph, Some(&evaluated)),
            (6, vec![output])
        );
        guide.record_stl_export(&graph, &evaluated);
        assert!(guide.exported);
        guide.project_changed();
        assert!(!guide.exported);
        graph.node_mut(extrusion).unwrap().off = true;
        assert_eq!(geometry_progress(&graph, None).0, 3);
    }

    #[test]
    fn geometry_lesson_rejects_default_invalid_and_connected_local_parameters() {
        let mut graph = Graph::default();
        let point = add(&mut graph, NodeKind::Point);
        edit(&mut graph, point, "x", 10.);
        assert_eq!(geometry_progress(&graph, None).0, 1);
        edit(&mut graph, point, "x", 0.);
        assert_eq!(geometry_progress(&graph, None).0, 0);
        edit(&mut graph, point, "x", f64::NAN);
        assert_eq!(geometry_progress(&graph, None).0, 0);
        edit(&mut graph, point, "x", 1e6);
        assert_eq!(geometry_progress(&graph, None).0, 0);
        edit(&mut graph, point, "x", 10.);
        let number = add(&mut graph, NodeKind::Number);
        graph.connect(number, point, "x").unwrap();
        assert_eq!(geometry_progress(&graph, None).0, 0);
        assert!(!has_evaluated_mesh(&Evaluation::default(), &[point]));
    }

    #[test]
    fn lesson_text_is_complete_in_both_languages() {
        assert_eq!(STEPS.len(), STEPS_EN.len());
        assert_eq!(GEOMETRY_STEPS.len(), GEOMETRY_STEPS_EN.len());
        for (title, body) in STEPS
            .iter()
            .chain(&STEPS_EN)
            .chain(&GEOMETRY_STEPS)
            .chain(&GEOMETRY_STEPS_EN)
        {
            assert!(!title.is_empty() && !body.is_empty());
        }
        assert_eq!(translated(false, "日本語", "English"), "日本語");
        assert_eq!(translated(true, "日本語", "English"), "English");
    }

    #[test]
    fn nonempty_project_requires_a_new_practice_and_reset() {
        let mut graph = Graph::default();
        add(&mut graph, NodeKind::Box);
        let mut t = guide();
        assert_eq!(t.observe_graph(&graph), None);
        assert_eq!(t.observe_graph(&Graph::default()), Some(0));
        assert_eq!(t.observe_graph(&graph), Some(1));
        t.record_stl_export(&graph, &Evaluation::default());
        assert!(!t.exported);
        t.project_changed();
        assert_eq!(t.observe_graph(&graph), None);
        assert_eq!(Tutorial::default().observe_graph(&graph), None);
    }

    fn intro_frame(
        ctx: &egui::Context,
        tutorial: &mut Tutorial,
        graph: &Graph,
        events: Vec<egui::Event>,
    ) -> (egui::FullOutput, Option<Action>) {
        let mut action = None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480., 420.),
                )),
                events,
                ..Default::default()
            },
            |ctx| action = tutorial.show(ctx, graph, None),
        );
        (output, action)
    }

    fn label_position(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            egui::Shape::Vec(shapes) => {
                shapes.iter().find_map(|shape| label_position(shape, label))
            }
            _ => None,
        }
    }

    fn press_intro_button(
        ctx: &egui::Context,
        tutorial: &mut Tutorial,
        graph: &Graph,
        label: &str,
    ) -> Option<Action> {
        intro_frame(ctx, tutorial, graph, vec![]);
        let (visible, _) = intro_frame(ctx, tutorial, graph, vec![]);
        let position = visible
            .shapes
            .iter()
            .find_map(|shape| label_position(&shape.shape, label))
            .unwrap_or_else(|| panic!("first-run card didn't display {label}"));
        intro_frame(
            ctx,
            tutorial,
            graph,
            vec![egui::Event::PointerMoved(position)],
        );
        let button = |pressed| egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        intro_frame(ctx, tutorial, graph, vec![button(true)]);
        intro_frame(ctx, tutorial, graph, vec![button(false)]).1
    }

    #[test]
    fn startup_example_opens_the_example_picker_before_export() {
        let context = egui::Context::default();
        let graph = nodes::templates::create(0).graph;
        assert!(
            !graph.nodes.is_empty(),
            "the normal startup shows a template"
        );
        let mut tutorial = guide();
        assert!(matches!(
            press_intro_button(&context, &mut tutorial, &graph, "作品例を見る"),
            Some(Action::Examples)
        ));
        assert!(
            !tutorial.active,
            "the foreground card should not cover the picker"
        );
        assert!(!tutorial.practice_started && !tutorial.exported);
        tutorial.start();
        assert!(tutorial.active, "the guide can be manually reopened");
    }

    #[test]
    fn startup_can_still_start_the_five_step_exercise() {
        let context = egui::Context::default();
        let graph = nodes::templates::create(0).graph;
        let mut tutorial = guide();
        assert!(matches!(
            press_intro_button(&context, &mut tutorial, &graph, "新規作品で練習"),
            Some(Action::NewPractice)
        ));
        assert!(tutorial.active);
        assert_eq!(STEPS.len(), 5);
        assert_eq!(tutorial.observe_graph(&Graph::default()), Some(0));
    }

    // Unlike the desktop clean-profile fixture, exercise the existing guide's
    // dismissal itself as the first settings write and verify it after restart.
    #[test]
    fn first_run_dismissal_persists_on_clean_profile() {
        use std::fs;
        use std::path::{Path, PathBuf};
        use std::process::Command;
        use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

        const TEST: &str = "tutorial::tests::first_run_dismissal_persists_on_clean_profile";
        const PHASE: &str = "NODES_GUIDE_FIXTURE_PHASE";
        const ROOT: &str = "NODES_GUIDE_FIXTURE_ROOT";
        const OWNER: &str = "guide-fixture-owner";

        fn settings(root: &Path) -> PathBuf {
            if cfg!(windows) {
                root.join("NODES/settings.txt")
            } else {
                root.join("morphlet/settings.txt")
            }
        }

        fn child(root: &Path, phase: &str) {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", TEST, "--nocapture", "--test-threads=1"])
                .current_dir(root)
                .env(PHASE, phase)
                .env(ROOT, root);
            for key in [
                "LOCALAPPDATA",
                "APPDATA",
                "USERPROFILE",
                "HOME",
                "XDG_DATA_HOME",
                "XDG_CONFIG_HOME",
                "XDG_CACHE_HOME",
            ] {
                command.env(key, root);
            }
            let mut process = command.spawn().unwrap();
            let started = Instant::now();
            loop {
                if let Some(status) = process.try_wait().unwrap() {
                    assert!(status.success(), "{phase}: {status}");
                    break;
                }
                if started.elapsed() >= Duration::from_secs(90) {
                    let _ = process.kill();
                    let _ = process.wait();
                    panic!("{phase}: child timed out");
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            assert_eq!(
                fs::read_to_string(root.join(format!("{phase}.receipt"))).unwrap(),
                phase
            );
        }

        if let Ok(phase) = std::env::var(PHASE) {
            let root = PathBuf::from(std::env::var_os(ROOT).unwrap());
            assert_eq!(fs::read_to_string(root.join(OWNER)).unwrap(), TEST);
            assert_eq!(
                std::env::current_dir().unwrap().canonicalize().unwrap(),
                root.canonicalize().unwrap()
            );
            let path = settings(&root);
            assert_eq!(ui_polish::settings_path().as_ref(), Some(&path));
            let snapshot = ui_polish::SettingsSnapshot::load();
            assert!(!Tutorial::first_run_from(false, &snapshot).active);
            let mut tutorial = Tutorial::first_run_from(true, &snapshot);
            let graph = nodes::templates::create(0).graph;
            assert!(!graph.nodes.is_empty());
            match phase.as_str() {
                "missing-parent" | "existing-parent" => {
                    assert!(!path.try_exists().unwrap());
                    assert_eq!(
                        path.parent().unwrap().try_exists().unwrap(),
                        phase == "existing-parent"
                    );
                    assert!(tutorial.active);
                    // Opening examples hides the card, but is not completion.
                    let ctx = egui::Context::default();
                    assert!(matches!(
                        press_intro_button(&ctx, &mut tutorial, &graph, "作品例を見る"),
                        Some(Action::Examples)
                    ));
                    assert!(!tutorial.active);
                    assert!(!path.try_exists().unwrap());

                    // Another normal start still offers the guide. Only an
                    // explicit dismissal records the sparse tutorial setting.
                    let mut tutorial =
                        Tutorial::first_run_from(true, &ui_polish::SettingsSnapshot::load());
                    assert!(tutorial.active);
                    let ctx = egui::Context::default();
                    let later = "あとで（もう出さない）";
                    assert!(press_intro_button(&ctx, &mut tutorial, &graph, later).is_none());
                    assert!(!tutorial.active);
                    assert_eq!(fs::read_to_string(&path).unwrap(), "tutorial=done\n");
                }
                "reopen" => {
                    assert_eq!(fs::read_to_string(&path).unwrap(), "tutorial=done\n");
                    assert!(!tutorial.active, "dismissed guide reappeared after restart");
                    let ctx = egui::Context::default();
                    let (output, action) = intro_frame(&ctx, &mut tutorial, &graph, vec![]);
                    assert!(action.is_none());
                    let guide_visible = output
                        .shapes
                        .iter()
                        .any(|shape| label_position(&shape.shape, "はじめての形づくり").is_some());
                    assert!(!guide_visible);
                    // The user can still open the existing guide manually.
                    tutorial.start();
                    assert!(tutorial.active);
                    assert_eq!(fs::read_to_string(&path).unwrap(), "tutorial=done\n");
                }
                _ => panic!("unexpected phase: {phase}"),
            }
            assert!(!path.with_file_name("favorites.json").try_exists().unwrap());
            assert!(!path.with_file_name("recovery.morph").try_exists().unwrap());
            fs::write(root.join(format!("{phase}.receipt")), phase).unwrap();
            return;
        }

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = format!(
            "{nonce}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let root = std::env::temp_dir().join(format!(
            "nodes-guide-fixture-{}-{nonce}",
            std::process::id()
        ));
        // Take ownership only after exclusive creation succeeds.
        fs::create_dir(&root).unwrap();
        let root = Scratch(root);
        for phase in ["missing-parent", "existing-parent"] {
            let profile = root.0.join(format!("{phase} 日本語"));
            fs::create_dir(&profile).unwrap();
            fs::write(profile.join(OWNER), TEST).unwrap();
            if phase == "existing-parent" {
                fs::create_dir(settings(&profile).parent().unwrap()).unwrap();
            }
            child(&profile, phase);
            child(&profile, "reopen");
        }
    }
}
