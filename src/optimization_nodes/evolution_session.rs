//! Explicit, bounded OptEvolution sessions. Normal graph evaluation keeps its
//! serial behavior; the interactive caller may opt into candidate parallelism.
use super::{Budget, MAX_GENES, evolve_observed, scalar};
use crate::{
    engine::{Evaluation, node_inputs},
    expr,
    model::{Graph, Node, NodeId, NodeKind, Tree},
};
use std::{
    borrow::Cow,
    collections::BTreeSet,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const INTERACTIVE_METHOD_ERROR: &str = "対話探索は遺伝的解法（0）のみ対応しています。CMA-ES / NSGA-II は通常のノード評価で実行してください。";

#[derive(Clone, Debug, PartialEq)]
pub struct GenerationProgress {
    /// Zero denotes the initial population, not an empty generation.
    pub generation: usize,
    pub generations: usize,
    pub evaluations: usize,
    /// Original (not negated) objective value.
    pub best_score: f64,
    pub genes: Vec<f64>,
}

/// A small immutable copy of the effective inputs of an already-evaluated node.
pub struct EvolutionRequest {
    inputs: Vec<Tree>,
    script: String,
}

impl EvolutionRequest {
    /// The caller must pair the node and evaluation at the same graph revision.
    /// Preflight before copying: no large upstream geometry/list is retained.
    pub fn prepare(node: &Node, evaluation: &Evaluation) -> Result<Self, String> {
        if node.kind != NodeKind::OptEvolution
            || node.off
            || node.baked.is_some()
            || evaluation.cancelled
        {
            return Err("有効な進化ソルバーと最新の評価が必要です。".into());
        }
        for source in node.inputs.values() {
            if let Some(Ok(tree)) = evaluation.outputs.get(source)
                && (tree.branches.len() > MAX_GENES || tree.item_count() > MAX_GENES)
            {
                return Err("対話探索の入力は最大4個の数値です。".into());
            }
        }
        let inputs: Vec<Tree> = node_inputs(node, &evaluation.outputs, &|| false)?
            .into_iter()
            .map(Cow::into_owned)
            .collect();
        if super::evolution_method(&inputs)? != 0 {
            return Err(INTERACTIVE_METHOD_ERROR.into());
        }
        Ok(Self {
            inputs,
            script: node.script.clone(),
        })
    }

    /// Run on a worker, never the GUI thread. Reports complete generations in
    /// index order. Cancellation/timeout returns an error, not an adoptable result.
    pub fn run(
        &self,
        workers: usize,
        stop: &AtomicBool,
        observe: impl FnMut(GenerationProgress),
    ) -> Result<Vec<f64>, String> {
        if super::evolution_method(&self.inputs)? != 0 {
            return Err(INTERACTIVE_METHOD_ERROR.into());
        }
        let limit = scalar(&self.inputs, 6)?;
        if !(1. ..=2000.).contains(&limit) || limit.fract() != 0. {
            return Err("時間上限が無効です。".into());
        }
        let deadline = Instant::now() + Duration::from_millis(limit as u64);
        self.run_until(workers, stop, deadline, observe)
    }

    fn run_until(
        &self,
        workers: usize,
        stop: &AtomicBool,
        deadline: Instant,
        mut observe: impl FnMut(GenerationProgress),
    ) -> Result<Vec<f64>, String> {
        let budget = Budget {
            deadline,
            cancel: &|| stop.load(Ordering::Relaxed),
        };
        budget.check()?;
        let f = expr::parse(&self.script)?;
        evolve_observed(
            &self.inputs,
            &f,
            &budget,
            workers.clamp(1, 8),
            Some(stop),
            &mut observe,
        )
    }
}

fn score(f: &expr::Expr, genes: &[f64], maximize: bool) -> f64 {
    let mut vars = [0.; 4];
    for (slot, &gene) in vars.iter_mut().zip(genes) {
        *slot = gene;
    }
    let value = match f.eval(vars) {
        Ok(value) if value.is_finite() => value,
        _ => return f64::INFINITY,
    };
    if maximize { -value } else { value }
}

/// Candidate RNG and selection remain on the calling thread. Worker completion
/// order cannot affect scores, tie breaks or the random stream.
pub(super) fn score_batch(
    f: &expr::Expr,
    population: &[Vec<f64>],
    maximize: bool,
    budget: &Budget<'_>,
    workers: usize,
    stop: Option<&AtomicBool>,
) -> Result<Vec<f64>, String> {
    budget.check()?;
    if workers <= 1 || population.len() < 8 {
        let mut scores = Vec::with_capacity(population.len());
        for genes in population {
            budget.check()?;
            scores.push(score(f, genes, maximize));
            budget.check()?;
        }
        return Ok(scores);
    }
    let chunk = population.len().div_ceil(workers.clamp(1, 8));
    let deadline = budget.deadline;
    let scores = thread::scope(|scope| {
        let mut tasks = Vec::new();
        for genes in population.chunks(chunk) {
            let task = thread::Builder::new().spawn_scoped(scope, move || {
                let mut values = Vec::with_capacity(genes.len());
                for gene in genes {
                    if stop.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                        return Err("探索を中断しました。".into());
                    }
                    if Instant::now() >= deadline {
                        return Err(super::TIMEOUT_ERROR.into());
                    }
                    values.push(score(f, gene, maximize));
                }
                Ok::<_, String>(values)
            });
            match task {
                Ok(task) => tasks.push(task),
                Err(_) => {
                    // All already-started chunks are joined by the scope.
                    return Err("候補評価スレッドを開始できません。".to_string());
                }
            }
        }
        let mut out = Vec::with_capacity(population.len());
        let mut error = None;
        for task in tasks {
            match task.join() {
                Ok(Ok(values)) => out.extend(values),
                Ok(Err(e)) => {
                    error.get_or_insert(e);
                }
                Err(_) => {
                    error.get_or_insert_with(|| "候補評価スレッドが停止しました。".into());
                }
            }
        }
        error.map_or(Ok(out), Err)
    })?;
    budget.check()?;
    Ok(scores)
}

/// Apply an explicitly ordered list of gene targets, all or nothing. No implicit
/// mapping by graph order, clamping, rounding, rewiring or new history mechanism.
/// The caller must enforce the source revision and use its normal undo pipeline.
pub fn apply_genes(graph: &mut Graph, ids: &[NodeId], genes: &[f64]) -> Result<(), String> {
    if genes.is_empty() || genes.len() > MAX_GENES || ids.len() != genes.len() {
        return Err("遺伝子と対象スライダーの個数を揃えてください。".into());
    }
    let mut seen = BTreeSet::new();
    for (&id, &value) in ids.iter().zip(genes) {
        let node = graph.node(id).ok_or("対象スライダーがありません。")?;
        if !seen.insert(id)
            || node.kind != NodeKind::Number
            || node.off
            || node.baked.is_some()
            || !node.inputs.is_empty()
        {
            return Err("対象は重複のない有効な独立数値ノードにしてください。".into());
        }
        let spec = graph
            .number_control_spec(id)
            .unwrap_or(NodeKind::Number.spec().inputs[0]);
        if !value.is_finite()
            || value < spec.min
            || value > spec.max
            || (spec.integer && value.fract() != 0.)
        {
            return Err(format!(
                "#{id}: 遺伝子がスライダーの範囲・整数条件に適合しません。"
            ));
        }
    }
    for (&id, &value) in ids.iter().zip(genes) {
        // Existence and uniqueness checked above; no external mutation is possible.
        graph
            .node_mut(id)
            .expect("validated slider")
            .params
            .insert("value".into(), value);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::Evaluator, model::Value};

    /// Result checks must not depend on how fast the test machine is.
    fn relaxed() -> Instant {
        Instant::now() + Duration::from_secs(120)
    }

    fn request(population: f64) -> EvolutionRequest {
        let mut graph = Graph::default();
        let lo = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let hi = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let id = graph.add(NodeKind::OptEvolution, [0., 0.]).unwrap();
        graph
            .node_mut(lo)
            .unwrap()
            .params
            .insert("value".into(), -10.);
        graph
            .node_mut(hi)
            .unwrap()
            .params
            .insert("value".into(), 10.);
        graph.connect(lo, id, "lower").unwrap();
        graph.connect(hi, id, "upper").unwrap();
        let node = graph.node_mut(id).unwrap();
        node.script = "(x - 3)^2".into();
        node.params.insert("population".into(), population);
        node.params.insert("generations".into(), 40.);
        node.params.insert("seed".into(), 7.);
        node.params.insert("time_ms".into(), 2000.);
        // Real evaluator supplies the bound values (including transforms).
        let result = Evaluator::default().evaluate(&graph, &|| false);
        let req = EvolutionRequest::prepare(graph.node(id).unwrap(), &result).unwrap();
        assert!(result.outputs[&id].is_ok());
        assert_eq!(req.inputs[0], Tree::single(Value::Number(-10.)));
        assert_eq!(req.inputs.len(), 8);
        assert_eq!(req.inputs[6], Tree::single(Value::Number(2000.)));
        assert_eq!(req.inputs[7], Tree::single(Value::Number(0.)));
        req
    }

    #[test]
    fn ordered_parallel_history_matches_serial_and_known_optimum() {
        let req = request(24.);
        let stop = AtomicBool::new(false);
        let mut serial = Vec::new();
        let a = req
            .run_until(1, &stop, relaxed(), |p| serial.push(p))
            .unwrap();
        let mut parallel = Vec::new();
        let b = req
            .run_until(4, &stop, relaxed(), |p| parallel.push(p))
            .unwrap();
        assert_eq!(a, b);
        assert_eq!(serial, parallel);
        assert_eq!(serial.len(), 41);
        assert_eq!(serial[40].evaluations, 41 * 24);
        assert!((a[0] - 3.).abs() < 0.5, "{a:?}");
        assert!(
            serial
                .windows(2)
                .all(|w| w[1].best_score <= w[0].best_score)
        );
    }

    #[test]
    fn fixed_bounds_maximization_reports_original_objective_and_ordered_history() {
        let mut req = request(24.);
        req.inputs[0] = Tree::single(Value::Number(3.));
        req.inputs[1] = Tree::single(Value::Number(3.));
        req.inputs[5] = Tree::single(Value::Number(1.));
        req.script = "7 - (x - 3)^2".into();
        let stop = AtomicBool::new(false);
        let mut history = Vec::new();
        let genes = req
            .run_until(4, &stop, relaxed(), |p| history.push(p))
            .unwrap();
        assert_eq!(genes, vec![3.]);
        assert_eq!(history.len(), 41);
        for (generation, progress) in history.iter().enumerate() {
            assert_eq!(progress.generation, generation);
            assert_eq!(progress.evaluations, (generation + 1) * 24);
            assert_eq!(progress.best_score, 7.);
            assert_eq!(progress.genes, genes);
        }
    }

    #[test]
    fn non_genetic_method_is_rejected_explicitly() {
        let mut req = request(24.);
        req.inputs[7] = Tree::single(Value::Number(1.));
        let error = req.run(1, &AtomicBool::new(false), |_| {}).unwrap_err();
        assert!(error.contains("遺伝的解法"), "{error}");
    }

    #[test]
    fn cancellation_during_observation_never_returns_adoptable_genes() {
        let req = request(24.);
        let stop = AtomicBool::new(false);
        let mut count = 0;
        let result = req.run(2, &stop, |_| {
            count += 1;
            stop.store(true, Ordering::Relaxed);
        });
        assert!(result.is_err());
        assert_eq!(count, 1);
    }

    #[test]
    fn adoption_is_atomic_and_does_not_clamp_or_rewire() {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let b = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let before = graph.clone();
        assert!(apply_genes(&mut graph, &[a, a], &[2., 3.]).is_err());
        assert!(apply_genes(&mut graph, &[a, b], &[2., 1e9]).is_err());
        assert_eq!(before, graph);
        apply_genes(&mut graph, &[b, a], &[3., -2.]).unwrap();
        assert_eq!(graph.node(a).unwrap().params["value"], -2.);
        assert_eq!(graph.node(b).unwrap().params["value"], 3.);
    }

    #[test]
    #[ignore = "manual wall-clock benchmark; run in release mode"]
    fn candidate_wall_clock() {
        for population in [8., 24., 64.] {
            let req = request(population);
            let stop = AtomicBool::new(false);
            let expected = req.run(1, &stop, |_| {}).unwrap();
            for workers in [1, 2, 4, 8] {
                for sample in 0..6 {
                    let start = Instant::now();
                    let actual = req.run(workers, &stop, |_| {}).unwrap();
                    let elapsed = start.elapsed();
                    assert_eq!(actual, expected);
                    if sample != 0 {
                        eprintln!(
                            "population={population} workers={workers} sample={sample} wall_us={}",
                            elapsed.as_micros()
                        );
                    }
                }
            }
        }
    }
}
