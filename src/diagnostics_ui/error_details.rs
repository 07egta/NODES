//! Read-only recovery guidance for the existing input inspection panel.
//! Structured input observations are candidates, not a new evaluator error type.

use crate::theme;
use eframe::egui::{self, RichText};
use nodes::{
    diagnostics::{
        FailureInput, InputCheck, InputIssue, InputState, InputTransform,
        MAX_DIAGNOSTIC_MESSAGE_BYTES, SourceResult,
    },
    model::{Node, NodeKind},
};

const DIVIDE_BY_ZERO: &str = "ゼロでは割れません。B を 0 以外にしてください。";
const UNKNOWN_INPUT: &str = "入力名: 特定できません";
const UNKNOWN_ACTION: &str =
    "対処: 元のエラーを読み、F1 のノード説明と下の入力データを確認してください。";

#[derive(Debug, PartialEq, Eq)]
struct Hint {
    input: String,
    cause: String,
    action: String,
}

fn hint(input: &FailureInput<'_>, cause: impl Into<String>, action: impl Into<String>) -> Hint {
    Hint {
        input: format!("{} ({})", input.label, input.key),
        cause: cause.into(),
        action: action.into(),
    }
}

/// Keep the report's UTF-8 byte bound, with explicit indication of truncation.
fn message_excerpt(message: &str) -> (&str, bool) {
    let mut end = message.len().min(MAX_DIAGNOSTIC_MESSAGE_BYTES);
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    (&message[..end], end < message.len())
}

/// The evaluator prefixes kernel failures with a branch path. Only recognize
/// the exact Divide error for that specific node; never guess from "0" alone.
fn is_divide_by_zero(kind: NodeKind, message: &str) -> bool {
    if kind != NodeKind::Divide {
        return false;
    }
    let cause = message
        .strip_prefix("枝 ")
        .and_then(|rest| rest.split_once(": "))
        .map_or(message, |(_, cause)| cause);
    cause == DIVIDE_BY_ZERO
}

fn recovery_hints(kind: NodeKind, message: &str, inputs: &[FailureInput<'_>]) -> Vec<Hint> {
    let mut hints = Vec::new();
    for input in inputs {
        match input.state {
            InputState::MissingRequired => hints.push(hint(
                input,
                "必要な入力が未接続です。",
                format!("{} 型の出力を接続してください。", input.expected.label()),
            )),
            InputState::Connected {
                source,
                result: SourceResult::Failed,
            } => hints.push(hint(
                input,
                format!("入力元 #{source} の計算が失敗しています。"),
                "下の入力元リンクから上流ノードを選び、先にそのエラーを確認してください。",
            )),
            InputState::Connected {
                source,
                result: SourceResult::NotEvaluated,
            } => hints.push(hint(
                input,
                format!("入力元 #{source} の計算結果がまだありません。"),
                "計算完了後にもう一度確認してください。未計算だけでは原因を断定できません。",
            )),
            _ => {}
        }
        if input.transform == InputTransform::Invalid {
            hints.push(hint(
                input,
                "ポート変換の設定が無効です。",
                "入力ポートの変換設定を確認し、有効な設定に戻してください。",
            ));
        }
        if let InputCheck::Issue { issue, .. } = input.check {
            let (cause, action): (String, String) = match issue {
                InputIssue::TypeMismatch(actual) => (
                    format!(
                        "入力の型が {} ですが、必要な型は {} です。",
                        actual.label(),
                        input.expected.label()
                    ),
                    "入力元を変更するか、適切な型変換ノードを使用してください。".into(),
                ),
                InputIssue::NonFinite => (
                    "有限でない数値が含まれています。".into(),
                    "入力元または設定値を有限な数値に修正してください。".into(),
                ),
                InputIssue::OutOfRange { value, min, max } => (
                    format!("値 {value:e} が許容範囲外です。"),
                    format!("入力元または設定値を {min:e} 〜 {max:e} にしてください。"),
                ),
                InputIssue::NonInteger(value) => (
                    format!("値 {value:e} は整数ではありません。"),
                    "入力元または設定値を整数にしてください。".into(),
                ),
            };
            hints.push(hint(input, cause, action));
        }
        if input.key == "b" && is_divide_by_zero(kind, message) {
            let explanation = nodes::friendly::explain(DIVIDE_BY_ZERO);
            hints.push(hint(input, explanation.why, explanation.fix));
        }
    }
    hints
}

pub(super) fn show(ui: &mut egui::Ui, node: &Node, message: &str, inputs: &[FailureInput<'_>]) {
    ui.separator();
    ui.label(RichText::new("エラーの詳細と対処方法").strong());
    ui.label(theme::small(format!(
        "対象ノード: #{} {}",
        node.id,
        node.kind.spec().label
    )));
    let (excerpt, truncated) = message_excerpt(message);
    ui.label(RichText::new("原因（評価器のメッセージ）").strong());
    ui.colored_label(
        theme::error(),
        if excerpt.is_empty() {
            "詳細メッセージはありません。"
        } else {
            excerpt
        },
    );
    if truncated {
        ui.label(theme::small("長いメッセージの一部を省略しています。"));
    }
    ui.label(theme::small(
        "以下は既存の入力確認とエラー文から得た確認候補です。必ずしも最初の失敗原因ではありません。",
    ));
    let hints = recovery_hints(node.kind, excerpt, inputs);
    if hints.is_empty() {
        ui.label(UNKNOWN_INPUT);
        ui.label(UNKNOWN_ACTION);
    } else {
        for hint in hints {
            ui.label(RichText::new(format!("入力名: {}", hint.input)).strong());
            ui.label(format!("確認候補: {}", hint.cause));
            ui.label(format!("対処: {}", hint.action));
        }
    }
    ui.separator();
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::{
        data_tree::PORT_PREFIX,
        diagnostics::{DiagnosticReport, diagnose, inspect_failure_inputs},
        engine::{Evaluation, Evaluator},
        model::{Graph, NodeId, Tree, Value},
    };
    use std::collections::BTreeMap;

    fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
        graph.add(kind, [0.; 2]).unwrap()
    }

    fn hints(graph: &Graph, evaluation: &Evaluation, id: NodeId) -> Vec<Hint> {
        let inputs = inspect_failure_inputs(graph, evaluation, id).unwrap();
        recovery_hints(
            graph.node(id).unwrap().kind,
            evaluation.outputs[&id].as_ref().unwrap_err(),
            &inputs,
        )
    }

    #[test]
    fn missing_input_and_division_and_upstream_fixtures() {
        let mut graph = Graph::default();
        let extrude = add(&mut graph, NodeKind::Extrude);
        let divide = add(&mut graph, NodeKind::Divide);
        graph
            .node_mut(divide)
            .unwrap()
            .params
            .insert("b".into(), 0.);
        let downstream = add(&mut graph, NodeKind::Add);
        graph.connect(divide, downstream, "a").unwrap();
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);

        let missing = hints(&graph, &evaluation, extrude);
        assert_eq!(missing.len(), 1);
        assert!(missing[0].input.ends_with("(curve)"));
        assert!(missing[0].cause.contains("未接続"));
        assert!(missing[0].action.contains("接続"));

        let zero = hints(&graph, &evaluation, divide);
        assert_eq!(zero.len(), 1);
        assert_eq!(zero[0].input, "B (b)");
        assert!(zero[0].cause.contains("分母"));
        assert!(zero[0].action.contains("0 以外"));

        let blocked = hints(&graph, &evaluation, downstream);
        assert_eq!(blocked.len(), 1);
        assert_eq!(blocked[0].input, "A (a)");
        assert!(blocked[0].cause.contains(&format!("#{divide}")));
        assert!(blocked[0].action.contains("上流"));
    }

    #[test]
    fn type_range_and_integer_observations_include_the_right_port() {
        let mut graph = Graph::default();
        let zero = add(&mut graph, NodeKind::Number);
        graph
            .node_mut(zero)
            .unwrap()
            .params
            .insert("value".into(), 0.);
        let fractional = add(&mut graph, NodeKind::Number);
        graph
            .node_mut(fractional)
            .unwrap()
            .params
            .insert("value".into(), 8.5);
        let circle = add(&mut graph, NodeKind::Circle);
        graph.connect(zero, circle, "radius").unwrap();
        graph.connect(fractional, circle, "segments").unwrap();
        let relay = add(&mut graph, NodeKind::Reroute);
        graph.connect(zero, relay, "value").unwrap();
        let extrude = add(&mut graph, NodeKind::Extrude);
        graph.connect(relay, extrude, "curve").unwrap();
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);

        let numeric = hints(&graph, &evaluation, circle);
        assert_eq!(numeric.len(), 2);
        assert!(numeric[0].input.ends_with("(radius)"));
        assert!(numeric[0].cause.contains("範囲外"));
        assert!(numeric[1].input.ends_with("(segments)"));
        assert!(numeric[1].action.contains("整数"));

        let mismatch = hints(&graph, &evaluation, extrude);
        assert_eq!(mismatch.len(), 1);
        assert!(mismatch[0].input.ends_with("(curve)"));
        assert!(mismatch[0].cause.contains("必要な型"));
        assert!(mismatch[0].action.contains("型変換"));
    }

    #[test]
    fn unknown_empty_and_transformed_inputs_do_not_get_invented_causes() {
        let mut graph = Graph::default();
        let source = add(&mut graph, NodeKind::Number);
        let divide = add(&mut graph, NodeKind::Divide);
        graph.connect(source, divide, "a").unwrap();
        let mut evaluation = Evaluation {
            outputs: BTreeMap::from([
                (source, Ok(Tree::default())),
                (divide, Err("未知のエラー: 0 以外".into())),
            ]),
            ..Default::default()
        };
        assert!(hints(&graph, &evaluation, divide).is_empty());
        assert!(!is_divide_by_zero(NodeKind::Add, DIVIDE_BY_ZERO));
        evaluation.outputs.remove(&source);
        let unvisited = hints(&graph, &evaluation, divide);
        assert_eq!(unvisited.len(), 1);
        assert!(unvisited[0].action.contains("断定できません"));

        evaluation.outputs.insert(
            source,
            Ok(Tree {
                branches: BTreeMap::from([(vec![0], vec![Value::Number(f64::NAN)])]),
            }),
        );
        assert!(
            hints(&graph, &evaluation, divide)[0]
                .cause
                .contains("有限でない")
        );

        graph
            .node_mut(divide)
            .unwrap()
            .params
            .insert(format!("{PORT_PREFIX}a"), 2.);
        assert!(hints(&graph, &evaluation, divide).is_empty());
        graph
            .node_mut(divide)
            .unwrap()
            .params
            .insert(format!("{PORT_PREFIX}a"), 99.);
        let invalid = hints(&graph, &evaluation, divide);
        assert_eq!(invalid.len(), 1);
        assert!(invalid[0].cause.contains("変換"));
    }

    fn painted_labels(
        ctx: &egui::Context,
        window: &mut crate::diagnostics_ui::DiagnosticsWindow,
        graph: &Graph,
        evaluation: &Evaluation,
        report: &DiagnosticReport,
        stale: bool,
        revision: u64,
    ) -> Vec<String> {
        fn collect(shape: &egui::Shape, labels: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => labels.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, labels);
                    }
                }
                _ => {}
            }
        }
        let mut labels = Vec::new();
        for _ in 0..3 {
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1364., 920.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    window.show(ctx, Some(report), Some(evaluation), graph, stale, revision);
                },
            );
            labels.clear();
            for shape in &frame.shapes {
                collect(&shape.shape, &mut labels);
            }
        }
        labels
    }

    #[test]
    fn real_diagnostics_window_paints_details_only_for_current_failure() {
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        let mut graph = Graph::default();
        let id = add(&mut graph, NodeKind::Divide);
        graph.node_mut(id).unwrap().params.insert("b".into(), 0.);
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        let report = diagnose(&graph, &evaluation);
        let mut window = crate::diagnostics_ui::DiagnosticsWindow {
            open: true,
            ..Default::default()
        };
        let _ = painted_labels(&ctx, &mut window, &graph, &evaluation, &report, false, 1);
        window.inspect_target = Some(id);
        let current = painted_labels(&ctx, &mut window, &graph, &evaluation, &report, false, 1);
        let heading = "エラーの詳細と対処方法";
        assert!(current.iter().any(|text| text == heading));
        assert!(current.iter().any(|text| text == "入力名: B (b)"));
        assert!(current.iter().any(|text| text.contains(DIVIDE_BY_ZERO)));
        assert!(
            current
                .iter()
                .any(|text| text == "対処: 分母（B）を 0 以外の数にしてください。")
        );

        let stale = painted_labels(&ctx, &mut window, &graph, &evaluation, &report, true, 1);
        assert!(!stale.iter().any(|text| text == heading));

        graph.node_mut(id).unwrap().params.insert("b".into(), 2.);
        let evaluation = Evaluator::default().evaluate(&graph, &|| false);
        let report = diagnose(&graph, &evaluation);
        let repaired = painted_labels(&ctx, &mut window, &graph, &evaluation, &report, false, 2);
        assert!(window.inspect_target.is_none());
        assert!(!repaired.iter().any(|text| text == heading));
    }

    #[test]
    fn message_excerpt_preserves_unicode_and_reports_truncation() {
        let long = "あ".repeat(MAX_DIAGNOSTIC_MESSAGE_BYTES);
        let (excerpt, truncated) = message_excerpt(&long);
        assert!(truncated);
        assert!(excerpt.len() <= MAX_DIAGNOSTIC_MESSAGE_BYTES);
        assert!(excerpt.chars().all(|c| c == 'あ'));
        assert_eq!(message_excerpt(""), ("", false));
        assert_eq!(message_excerpt(DIVIDE_BY_ZERO), (DIVIDE_BY_ZERO, false));
    }
}
