//! egui pieces for the script node editor and for cluster parts (kept out of app.rs).
use crate::theme;
use eframe::egui::{self, RichText};
use nodes::{
    cluster,
    engine::Evaluation,
    model::{Graph, Node, NodeId, NodeKind},
    script,
};

pub enum PartAction {
    Add(u64),
    /// Places a repetition node (反復ノード) of the definition.
    AddLoop(u64),
    Export(u64),
    Import,
}

const HELP: &str = "入力 a〜d は数値、g はつないだ形状です（複数あるときはリスト）。最後に書いた値が出力になります。\n\
数学: sin cos tan sqrt abs pow min max floor ceil round radians pi() clamp lerp linspace(始め,終わり,個数)\n\
点: point(x,y,z)   メッシュ: mesh_box(幅,奥行,高さ)  mesh_cylinder(半径,高さ,分割)  mesh_move(m,x,y,z)  mesh_rotate(m,度)  mesh_scale(m,倍率)  mesh_merge(m1,m2) または mesh_merge(リスト)\n\
出力できるのは 数値・数値のリスト・点・メッシュ です。ファイルやネットは使えず、実行は 20万回・2秒までです。";

/// Multi-line editor for a Script node. Edits are applied with the button or when the
/// field loses focus, so each keystroke does not create an undo step or a recompute.
pub fn script_editor(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId) {
    let Some(node) = graph.node_mut(id) else {
        return;
    };
    ui.add_space(6.);
    ui.label(RichText::new("スクリプト").strong());
    ui.label(theme::small(HELP));
    let key = egui::Id::new(("script_buffer", id));
    let (mut buffer, mut base): (String, String) = ui
        .data_mut(|d| d.get_temp::<(String, String)>(key))
        .unwrap_or_else(|| (node.script.clone(), node.script.clone()));
    if base != node.script {
        // Changed from outside (undo/redo, example button): drop the unsaved buffer.
        buffer = node.script.clone();
        base = node.script.clone();
    }
    let response = ui.add(
        egui::TextEdit::multiline(&mut buffer)
            .code_editor()
            // One extra scalar lets an overlong ASCII paste stay visibly invalid, rather
            // than silently becoming an executable prefix. UTF-8 bytes are checked below.
            .char_limit(script::MAX_SCRIPT_BYTES + 1)
            .desired_rows(12)
            .desired_width(f32::INFINITY)
            .hint_text("例: a * 2"),
    );
    let mut apply = response.lost_focus();
    ui.horizontal(|ui| {
        if ui
            .button("適用")
            .on_hover_text("スクリプトを実行します")
            .clicked()
        {
            apply = true;
        }
        if ui.button("例1: らせん階段").clicked() {
            buffer = script::EXAMPLE_STAIRS.to_string();
            apply = true;
        }
        if ui.button("例2: 波の数列").clicked() {
            buffer = script::EXAMPLE_WAVE.to_string();
            apply = true;
        }
    });
    ui.label(theme::small(format!(
        "{} / {} バイト{}",
        buffer.len(),
        script::MAX_SCRIPT_BYTES,
        if buffer != base {
            "（未適用）"
        } else {
            ""
        }
    )));
    if buffer.len() > script::MAX_SCRIPT_BYTES {
        ui.colored_label(
            theme::error(),
            "長すぎるため適用していません。以前のスクリプトを保持しています。",
        );
    } else if apply && buffer != node.script {
        node.script = buffer.clone();
        base = buffer.clone();
    }
    ui.data_mut(|d| d.insert_temp(key, (buffer, base)));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OptimizerScriptKind {
    SingleLine,
    Objectives,
    Unverified,
}

struct OptimizerScriptMode {
    kind: OptimizerScriptKind,
    notice: Option<String>,
    notice_is_error: bool,
}

impl OptimizerScriptMode {
    fn plain(kind: OptimizerScriptKind) -> Self {
        Self {
            kind,
            notice: None,
            notice_is_error: false,
        }
    }
}

fn method_label(method: usize) -> &'static str {
    match method {
        0 => "遺伝的",
        1 => "CMA-ES",
        2 => "NSGA-II",
        _ => "不明",
    }
}

fn optimizer_script_mode(
    node: &Node,
    evaluation: Option<&Evaluation>,
    evaluation_current: bool,
) -> OptimizerScriptMode {
    if node.kind != NodeKind::OptEvolution {
        return OptimizerScriptMode::plain(OptimizerScriptKind::SingleLine);
    }
    let wired = node.inputs.contains_key("method");
    let outputs = evaluation.map(|evaluation| &evaluation.outputs);
    match nodes::optimization_nodes::effective_method(node, outputs) {
        Ok(2) if wired => OptimizerScriptMode {
            kind: OptimizerScriptKind::Objectives,
            notice: (!evaluation_current).then(|| {
                "※ 評価が更新されるまで、前回の評価結果の解法（NSGA-II）で表示・検証しています。"
                    .into()
            }),
            notice_is_error: false,
        },
        Ok(method) if wired => OptimizerScriptMode {
            kind: OptimizerScriptKind::SingleLine,
            notice: (!evaluation_current).then(|| {
                format!(
                    "※ 評価が更新されるまで、前回の評価結果の解法（{}）で表示・検証しています。",
                    method_label(method)
                )
            }),
            notice_is_error: false,
        },
        Ok(2) => OptimizerScriptMode::plain(OptimizerScriptKind::Objectives),
        Ok(_) => OptimizerScriptMode::plain(OptimizerScriptKind::SingleLine),
        Err(error) if wired => OptimizerScriptMode {
            kind: OptimizerScriptKind::Unverified,
            notice: Some(format!(
                "解法ポートを評価結果から確認できません（{error}）。評価が更新されるまで式の検証は保留します。"
            )),
            notice_is_error: true,
        },
        Err(_) => OptimizerScriptMode::plain(OptimizerScriptKind::SingleLine),
    }
}

/// Editor for the expression of optimization and iteration nodes.
///
/// `OptEvolution` with effective method 2 (NSGA-II) edits newline-separated
/// objectives and validates them exactly like the evaluator. Other methods and
/// nodes keep the single-line expression editor. A wired `method` port is read
/// from `evaluation`; stale or missing evaluations are called out explicitly.
pub fn optimizer_expression_editor(
    ui: &mut egui::Ui,
    graph: &mut Graph,
    id: NodeId,
    evaluation: Option<&Evaluation>,
    evaluation_current: bool,
) {
    let mode = {
        let Some(node) = graph.node(id) else {
            return;
        };
        optimizer_script_mode(node, evaluation, evaluation_current)
    };
    ui.label(theme::small(
        "最適化: x は探索変数。反復: x は前回の値、y は反復番号。",
    ));
    if let Some(notice) = &mode.notice {
        if mode.notice_is_error {
            ui.colored_label(theme::error(), notice.as_str());
        } else {
            ui.label(theme::small(notice.as_str()));
        }
    }
    match mode.kind {
        OptimizerScriptKind::Objectives => {
            ui.label(theme::small(
                "NSGA-II: 目的式を1行に1つ、1〜8行で入力します（空行は無視）。",
            ));
            let Some(node) = graph.node_mut(id) else {
                return;
            };
            ui.add(
                egui::TextEdit::multiline(&mut node.script)
                    .id(egui::Id::new(("optimizer_objectives", id)))
                    .code_editor()
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text("例: (x - 1)^2 + y^2\n    (x - 3)^2 + y^2"),
            );
            match nodes::optimization_nodes::objective_lines(&node.script) {
                Ok(lines) => {
                    ui.label(theme::small(format!(
                        "NSGA-II の目的式: {} 行",
                        lines.len()
                    )));
                }
                Err(error) => {
                    ui.colored_label(theme::error(), error);
                }
            }
        }
        OptimizerScriptKind::Unverified => {
            let Some(node) = graph.node_mut(id) else {
                return;
            };
            ui.add(
                egui::TextEdit::multiline(&mut node.script)
                    .id(egui::Id::new(("optimizer_objectives_pending", id)))
                    .code_editor()
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
        }
        OptimizerScriptKind::SingleLine => {
            let Some(node) = graph.node_mut(id) else {
                return;
            };
            ui.add(
                egui::TextEdit::singleline(&mut node.script)
                    .id(egui::Id::new(("optimizer_expression", id)))
                    .char_limit(nodes::expr::MAX_EXPR_LEN),
            );
            if let Err(error) = nodes::expr::parse(&node.script) {
                ui.label(theme::small(error));
            }
        }
    }
}

/// Names are taken from the parsed tree, not guessed from the source text.
fn expression_variables(expression: &nodes::expr::Expr) -> String {
    use nodes::expr::Expr;

    fn collect(expression: &Expr, used: &mut [bool; 4]) {
        match expression {
            Expr::Num(_) => {}
            Expr::Var(index) => used[*index] = true,
            Expr::Neg(inner) => collect(inner, used),
            Expr::Bin(_, left, right) => {
                collect(left, used);
                collect(right, used);
            }
            Expr::Call(_, args) => {
                for arg in args {
                    collect(arg, used);
                }
            }
        }
    }

    let mut used = [false; 4];
    collect(expression, &mut used);
    let names: Vec<_> = ["x", "y", "z", "w"]
        .into_iter()
        .zip(used)
        .filter_map(|(name, used)| used.then_some(name))
        .collect();
    if names.is_empty() {
        "なし".into()
    } else {
        names.join(", ")
    }
}

/// Edit an Expression draft without changing the graph until explicit confirmation.
/// A changed document revision or externally changed formula invalidates the draft.
pub fn expression_editor(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId, revision: u64) {
    use nodes::{expr, model::NodeKind};

    if graph
        .node(id)
        .is_some_and(|node| node.kind == NodeKind::ImplicitFormula)
    {
        implicit_formula_editor(ui, graph, id);
        return;
    }
    let Some(node) = graph
        .node_mut(id)
        .filter(|node| node.kind == NodeKind::Expression)
    else {
        return;
    };
    ui.add_space(6.);
    ui.label(RichText::new("式").strong());
    ui.label(theme::small(
        "x・y・z・w は左の入力です。値は評価時に決まります。",
    ));
    ui.collapsing("使える構文", |ui| {
        ui.label(theme::small(
            "例: sin(x) * 10 + y、(x - 5) ^ 2、max(x, y)\n\
             演算子: + - * / % ^、かっこ。定数: pi e。角度はラジアンです。\n\
             1引数: sin cos tan asin acos atan sinh cosh tanh sqrt cbrt abs \
             floor ceil round ln log2 log10 log1p exp expm1\n\
             2引数: atan2(y,x) hypot(x,y) min(x,y) max(x,y)\n\
             3引数: clamp(x,lo,hi) lerp(a,b,t) smoothstep(x,lo,hi)\n\
             a,b,t,lo,hi は引数の説明です。式の変数は x,y,z,w のみです。",
        ));
    });
    let key = egui::Id::new(("expression_draft", id));
    let field_id = key.with("field");
    let mut buffer = ui
        .data(|d| d.get_temp::<(u64, String, String)>(key))
        .filter(|(saved_revision, base, _)| *saved_revision == revision && base == &node.script)
        .map(|(_, _, draft)| draft)
        .unwrap_or_else(|| node.script.clone());
    // egui clears focus at the beginning of a frame containing Escape.
    let (focused, previously_focused) = ui.memory(|memory| {
        (
            memory.has_focus(field_id),
            memory.had_focus_last_frame(field_id),
        )
    });
    let (enter, escape) = ui.input(|input| {
        (
            input.key_pressed(egui::Key::Enter),
            input.key_pressed(egui::Key::Escape),
        )
    });
    ui.add(
        egui::TextEdit::singleline(&mut buffer)
            .id(field_id)
            .code_editor()
            .desired_width(ui.available_width())
            // Keep an extra scalar so a paste cannot become a valid truncated prefix.
            .char_limit(expr::MAX_EXPR_LEN + 1)
            .hint_text(expr::DEFAULT_EXPRESSION),
    );
    let mut parsed = expr::parse(&buffer);
    let dirty = buffer != node.script;
    let mut apply = focused && enter;
    let mut cancel = (focused || previously_focused) && escape;
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(dirty && parsed.is_ok(), egui::Button::new("適用"))
            .on_hover_text("式を確定します（Enter）")
            .clicked()
        {
            apply = true;
        }
        if ui
            .add_enabled(dirty, egui::Button::new("取消"))
            .on_hover_text("確定済みの式に戻します（Esc）")
            .clicked()
        {
            cancel = true;
        }
    });
    if cancel {
        buffer.clone_from(&node.script);
        parsed = expr::parse(&buffer);
        ui.memory_mut(|memory| memory.surrender_focus(field_id));
    } else if apply && dirty && parsed.is_ok() {
        node.script.clone_from(&buffer);
        ui.memory_mut(|memory| memory.surrender_focus(field_id));
    }
    match parsed {
        Ok(expression) => {
            ui.label(theme::small(format!(
                "使用変数: {}",
                expression_variables(&expression)
            )));
            ui.label(theme::small("構文は正常です（計算結果は評価時に確認）。"));
        }
        Err(error) => {
            ui.label(theme::small("使用変数: 構文エラーのため未確定"));
            ui.colored_label(theme::error(), format!("構文エラー: {error}"));
        }
    }
    ui.label(theme::small(if buffer == node.script {
        "確定済み"
    } else {
        "未確定（適用または Enter で確定、取消または Esc で戻す）"
    }));
    ui.data_mut(|d| d.insert_temp(key, (revision, node.script.clone(), buffer)));
}

/// Keep the pre-existing implicit formula editor behavior separate.
fn implicit_formula_editor(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId) {
    let Some(node) = graph.node_mut(id) else {
        return;
    };
    ui.add_space(6.);
    ui.label(RichText::new("式").strong());
    if node.kind == nodes::model::NodeKind::ImplicitFormula {
        ui.label(theme::small(
            "x・y・z は空間座標（mm）、w は入力の数値です。負の領域が内部、0 が境界です。",
        ));
    } else {
        ui.label(theme::small("x・y・z・w は左の入力です。"));
    }
    ui.label(theme::small(
        "例: sin(x) * 10 + y、(x - 5) ^ 2、max(x, y)。\n\
         関数: sin cos tan asin acos atan atan2 sinh cosh tanh sqrt cbrt abs hypot \
         min max floor ceil round ln log2 log10 log1p exp expm1。定数: pi e。角度はラジアンです。\n\
         clamp(x,lo,hi)・lerp(a,b,t)・smoothstep(x,lo,hi) で形状の変化を制御できます。",
    ));
    let key = egui::Id::new(("expression_buffer", id));
    let (mut buffer, mut base): (String, String) = ui
        .data_mut(|d| d.get_temp::<(String, String)>(key))
        .unwrap_or_else(|| (node.script.clone(), node.script.clone()));
    if base != node.script {
        buffer = node.script.clone();
        base = node.script.clone();
    }
    let mut apply = false;
    ui.horizontal(|ui| {
        let response = ui.add(
            egui::TextEdit::singleline(&mut buffer)
                .code_editor()
                .desired_width(220.)
                // Keep one over-limit character so a long paste cannot become
                // a different, silently applied, syntactically valid formula.
                .char_limit(nodes::expr::MAX_EXPR_LEN + 1)
                .hint_text(if node.kind == nodes::model::NodeKind::ImplicitFormula {
                    nodes::implicit::DEFAULT_FORMULA
                } else {
                    nodes::expr::DEFAULT_EXPRESSION
                }),
        );
        apply = response.lost_focus();
        if ui.button("適用").clicked() {
            apply = true;
        }
    });
    let oversized = buffer.chars().count() > nodes::expr::MAX_EXPR_LEN;
    if let Err(e) = nodes::expr::parse(&buffer) {
        ui.label(RichText::new(e).size(11.).color(theme::ERROR));
    }
    if apply && !oversized && buffer != node.script {
        node.script = buffer.clone();
        base = buffer.clone();
    }
    ui.data_mut(|d| d.insert_temp(key, (buffer, base)));
}

/// Cluster node details. Returns an action for the app to carry out.
pub fn cluster_panel(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId) -> Option<PartAction> {
    let def_id = graph.node(id)?.cluster?;
    if graph.node(id)?.kind == NodeKind::ClusterLoop
        && let Some(node) = graph.node_mut(id)
    {
        ui.add_space(6.);
        let count = node
            .params
            .entry(cluster::LOOP_COUNT_KEY.into())
            .or_insert(cluster::LOOP_DEFAULT_COUNT);
        ui.horizontal(|ui| {
            ui.label("回数");
            ui.add(
                egui::DragValue::new(&mut *count)
                    .range(1.0..=cluster::MAX_LOOP_COUNT as f64)
                    .speed(1.0),
            );
        });
        *count = count.round().clamp(1.0, cluster::MAX_LOOP_COUNT as f64);
    }
    let def = graph.clusters.iter_mut().find(|d| d.id == def_id)?;
    ui.add_space(6.);
    ui.label(RichText::new("部品（まとめノード）").strong());
    ui.horizontal(|ui| {
        ui.label("部品名");
        ui.text_edit_singleline(&mut def.name);
    });
    if def.name.len() > 200 {
        def.name = def.name.chars().take(60).collect();
    }
    ui.label(theme::small(format!(
        "内部ノード {} 個 / 公開する入力 {} 個（最大 {}）",
        def.graph.nodes.len(),
        def.inputs.len(),
        cluster::MAX_CLUSTER_INPUTS
    )));
    ui.collapsing("公開入力の接続先", |ui| {
        for (index, port) in def.inputs.iter().enumerate() {
            ui.label(format!("入力 {}: {}", index + 1, port.label));
            for (target, key) in port.targets() {
                let name = def
                    .graph
                    .node(target)
                    .map_or("不明", |node| node.name.as_str());
                ui.label(theme::small(format!("  {name} (ID {target}) / {key}")));
            }
        }
    });
    let mut action = None;
    if ui
        .button("部品として書き出す（.morphpart）")
        .on_hover_text("ほかの作品でも読み込んで使えます")
        .clicked()
    {
        action = Some(PartAction::Export(def_id));
    }
    action
}

/// Library section listing the work's parts. Returns what the user asked for.
pub fn library_parts(ui: &mut egui::Ui, graph: &Graph) -> Option<PartAction> {
    let mut action = None;
    ui.add_space(8.);
    ui.label(theme::small("部品（まとめノード）"));
    if graph.clusters.is_empty() {
        ui.label(theme::small("ノードを複数選び「まとめる」で作れます。"));
    }
    for def in &graph.clusters {
        // Long part names must not push Export outside the scrollable sidebar.
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(egui::Button::new(format!("＋ {}", def.name)).truncate())
                .on_hover_text(format!("この部品を置く\n{}", def.name))
                .clicked()
            {
                action = Some(PartAction::Add(def.id));
            }
            if ui
                .small_button("反復")
                .on_hover_text("同じ部品を回数ぶん くり返す反復ノードとして置く")
                .clicked()
            {
                action = Some(PartAction::AddLoop(def.id));
            }
            if ui.small_button("書き出し").clicked() {
                action = Some(PartAction::Export(def.id));
            }
        });
    }
    if ui.small_button("部品を読み込む…").clicked() {
        action = Some(PartAction::Import);
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::NodeKind;

    fn part_library_click(width: f32, name: &str, action_text: &str) {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let part = cluster::group_nodes(&mut graph, &[source], name).unwrap();
        let id = graph.node(part).unwrap().cluster.unwrap();
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        let frame = |events| {
            let mut action = None;
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 450.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::SidePanel::left("parts_test")
                        .exact_width(width)
                        .resizable(false)
                        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(9, 10)))
                        .show(ctx, |ui| {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| action = library_parts(ui, &graph));
                        });
                    egui::CentralPanel::default().show(ctx, |_| {});
                },
            );
            (out, action)
        };
        frame(vec![]);
        let (rendered, _) = frame(vec![]);
        fn button_location(shape: &egui::Shape, label: &str) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect()),
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| button_location(s, label)),
                _ => None,
            }
        }
        let side = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 450.));
        let location = rendered
            .shapes
            .iter()
            .find_map(|s| {
                let bounds = button_location(&s.shape, action_text)?;
                let clip = s.clip_rect.intersect(side);
                clip.contains_rect(bounds).then_some(bounds.center())
            })
            .unwrap_or_else(|| panic!("{action_text:?} outside the {width}-point part library"));
        frame(vec![egui::Event::PointerMoved(location)]);
        let button = |pressed| egui::Event::PointerButton {
            pos: location,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![button(true)]);
        let (_, action) = frame(vec![button(false)]);
        match (action_text, action) {
            ("書き出し", Some(PartAction::Export(clicked))) => assert_eq!(clicked, id),
            (_, Some(PartAction::Add(clicked))) if action_text.starts_with("＋ ") => {
                assert_eq!(clicked, id);
            }
            _ => panic!("{action_text:?} did not activate the intended part"),
        }
    }

    #[test]
    fn library_export_stays_visible_at_minimum_sidebar_width() {
        let long = "形状を繰り返す部品".repeat(5);
        part_library_click(140., &long, "書き出し");
    }

    #[test]
    fn library_export_stays_visible_at_default_sidebar_width() {
        let long = "形状を繰り返す部品".repeat(5);
        part_library_click(205., &long, "書き出し");
    }

    #[test]
    fn library_truncated_name_still_places_the_right_part() {
        let long = "形状を繰り返す部品".repeat(5);
        part_library_click(205., &long, &format!("＋ {long}"));
    }

    #[test]
    fn library_add_still_works_for_short_part_names() {
        part_library_click(140., "曲面", "＋ 曲面");
    }
}

#[cfg(test)]
mod formula_overflow_tests {
    use super::*;
    use egui::{Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
    use nodes::{expr, model::NodeKind};

    const OLD: &str = "x*2";

    fn limit_formula() -> String {
        let mut formula = format!("x{}", " + sin(y)".repeat(28));
        formula.push_str(&" ".repeat(expr::MAX_EXPR_LEN - formula.len()));
        assert_eq!(formula.chars().count(), expr::MAX_EXPR_LEN);
        assert!(
            expr::parse(&formula).is_ok(),
            "the stock truncated prefix is valid"
        );
        formula
    }

    struct Formula {
        ctx: egui::Context,
        graph: Graph,
        id: NodeId,
        revision: u64,
    }

    impl Formula {
        fn new(kind: NodeKind) -> Self {
            let mut graph = Graph::default();
            let id = graph.add(kind, [0., 0.]).unwrap();
            graph.node_mut(id).unwrap().script = OLD.into();
            Self {
                ctx: egui::Context::default(),
                graph,
                id,
                revision: 0,
            }
        }
        fn frame(&mut self, events: Vec<Event>) -> FullOutput {
            self.ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 400.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        expression_editor(ui, &mut self.graph, self.id, self.revision);
                    });
                },
            )
        }
        fn locate(&mut self, caption: &str) -> Pos2 {
            self.frame(vec![]);
            let frame = self.frame(vec![]);
            painted(&frame, caption).unwrap_or_else(|| panic!("{caption:?} not painted"))
        }
        fn click(&mut self, caption: &str) {
            let pos = self.locate(caption);
            self.frame(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }
        fn paste_into_focused(&mut self, text: &str) -> FullOutput {
            self.frame(vec![
                key(Key::A, Modifiers::COMMAND | Modifiers::CTRL),
                Event::Paste(text.into()),
            ])
        }
        fn applied(&self) -> &str {
            &self.graph.node(self.id).unwrap().script
        }
    }

    fn painted(frame: &FullOutput, caption: &str) -> Option<Pos2> {
        fn visit(shape: &egui::Shape, clip: Rect, caption: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text().contains(caption) => {
                    let pos = t.visual_bounding_rect().center();
                    clip.contains(pos).then_some(pos)
                }
                egui::Shape::Vec(children) => children.iter().find_map(|s| visit(s, clip, caption)),
                _ => None,
            }
        }
        frame
            .shapes
            .iter()
            .find_map(|s| visit(&s.shape, s.clip_rect, caption))
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn oversized_expression_does_not_apply_a_valid_but_different_prefix() {
        let mut edit = Formula::new(NodeKind::Expression);
        let text = format!("{}+ 30", limit_formula());
        edit.click(OLD);
        let draft = edit.paste_into_focused(&text);
        edit.click("適用");
        assert_eq!(
            edit.applied(),
            OLD,
            "oversized paste must not silently apply a different formula"
        );
        assert!(painted(&draft, "式が長すぎます。").is_some());
    }

    #[test]
    fn oversized_full_width_formula_enter_keeps_the_previous_formula() {
        let mut edit = Formula::new(NodeKind::ImplicitFormula);
        let prefix: String = limit_formula()
            .chars()
            .map(|c| {
                if c == ' ' {
                    '　'
                } else {
                    char::from_u32(c as u32 + 0xfee0).unwrap()
                }
            })
            .collect();
        assert!(expr::parse(&prefix).is_ok());
        let text = format!("{prefix}＋３０");
        edit.click(OLD);
        let draft = edit.paste_into_focused(&text);
        edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(
            edit.applied(),
            OLD,
            "Enter must not accept an overlong Japanese-IME-style draft"
        );
        assert!(painted(&draft, "式が長すぎます。").is_some());
    }

    #[test]
    fn correcting_a_draft_to_the_exact_limit_still_applies() {
        let mut edit = Formula::new(NodeKind::Expression);
        let prefix = limit_formula();
        edit.click(OLD);
        edit.paste_into_focused(&format!("{prefix}+ 10"));
        edit.paste_into_focused(&prefix);
        edit.click("適用");
        assert_eq!(edit.applied(), prefix);
    }

    #[test]
    fn expression_draft_reports_variables_without_mutating_graph_until_apply() {
        let mut edit = Formula::new(NodeKind::Expression);
        let original = edit.graph.clone();
        edit.click(OLD);
        let draft = edit.paste_into_focused("max(y, x) + y");
        assert!(painted(&draft, "使用変数: x, y").is_some());
        assert!(painted(&draft, "未確定（").is_some());
        assert_eq!(edit.graph, original);
        edit.click("使える構文");
        assert_eq!(edit.graph, original, "focus loss is not a commit");
        edit.click("適用");
        assert_eq!(edit.applied(), "max(y, x) + y");
        let mut expected = original;
        expected.node_mut(edit.id).unwrap().script = "max(y, x) + y".into();
        assert_eq!(edit.graph, expected, "only the formula may change");
    }

    #[test]
    fn expression_rejects_syntax_errors_and_cancel_restores_committed_formula() {
        let mut edit = Formula::new(NodeKind::Expression);
        let original = edit.graph.clone();
        for invalid in ["x +", "q + 2", "unsupported(x)", ""] {
            edit.click(OLD);
            let draft = if invalid.is_empty() {
                edit.frame(vec![
                    key(Key::A, Modifiers::COMMAND | Modifiers::CTRL),
                    key(Key::Backspace, Modifiers::NONE),
                ])
            } else {
                edit.paste_into_focused(invalid)
            };
            let error = expr::parse(invalid).unwrap_err();
            assert!(painted(&draft, &error).is_some());
            assert!(painted(&draft, "使用変数: 構文エラー").is_some());
            edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
            assert_eq!(edit.graph, original);
            edit.click("適用");
            assert_eq!(edit.graph, original);
            edit.click("取消");
            assert_eq!(edit.graph, original);
            let restored = edit.frame(vec![]);
            assert!(painted(&restored, "使用変数: x").is_some());
            assert!(painted(&restored, "確定済み").is_some());
        }
    }

    #[test]
    fn expression_keyboard_cancel_and_confirm_are_transactional() {
        let mut edit = Formula::new(NodeKind::Expression);
        edit.click(OLD);
        edit.paste_into_focused("z + w");
        edit.frame(vec![key(Key::Escape, Modifiers::NONE)]);
        assert_eq!(edit.applied(), OLD);
        let restored = edit.frame(vec![]);
        assert!(painted(&restored, "使用変数: x").is_some());
        edit.click(OLD);
        let draft = edit.paste_into_focused("Ｚ＋ｗ");
        assert!(painted(&draft, "使用変数: z, w").is_some());
        assert_eq!(edit.applied(), OLD);
        edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(edit.applied(), "Ｚ＋ｗ");
        let committed = edit.graph.clone();
        edit.click("Ｚ＋ｗ");
        edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(edit.graph, committed, "unchanged confirmation is a no-op");
    }

    #[test]
    fn expression_external_revision_discards_draft_even_if_node_id_and_formula_match() {
        let mut edit = Formula::new(NodeKind::Expression);
        edit.click(OLD);
        edit.paste_into_focused("z + 10");
        edit.revision += 1;
        let restored = edit.frame(vec![]);
        assert!(painted(&restored, "使用変数: x").is_some());
        assert_eq!(edit.applied(), OLD);
        edit.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(edit.applied(), OLD);

        edit.click(OLD);
        edit.paste_into_focused("z + 10");
        edit.graph.node_mut(edit.id).unwrap().script = "w + 1".into();
        let restored = edit.frame(vec![]);
        assert!(painted(&restored, "使用変数: w").is_some());
        assert_eq!(edit.applied(), "w + 1");
    }

    #[test]
    fn expression_variables_come_from_supported_ast_not_function_names() {
        for (formula, expected) in [
            ("pi + e + exp(1)", "なし"),
            ("max(w, x) + sin(Y) + x", "x, y, w"),
            ("-Ｚ ^ 2 + sqrt(abs(w))", "z, w"),
            ("clamp(x, y, z) + lerp(w, x, y)", "x, y, z, w"),
        ] {
            let parsed = expr::parse(formula).unwrap();
            assert_eq!(expression_variables(&parsed), expected);
        }
    }

    #[test]
    fn expression_syntax_validation_does_not_attempt_runtime_evaluation() {
        let mut edit = Formula::new(NodeKind::Expression);
        edit.click(OLD);
        let draft = edit.paste_into_focused("1 / 0");
        assert!(painted(&draft, "構文は正常です").is_some());
        assert!(painted(&draft, "使用変数: なし").is_some());
        edit.click("適用");
        assert_eq!(edit.applied(), "1 / 0");
    }
}

#[cfg(test)]
mod optimizer_editor_tests {
    use super::*;
    use egui::{Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
    use nodes::{
        engine::Outputs,
        expr,
        model::{Tree, Value},
    };

    const SCRIPT: &str = "x*2";

    struct Editor {
        ctx: egui::Context,
        graph: Graph,
        id: NodeId,
        evaluation: Option<Evaluation>,
        evaluation_current: bool,
    }

    impl Editor {
        fn new(kind: NodeKind) -> Self {
            let mut graph = Graph::default();
            let id = graph.add(kind, [0., 0.]).unwrap();
            graph.node_mut(id).unwrap().script = SCRIPT.into();
            Self {
                ctx: egui::Context::default(),
                graph,
                id,
                evaluation: None,
                evaluation_current: false,
            }
        }

        fn evolution() -> Self {
            let mut editor = Self::new(NodeKind::OptEvolution);
            editor.set_method(2.);
            editor
        }

        fn set_method(&mut self, method: f64) {
            self.graph
                .node_mut(self.id)
                .unwrap()
                .params
                .insert("method".into(), method);
        }

        fn frame(&mut self, events: Vec<Event>) -> FullOutput {
            let evaluation = self.evaluation.clone();
            let evaluation_current = self.evaluation_current;
            self.ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 400.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        optimizer_expression_editor(
                            ui,
                            &mut self.graph,
                            self.id,
                            evaluation.as_ref(),
                            evaluation_current,
                        );
                    });
                },
            )
        }

        fn locate(&mut self, caption: &str) -> Pos2 {
            self.frame(vec![]);
            let frame = self.frame(vec![]);
            painted(&frame, caption).unwrap_or_else(|| panic!("{caption:?} not painted"))
        }

        fn click(&mut self, caption: &str) {
            let pos = self.locate(caption);
            self.frame(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }

        fn paste_into_focused(&mut self, text: &str) -> FullOutput {
            self.frame(vec![
                key(Key::A, Modifiers::COMMAND | Modifiers::CTRL),
                Event::Paste(text.into()),
            ])
        }

        fn script(&self) -> &str {
            &self.graph.node(self.id).unwrap().script
        }
    }

    fn evaluation(number: NodeId, result: Result<f64, &str>) -> Evaluation {
        let result = result
            .map(|value| Tree::single(Value::Number(value)))
            .map_err(str::to_string);
        Evaluation {
            outputs: Outputs::from([(number, result)]),
            ..Default::default()
        }
    }

    fn painted(frame: &FullOutput, caption: &str) -> Option<Pos2> {
        fn visit(shape: &egui::Shape, clip: Rect, caption: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(t) if t.galley.text().contains(caption) => {
                    let pos = t.visual_bounding_rect().center();
                    clip.contains(pos).then_some(pos)
                }
                egui::Shape::Vec(children) => children.iter().find_map(|s| visit(s, clip, caption)),
                _ => None,
            }
        }
        frame
            .shapes
            .iter()
            .find_map(|s| visit(&s.shape, s.clip_rect, caption))
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn method_two_accepts_and_validates_multiline_objectives_like_the_evaluator() {
        let mut edit = Editor::evolution();
        assert_eq!(
            optimizer_script_mode(edit.graph.node(edit.id).unwrap(), None, false).kind,
            OptimizerScriptKind::Objectives
        );

        edit.click(SCRIPT);
        let objectives = " (x - 1)^2 + y^2 \n\n (x - 3)^2 + y^2 ";
        let frame = edit.paste_into_focused(objectives);
        assert_eq!(edit.script(), objectives);
        assert!(painted(&frame, "NSGA-II の目的式: 2 行").is_some());

        let long_a = format!("x{}", " + 1".repeat(50));
        let long_b = format!("y{}", " + 2".repeat(50));
        let combined = format!("{long_a}\n{long_b}");
        assert!(combined.chars().count() > expr::MAX_EXPR_LEN);
        assert!(nodes::optimization_nodes::objective_lines(&combined).is_ok());
        let frame = edit.paste_into_focused(&combined);
        assert_eq!(edit.script(), combined);
        assert!(painted(&frame, "NSGA-II の目的式: 2 行").is_some());

        let overlong_b = format!("x{}", " + 1".repeat(64));
        let overlong = format!("{long_a}\n{overlong_b}");
        let expected = nodes::optimization_nodes::objective_lines(&overlong).unwrap_err();
        let frame = edit.paste_into_focused(&overlong);
        assert_eq!(edit.script(), overlong);
        assert!(painted(&frame, &expected).is_some());

        let too_many = format!("{}x", "x\n".repeat(8));
        let expected = nodes::optimization_nodes::objective_lines(&too_many).unwrap_err();
        let frame = edit.paste_into_focused(&too_many);
        assert_eq!(edit.script(), too_many);
        assert!(painted(&frame, &expected).is_some());
    }

    #[test]
    fn switching_method_keeps_multiline_script_and_other_nodes_stay_single_line() {
        let mut edit = Editor::evolution();
        edit.click(SCRIPT);
        let lines = "x + 1\ny + 1";
        edit.paste_into_focused(lines);
        assert_eq!(edit.script(), lines);

        edit.set_method(0.);
        let frame = edit.frame(vec![]);
        assert_eq!(edit.script(), lines);
        let single_error = expr::parse(lines).unwrap_err();
        assert!(painted(&frame, &single_error).is_some());
        assert!(painted(&frame, "NSGA-II の目的式").is_none());

        edit.set_method(2.);
        let frame = edit.frame(vec![]);
        assert_eq!(edit.script(), lines);
        assert!(painted(&frame, "NSGA-II の目的式: 2 行").is_some());
        assert!(painted(&frame, &single_error).is_none());

        edit.set_method(1.);
        edit.graph.node_mut(edit.id).unwrap().script = SCRIPT.into();
        edit.click(SCRIPT);
        edit.paste_into_focused("x\n+ 1");
        assert_eq!(edit.script(), "x + 1");

        let mut grid = Editor::new(NodeKind::OptGridSearch);
        grid.click(SCRIPT);
        grid.paste_into_focused("x\n+ 1");
        assert_eq!(grid.script(), "x + 1");
    }

    #[test]
    fn wired_method_follows_evaluation_and_flags_stale_or_missing_results() {
        let mut edit = Editor::evolution();
        let number = edit.graph.add(NodeKind::Number, [200., 0.]).unwrap();
        edit.graph.connect(number, edit.id, "method").unwrap();
        edit.evaluation_current = true;
        edit.evaluation = Some(evaluation(number, Ok(0.)));

        edit.click(SCRIPT);
        edit.paste_into_focused("x\n+ 1");
        assert_eq!(edit.script(), "x + 1", "wired method 0 stays single-line");

        edit.graph.node_mut(edit.id).unwrap().script = "x + 1\ny + 1".into();
        edit.evaluation = Some(evaluation(number, Ok(2.)));
        let frame = edit.frame(vec![]);
        assert!(painted(&frame, "NSGA-II の目的式: 2 行").is_some());
        assert!(painted(&frame, "前回の評価結果").is_none());

        edit.evaluation_current = false;
        let frame = edit.frame(vec![]);
        assert!(painted(&frame, "NSGA-II の目的式: 2 行").is_some());
        assert!(painted(&frame, "前回の評価結果").is_some());

        edit.evaluation = None;
        let frame = edit.frame(vec![]);
        assert_eq!(edit.script(), "x + 1\ny + 1");
        assert!(painted(&frame, "解法ポートを評価結果から確認できません").is_some());

        edit.evaluation_current = true;
        edit.evaluation = Some(evaluation(number, Err("上流エラー")));
        let frame = edit.frame(vec![]);
        assert_eq!(edit.script(), "x + 1\ny + 1");
        assert!(painted(&frame, "「解法」の入力元にエラーがあります").is_some());
    }
}
