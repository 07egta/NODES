//! Finite feedback at the typed function boundary, using the existing Cluster runner.
use super::{FunctionCall, FunctionLibrary, definition, finite_scalar, subset};
use crate::cluster::{MAX_CLUSTER_EVAL_NODES, PartFile};
use crate::model::{DataType, MAX_TOTAL_WEIGHT, NodeKind, Tree};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

pub const MAX_LOOP_STEPS: usize = 1000;
pub const MAX_LOOP_TIME: Duration = Duration::from_secs(2);
pub const MAX_LOOP_NODE_VISITS: usize = 65_536;

/// Feedback maps declared input names to declared output names. All updates
/// are simultaneous. Other arguments retain their initial value or default.
#[derive(Clone, Debug)]
pub struct LoopPlan {
    pub feedback: BTreeMap<String, String>,
    pub max_steps: usize,
    pub time_limit: Duration,
    /// Optional declared Number output: one finite scalar, nonzero means stop.
    /// The predicate is tested after each successful body invocation.
    pub stop_output: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Termination {
    FixedCount,
    ConditionMet,
}

#[derive(Debug, PartialEq)]
pub struct LoopResult {
    pub iterations: usize,
    pub termination: Termination,
    /// All declared outputs of the final iteration, from a single invocation.
    pub outputs: BTreeMap<String, Tree>,
}

#[derive(Clone, Copy)]
enum Stop {
    Cancelled,
    Timeout,
}

impl FunctionLibrary {
    /// Repeat a versioned function with invocation-local state. A stop
    /// condition that is never met is an error, not a successful convergence.
    /// No graph or library mutation, no intermediate result on failure.
    pub fn invoke_loop(
        &self,
        call: FunctionCall,
        plan: &LoopPlan,
        cancel: &dyn Fn() -> bool,
    ) -> Result<LoopResult, String> {
        if !(1..=MAX_LOOP_STEPS).contains(&plan.max_steps)
            || plan.time_limit.is_zero()
            || plan.time_limit > MAX_LOOP_TIME
        {
            return Err("Invalid function loop step or time limit".into());
        }
        let started = Instant::now();
        let stopped = Cell::new(None);
        let should_stop = || {
            if stopped.get().is_none() {
                if cancel() {
                    stopped.set(Some(Stop::Cancelled));
                } else if started.elapsed() >= plan.time_limit {
                    stopped.set(Some(Stop::Timeout));
                }
            }
            stopped.get().is_some()
        };
        let check = || {
            should_stop();
            match stopped.get() {
                Some(Stop::Cancelled) => Err("計算を停止しました。".to_owned()),
                Some(Stop::Timeout) => Err(crate::optimization_nodes::TIMEOUT_ERROR.to_owned()),
                None => Ok(()),
            }
        };
        check()?;
        let body = self
            .get(&call.target)
            .ok_or("Unknown loop function version")?;
        for key in call.arguments.keys() {
            if !body.inputs().iter().any(|input| input.name == *key) {
                return Err(format!("Unknown loop argument: {key}"));
            }
        }
        for (input_name, output_name) in &plan.feedback {
            let input = body
                .inputs()
                .iter()
                .find(|input| input.name == *input_name)
                .ok_or_else(|| format!("Unknown feedback input: {input_name}"))?;
            let output = body
                .outputs()
                .iter()
                .find(|output| output.name == *output_name)
                .ok_or_else(|| format!("Unknown feedback output: {output_name}"))?;
            if !subset(output.kind, input.kind) {
                return Err(format!(
                    "Incompatible feedback: {output_name} -> {input_name}"
                ));
            }
        }
        if let Some(name) = &plan.stop_output
            && !body
                .outputs()
                .iter()
                .any(|output| output.name == *name && output.kind == DataType::Number)
        {
            return Err("Loop stop output must be a declared Number".into());
        }

        // Count the existing runner's worst-case node visits, including each
        // occurrence of a shared nested definition. No additional evaluator.
        let part = &body.stored.part;
        let cost = visit_cost(part, part.root, &mut BTreeMap::new(), &mut BTreeSet::new())?;
        let mut remaining = MAX_LOOP_NODE_VISITS;
        let mut arguments = call.arguments;
        for iteration in 1..=plan.max_steps {
            check()?;
            remaining = remaining
                .checked_sub(cost)
                .ok_or("Function loop node-visit budget exceeded")?;
            if arguments
                .values()
                .fold(0usize, |sum, tree| sum.saturating_add(tree.weight()))
                > MAX_TOTAL_WEIGHT / 2
            {
                return Err("Function loop input weight exceeded".into());
            }
            let result = body.invoke(
                FunctionCall {
                    target: call.target.clone(),
                    arguments: arguments.clone(),
                },
                &should_stop,
            );
            // Translate a cancellation of the body back into the latched
            // reason, even if the underlying callback only fired once.
            check()?;
            let outputs = result?;
            let termination = if let Some(name) = &plan.stop_output {
                let value = outputs.get(name).ok_or("Missing loop stop output")?;
                (finite_scalar(value)? != 0.).then_some(Termination::ConditionMet)
            } else {
                (iteration == plan.max_steps).then_some(Termination::FixedCount)
            };
            check()?;
            if let Some(termination) = termination {
                return Ok(LoopResult {
                    iterations: iteration,
                    termination,
                    outputs,
                });
            }
            if iteration == plan.max_steps {
                break;
            }

            // Bound the projected next input map before cloning feedback trees,
            // including the case where several inputs share one output.
            let mut weight = arguments
                .iter()
                .filter(|(name, _)| !plan.feedback.contains_key(*name))
                .fold(0usize, |sum, (_, tree)| sum.saturating_add(tree.weight()));
            for output in plan.feedback.values() {
                let tree = outputs.get(output).ok_or("Missing feedback output")?;
                weight = weight.saturating_add(tree.weight());
                if weight > MAX_TOTAL_WEIGHT / 2 {
                    return Err("Function loop feedback weight exceeded".into());
                }
            }
            for (input, output) in &plan.feedback {
                check()?;
                let tree = outputs.get(output).ok_or("Missing feedback output")?;
                arguments.insert(input.clone(), tree.clone());
            }
        }
        check()?;
        Err("Function loop stop condition not met within step limit".into())
    }
}

fn visit_cost(
    part: &PartFile,
    id: u64,
    memo: &mut BTreeMap<u64, usize>,
    active: &mut BTreeSet<u64>,
) -> Result<usize, String> {
    if let Some(&cost) = memo.get(&id) {
        return Ok(cost);
    }
    if !active.insert(id) {
        return Err("Recursive function loop definition".into());
    }
    let def = definition(part, id)?;
    let mut cost = def.graph.nodes.len();
    for node in &def.graph.nodes {
        if node.kind == NodeKind::Cluster && !node.off && node.baked.is_none() {
            let child = node.cluster.ok_or("Missing nested loop definition")?;
            cost = cost.saturating_add(visit_cost(part, child, memo, active)?);
        }
        if cost > MAX_CLUSTER_EVAL_NODES {
            return Err("Function loop body exceeds cluster node budget".into());
        }
    }
    active.remove(&id);
    memo.insert(id, cost);
    Ok(cost)
}
