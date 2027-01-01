//! NODES3D の作品 (`.morph`) を読み、本物の計算エンジンで評価して平らな線を取り出す。

use crate::shape::Polyline;
use nodes::{
    engine::Evaluator,
    model::{Graph, NodeKind, Value},
    persistence::decode_project,
};

/// 評価して得た線と、利用者へ伝える数。
#[derive(Debug, Default)]
pub struct Drawing {
    pub lines: Vec<Polyline>,
    /// 計算したノードの数。
    pub nodes: usize,
    /// 平らな曲線ではないため使わなかったデータの数。
    pub skipped: usize,
    /// XY 平面へ投影した（高さがそろっていなかった）。
    pub flattened: bool,
}

pub fn read(bytes: &[u8]) -> Result<Graph, String> {
    decode_project(bytes).map(|project| project.graph)
}

pub fn evaluate(graph: &Graph, cancel: &(dyn Fn() -> bool + Sync)) -> Result<Drawing, String> {
    let evaluation = Evaluator::default().evaluate(graph, cancel);
    if evaluation.cancelled {
        return Err("中止しました。".into());
    }
    let mut drawing = Drawing {
        nodes: evaluation.outputs.len(),
        ..Drawing::default()
    };
    let mut height = None;
    let mut found = false;
    for node in graph.nodes.iter().filter(|n| n.kind == NodeKind::Output) {
        found = true;
        let tree = match evaluation.outputs.get(&node.id) {
            Some(Ok(tree)) => tree,
            Some(Err(error)) => return Err(first_failure(graph, &evaluation, error)),
            None => continue,
        };
        for value in tree.branches.values().flatten() {
            let Value::Curve(curve) = value else {
                drawing.skipped += 1;
                continue;
            };
            let mut points = Vec::with_capacity(curve.points.len());
            for p in &curve.points {
                let z = *height.get_or_insert(p[2]);
                drawing.flattened |= (p[2] - z).abs() > 1e-3;
                points.push([p[0], p[1]]);
            }
            let mut closed = curve.closed;
            if points.len() > 3 && points.first() == points.last() {
                points.pop();
                closed = true;
            }
            drawing.lines.push(Polyline { points, closed });
        }
    }
    if !found {
        return Err(
            "グラフに「出力」ノードがありません。模様の曲線を「出力」へつないでください。".into(),
        );
    }
    Ok(drawing)
}

/// 「出力」のエラーは上流の写しなので、最初に失敗したノードの名前と理由を返す。
fn first_failure(graph: &Graph, evaluation: &nodes::engine::Evaluation, last: &str) -> String {
    graph
        .nodes
        .iter()
        .filter(|n| n.kind != NodeKind::Output)
        .find_map(|n| match evaluation.outputs.get(&n.id) {
            Some(Err(error)) => Some(format!("ノード「{}」: {error}", n.name)),
            _ => None,
        })
        .unwrap_or_else(|| last.to_string())
}
