//! Native graph snapshot adapter. The original project is never mutated.
use super::{
    Candidate, GenerationSummary, Observation, SearchConfig, SearchReport, observed,
    search_observed,
};
use crate::engine::{Evaluation, Evaluator};
use crate::model::{Graph, NodeId, NodeKind};
use std::collections::BTreeSet;

/// Each gene controls the unconnected value of a native Number node.
/// Objectives and constraints are scalar outputs, in SearchConfig order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphProblem {
    pub variables: Vec<NodeId>,
    pub objectives: Vec<NodeId>,
    pub constraints: Vec<NodeId>,
}

impl GraphProblem {
    fn validate(&self, graph: &Graph, config: &SearchConfig) -> Result<(), String> {
        if self.variables.len() != config.bounds.len()
            || self.objectives.len() != config.objectives.len()
            || self.constraints.len() != config.constraints.len()
        {
            return Err("グラフの変数・目的・制約の個数が設定と一致しません。".into());
        }
        // Reuse the conservative in-memory graph validation contract. Never
        // enable file/script/cluster capabilities just to evaluate candidates.
        crate::graph_api::validate_safe(graph)?;
        let mut seen = BTreeSet::new();
        for (&id, bound) in self.variables.iter().zip(&config.bounds) {
            let node = graph.node(id).ok_or("探索する数値ノードがありません。")?;
            let input = graph
                .number_control_spec(id)
                .unwrap_or(NodeKind::Number.spec().inputs[0]);
            if !seen.insert(id)
                || node.kind != NodeKind::Number
                || node.off
                || node.baked.is_some()
                || !node.inputs.is_empty()
                || bound.lower < input.min
                || bound.upper > input.max
                || (input.integer && (bound.lower != bound.upper || bound.lower.fract() != 0.))
            {
                return Err("変数は重複しない有効な未接続の数値ノードを指定してください。".into());
            }
        }
        for &id in self.objectives.iter().chain(&self.constraints) {
            let node = graph.node(id).ok_or("評価対象のノードがありません。")?;
            if node.off {
                return Err("評価対象が無効です。".into());
            }
        }
        Ok(())
    }
}

fn scalar(evaluation: &Evaluation, id: NodeId) -> Result<f64, String> {
    let output = evaluation
        .outputs
        .get(&id)
        .ok_or_else(|| format!("ノード {id}: 評価結果がありません。"))?
        .as_ref()
        .map_err(|e| format!("ノード {id}: {e}"))?;
    // Do not silently flatten, average, use the first item or interpret
    // an empty branch as zero.
    if output.branches.len() != 1 || output.item_count() != 1 {
        return Err(format!("ノード {id}: 単一の数値を指定してください。"));
    }
    output
        .branches
        .values()
        .next()
        .and_then(|items| items.first())
        .ok_or_else(|| format!("ノード {id}: 数値がありません。"))?
        .number()
}

/// Evaluate complete connected native graphs through the existing Evaluator.
/// Only its graph-API-safe subset is accepted in this first adapter. A separate
/// cache is reused across candidate edits; the original graph and editor cache
/// are untouched. Errors at requested targets reject that candidate, while
/// unrelated output errors are not treated as objective values.
/// This is a synchronous library entry point, not a desktop solver dialog.
pub fn optimize_graph(
    graph: &Graph,
    problem: &GraphProblem,
    config: &SearchConfig,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<SearchReport, String> {
    optimize_graph_observed(graph, problem, config, cancel, |_| {})
}

/// Graph search with the same ordered progress and cancellation contract as
/// `search_observed`. Run on a worker when called from the desktop.
pub fn optimize_graph_observed(
    graph: &Graph,
    problem: &GraphProblem,
    config: &SearchConfig,
    cancel: &(dyn Fn() -> bool + Sync),
    observe: impl FnMut(&GenerationSummary),
) -> Result<SearchReport, String> {
    config.validate()?;
    problem.validate(graph, config)?;
    let mut snapshot = graph.clone();
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(1);
    search_observed(
        config,
        cancel,
        |genes, stop| evaluate_candidate(&mut snapshot, &mut evaluator, problem, genes, stop),
        observe,
    )
}

fn evaluate_candidate(
    snapshot: &mut Graph,
    evaluator: &mut Evaluator,
    problem: &GraphProblem,
    genes: &[f64],
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<Observation, String> {
    let key = NodeKind::Number.spec().inputs[0].key;
    for (&id, &value) in problem.variables.iter().zip(genes) {
        let node = snapshot
            .node_mut(id)
            .ok_or("探索する数値ノードがありません。")?;
        node.params.insert(key.into(), value);
    }
    let evaluation = evaluator.evaluate(snapshot, stop);
    if evaluation.cancelled || stop() {
        return Err("候補評価を停止しました。".into());
    }
    let objectives = problem
        .objectives
        .iter()
        .map(|&id| scalar(&evaluation, id))
        .collect::<Result<Vec<_>, _>>()?;
    let constraints = problem
        .constraints
        .iter()
        .map(|&id| scalar(&evaluation, id))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Observation {
        objectives,
        constraints,
    })
}

/// Atomically adopt one feasible candidate after fresh CPU graph evaluation.
/// Reject a changed source graph, invalid genes, stale scores or violations.
/// The caller owns the immutable source snapshot and normal undo/revision
/// pipeline. This API is synchronous and does not modify editor history.
pub fn apply_graph_candidate(
    graph: &mut Graph,
    expected: &Graph,
    problem: &GraphProblem,
    config: &SearchConfig,
    candidate: &Candidate,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<(), String> {
    if graph != expected || cancel() {
        return Err("探索元の作品が変更されたか、探索が中断されました。".into());
    }
    config.validate()?;
    problem.validate(graph, config)?;
    if candidate.violation != 0.
        || candidate.genes.len() != config.bounds.len()
        || candidate
            .genes
            .iter()
            .zip(&config.bounds)
            .any(|(&x, b)| !x.is_finite() || x < b.lower || x > b.upper)
    {
        return Err("採用候補の遺伝子または制約が不正です。".into());
    }
    let mut staged = graph.clone();
    let mut evaluator = Evaluator::default();
    evaluator.set_max_threads(1);
    let observation = evaluate_candidate(
        &mut staged,
        &mut evaluator,
        problem,
        &candidate.genes,
        cancel,
    )?;
    let verified = observed(config, candidate.id, candidate.genes.clone(), observation)?;
    if verified.violation != 0.
        || verified.objectives != candidate.objectives
        || verified.constraints != candidate.constraints
        || cancel()
    {
        return Err("候補の再評価が一致しないか、制約に違反しています。".into());
    }
    *graph = staged;
    Ok(())
}
