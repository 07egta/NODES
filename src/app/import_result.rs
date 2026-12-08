//! Presentation only: distinguish accepted output values from source-file object counts.
use eframe::egui;
use nodes::{
    engine::{Evaluation, ImportReports},
    model::{Node, NodeKind},
};
use std::collections::BTreeMap;

fn lines(
    node: &Node,
    current: bool,
    worker_failed: bool,
    evaluation: Option<&Evaluation>,
    reports: &ImportReports,
) -> Vec<String> {
    if node.off {
        return vec!["無効：読み込みは実行されません".into()];
    }
    if node.baked.is_some() {
        return vec!["固定値：ファイルを読み込んだ結果ではありません".into()];
    }
    if node.script.is_empty() {
        return vec!["ファイル未選択".into()];
    }
    if worker_failed {
        return vec!["計算停止：読み込み結果を取得できません".into()];
    }
    if !current || evaluation.is_some_and(|evaluation| evaluation.cancelled) {
        return vec!["読み込み結果の更新待ち…".into()];
    }
    let Some(result) = evaluation.and_then(|evaluation| evaluation.outputs.get(&node.id)) else {
        return vec!["読み込み結果はまだありません".into()];
    };
    let tree = match result {
        Ok(tree) => tree,
        Err(reason) => {
            return vec![
                "読み込み失敗".into(),
                "読込出力：0 件（公開なし）".into(),
                format!("理由：{reason}"),
            ];
        }
    };
    let count = tree.item_count();
    let report = reports.get(&node.id);
    let mut rows = vec![if count == 0 {
        "読み込めた出力なし".into()
    } else if report.is_some_and(|report| report.total != 0) {
        "部分読み込み（B-rep）".into()
    } else if node.kind == NodeKind::ExactStepImport {
        "読み込み完了（厳密 B-rep）".into()
    } else {
        "読み込み完了（対応形状）".into()
    }];
    rows.push(format!("読込出力：{count} 件"));
    let mut kinds = BTreeMap::new();
    for value in tree.branches.values().flatten() {
        *kinds.entry(value.kind().label()).or_insert(0usize) += 1;
    }
    if kinds.is_empty() {
        rows.push("読込型：なし".into());
    } else {
        for (kind, count) in kinds {
            rows.push(format!("読込型：{kind} {count} 件"));
        }
    }
    if let Some(report) = report {
        rows.push(format!("警告：{} 件（B-rep）", report.total));
        for detail in &report.details {
            rows.push(detail.clone());
        }
        if report.total > report.details.len() {
            rows.push(format!(
                "ほか {} 件の警告",
                report.total - report.details.len()
            ));
        }
    } else if node.kind == NodeKind::ExactStepImport {
        // The existing strict STEP/IGES entry points reject reader warnings.
        rows.push("警告：0 件（厳密読込の結果）".into());
    } else {
        rows.push("警告・部分読込：情報なし（完全読込は未確認）".into());
    }
    rows.push("件数は出力形状数です。元ファイルの全オブジェクト数ではありません。".into());
    rows
}

pub(super) fn show(
    ui: &mut egui::Ui,
    node: &Node,
    current: bool,
    worker_failed: bool,
    evaluation: Option<&Evaluation>,
    reports: &ImportReports,
) {
    ui.add_space(6.);
    ui.label(egui::RichText::new("読み込み結果").strong());
    for (index, line) in lines(node, current, worker_failed, evaluation, reports)
        .into_iter()
        .enumerate()
    {
        if index == 0 {
            ui.label(egui::RichText::new(line).strong());
        } else {
            ui.label(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::{
        engine::{Evaluator, ImportWarningSummary},
        model::{Graph, Mesh, Tree, Value},
    };
    use std::sync::Arc;

    fn graph(kind: NodeKind) -> (Graph, u64) {
        let mut graph = Graph::default();
        let id = graph.add(kind, [0., 0.]).unwrap();
        graph.node_mut(id).unwrap().script = "日本語の形状.3dm".into();
        (graph, id)
    }

    #[test]
    fn import_result_fixture_counts_actual_output_and_does_not_claim_mesh_completeness() {
        let (graph, id) = graph(NodeKind::ImportMesh);
        let node = graph.node(id).unwrap();
        let mut evaluation = Evaluation::default();
        evaluation.outputs.insert(
            id,
            Ok(Tree::single(Value::Mesh(Arc::new(Mesh::default())))),
        );
        let rows = lines(node, true, false, Some(&evaluation), &ImportReports::new());
        assert_eq!(rows[0], "読み込み完了（対応形状）");
        assert!(rows.contains(&"読込出力：1 件".into()));
        assert!(rows.contains(&"読込型：メッシュ 1 件".into()));
        assert!(rows.iter().any(|row| row.contains("完全読込は未確認")));
        assert!(rows.iter().any(|row| row.contains("元ファイル")));
    }

    #[test]
    fn import_result_fixture_partial_failure_and_unavailable_do_not_reuse_counts() {
        let (mut graph, id) = graph(NodeKind::Exact3dmImport);
        let mut evaluation = Evaluation::default();
        // A synthetic presentation fixture, not a codec or geometry audit.
        evaluation.outputs.insert(
            id,
            Ok(Tree {
                branches: BTreeMap::from([
                    (vec![0], vec![Value::Point([0., 0., 0.])]),
                    (vec![3], vec![Value::Point([1., 0., 0.])]),
                ]),
            }),
        );
        let reports = ImportReports::from([(
            id,
            Arc::new(ImportWarningSummary {
                total: 2,
                details: vec!["未対応のボディ".into()],
            }),
        )]);
        let node = graph.node(id).unwrap();
        let rows = lines(node, true, false, Some(&evaluation), &reports);
        assert_eq!(rows[0], "部分読み込み（B-rep）");
        assert!(rows.contains(&"読込出力：2 件".into()));
        assert!(rows.contains(&"読込型：点 2 件".into()));
        assert!(rows.contains(&"警告：2 件（B-rep）".into()));
        assert!(rows.contains(&"未対応のボディ".into()));
        assert!(rows.contains(&"ほか 1 件の警告".into()));
        assert_eq!(
            lines(node, false, false, Some(&evaluation), &reports),
            ["読み込み結果の更新待ち…"]
        );
        assert_eq!(
            lines(node, false, true, Some(&evaluation), &reports),
            ["計算停止：読み込み結果を取得できません"]
        );
        evaluation.cancelled = true;
        assert_eq!(
            lines(node, true, false, Some(&evaluation), &reports),
            ["読み込み結果の更新待ち…"]
        );
        evaluation.cancelled = false;
        evaluation
            .outputs
            .insert(id, Err("不完全な形状は出力しません。".into()));
        let rows = lines(node, true, false, Some(&evaluation), &reports);
        assert_eq!(rows[0], "読み込み失敗");
        assert_eq!(rows[1], "読込出力：0 件（公開なし）");
        assert!(rows[2].contains("不完全な形状は出力しません"));
        assert_eq!(rows.len(), 3);
        let node = graph.node_mut(id).unwrap();
        node.off = true;
        assert_eq!(
            lines(node, true, false, Some(&evaluation), &reports),
            ["無効：読み込みは実行されません"]
        );
        node.off = false;
        node.script.clear();
        assert_eq!(
            lines(node, true, false, Some(&evaluation), &reports),
            ["ファイル未選択"]
        );
    }

    #[test]
    fn import_result_fixture_strict_import_empty_and_failure_are_distinct() {
        let (graph, id) = graph(NodeKind::ExactStepImport);
        let node = graph.node(id).unwrap();
        let mut evaluation = Evaluation::default();
        let reports = ImportReports::new();
        assert_eq!(
            lines(node, true, false, Some(&evaluation), &reports),
            ["読み込み結果はまだありません"]
        );
        evaluation.outputs.insert(id, Ok(Tree::default()));
        let rows = lines(node, true, false, Some(&evaluation), &reports);
        assert_eq!(rows[0], "読み込めた出力なし");
        assert!(rows.contains(&"読込型：なし".into()));
        evaluation.outputs.insert(
            id,
            Err("IGES の厳密読み込みを中止しました（警告 1 件）".into()),
        );
        let rows = lines(node, true, false, Some(&evaluation), &reports);
        assert_eq!(rows[0], "読み込み失敗");
        assert!(rows[2].contains("警告 1 件"));
        assert!(!rows.iter().any(|row| row.contains("部分読み込み")));
    }

    #[test]
    fn import_result_fixture_headless_labels() {
        fn contains_text(shape: &egui::Shape, text: &str) -> bool {
            match shape {
                egui::Shape::Text(printed) => printed.galley.job.text == text,
                egui::Shape::Vec(shapes) => shapes.iter().any(|shape| contains_text(shape, text)),
                _ => false,
            }
        }
        let (graph, id) = graph(NodeKind::ImportMesh);
        let mut evaluation = Evaluation::default();
        evaluation.outputs.insert(
            id,
            Ok(Tree::single(Value::Mesh(Arc::new(Mesh::default())))),
        );
        let reports = ImportReports::new();
        let ctx = egui::Context::default();
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(320., 440.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show(
                        ui,
                        graph.node(id).unwrap(),
                        true,
                        false,
                        Some(&evaluation),
                        &reports,
                    );
                });
            },
        );
        for text in ["読み込み結果", "読込出力：1 件", "読込型：メッシュ 1 件"] {
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|shape| contains_text(&shape.shape, text))
            );
        }
    }

    #[test]
    fn import_result_fixture_3dm_actual_reader_and_cache() {
        struct Scratch(std::path::PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "nodes-import-result-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir(&directory).unwrap();
        let scratch = Scratch(directory);
        let path = scratch.0.join("箱.3dm");
        std::fs::write(
            &path,
            include_bytes!("../../tests/fixtures/rhino/box_rhino8_a80.3dm"),
        )
        .unwrap();
        let (mut graph, id) = graph(NodeKind::Exact3dmImport);
        graph.node_mut(id).unwrap().script = path.to_str().unwrap().into();
        let mut evaluator = Evaluator::default();
        let (first, first_reports) = evaluator.evaluate_with_import_reports(&graph, &|| false);
        assert_eq!(first.outputs[&id].as_ref().unwrap().item_count(), 1);
        assert_eq!(first_reports[&id].total, 0);
        let node = graph.node(id).unwrap();
        let rows = lines(node, true, false, Some(&first), &first_reports);
        assert!(rows.contains(&"読込型：厳密 B-rep 1 件".into()));
        assert!(rows.contains(&"警告：0 件（B-rep）".into()));
        let (second, second_reports) = evaluator.evaluate_with_import_reports(&graph, &|| false);
        assert!(second.node_timings[&id].cached);
        assert!(Arc::ptr_eq(&first_reports[&id], &second_reports[&id]));
        graph.node_mut(id).unwrap().script =
            scratch.0.join("missing.3dm").to_str().unwrap().into();
        let (failed, failed_reports) = evaluator.evaluate_with_import_reports(&graph, &|| false);
        assert!(failed.outputs[&id].is_err());
        assert!(!failed_reports.contains_key(&id));
        graph.node_mut(id).unwrap().off = true;
        let (_, disabled_reports) = evaluator.evaluate_with_import_reports(&graph, &|| false);
        assert!(disabled_reports.is_empty());
    }
}
