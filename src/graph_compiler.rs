//! Guarded, opt-in scalar graph compilation. No graph or output is rewritten.
//!
//! The immutable plan recognizes only audited pure, single-output Number kernels.
//! It folds successful constants and interns ordered operands; every fast result
//! is guarded by the actual published upstream trees, not speculative values.
//! All other cases use the reference evaluator, including every error path.

use crate::engine;
use crate::model::{DataType, Graph, Node, NodeId, NodeKind, Tree, Value};
use std::cell::Cell;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ScalarOp {
    Number,
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl ScalarOp {
    fn lower(kind: NodeKind) -> Option<Self> {
        Some(match kind {
            NodeKind::Number => Self::Number,
            NodeKind::Add => Self::Add,
            NodeKind::Subtract => Self::Subtract,
            NodeKind::Multiply => Self::Multiply,
            NodeKind::Divide => Self::Divide,
            _ => return None,
        })
    }

    fn kind(self) -> NodeKind {
        match self {
            Self::Number => NodeKind::Number,
            Self::Add => NodeKind::Add,
            Self::Subtract => NodeKind::Subtract,
            Self::Multiply => NodeKind::Multiply,
            Self::Divide => NodeKind::Divide,
        }
    }

    fn arity(self) -> usize {
        if self == Self::Number { 1 } else { 2 }
    }
}

/// Literals are bit patterns, not f64 equality: -0 is distinct from +0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Operand {
    Literal(u64),
    Source(NodeId),
}

#[derive(Clone, Copy, Debug)]
struct Folded {
    inputs: [u64; 2],
    output: u64,
}

#[derive(Debug)]
struct Instruction {
    op: ScalarOp,
    operands: [Operand; 2],
    folded: Option<Folded>,
    representative: Option<NodeId>,
}

impl Instruction {
    fn lower(node: &Node) -> Option<Self> {
        let op = ScalarOp::lower(node.kind)?;
        let spec = node.kind.spec();
        let ports = spec.inputs;
        if node.off
            || node.baked.is_some()
            || node.cluster.is_some()
            || !node.script.is_empty()
            || spec.output != DataType::Number
            || ports.len() != op.arity()
            || ports
                .iter()
                .any(|s| s.kind != DataType::Number || s.default.is_none())
            || node
                .params
                .keys()
                .any(|key| !ports.iter().any(|s| s.key == key.as_str()))
        {
            // Includes every explicit matching mode and input tree transform.
            return None;
        }
        let mut operands = [Operand::Literal(0); 2];
        for (operand, port) in operands.iter_mut().zip(ports) {
            *operand = if let Some(&id) = node.inputs.get(port.key) {
                Operand::Source(id)
            } else {
                let value = node.params.get(port.key).copied().or(port.default)?;
                Operand::Literal(value.to_bits())
            };
        }
        Some(Self {
            op,
            operands,
            folded: None,
            representative: None,
        })
    }

    fn resolve(&self, read: impl Fn(NodeId) -> Option<u64>) -> Option<[u64; 2]> {
        let mut bits = [0; 2];
        for ((slot, operand), spec) in bits
            .iter_mut()
            .zip(&self.operands)
            .zip(self.op.kind().spec().inputs)
        {
            *slot = match *operand {
                Operand::Literal(bits) => bits,
                Operand::Source(id) => read(id)?,
            };
            let value = f64::from_bits(*slot);
            if !value.is_finite()
                || value < spec.min
                || value > spec.max
                || (spec.integer && value.fract() != 0.)
            {
                // Let the reference path produce its original port diagnostic.
                return None;
            }
        }
        Some(bits)
    }
}

/// Reuse the reference item kernel, including exact arithmetic and rejection
/// rules. Failure is never folded or reused. No reassociation or FMA.
fn kernel(op: ScalarOp, bits: [u64; 2], cancel: &dyn Fn() -> bool) -> Option<u64> {
    let values = bits.map(|bits| Value::Number(f64::from_bits(bits)));
    let args = [&values[0], &values[1]];
    let result = engine::run(op.kind(), &args[..op.arity()], cancel).ok()?;
    match result.as_slice() {
        [Value::Number(value)] if value.is_finite() => Some(value.to_bits()),
        _ => None,
    }
}

/// Only the ordinary single-item root tree is eligible. Never flatten, graft,
/// truncate, coerce, or silently discard empty paths or upstream errors.
fn root_scalar(tree: &Tree) -> Option<u64> {
    if tree.branches.len() != 1 {
        return None;
    }
    let (path, values) = tree.branches.first_key_value()?;
    if path.as_slice() != [0] {
        return None;
    }
    match values.as_slice() {
        [Value::Number(value)] if value.is_finite() => Some(value.to_bits()),
        _ => None,
    }
}

/// Compile-time eligibility, not a guarantee that a runtime guard will pass.
/// Exact scalar f64 has no implicit SIMD or approximate GPU conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionTarget {
    Reference,
    GuardedCpuF64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanStats {
    pub instructions: usize,
    pub reference_nodes: usize,
    pub folded: usize,
    pub fold_reuses: usize,
    pub common_expressions: usize,
}

/// Borrowing the graph prevents stale plans after parameter or wire edits.
/// The temporary maps are bounded by the native graph's MAX_NODES limit.
/// No persistence fields, GPU dispatch, or evaluator cache keys are changed.
#[derive(Debug)]
pub struct ScalarPlan<'a> {
    graph: &'a Graph,
    // Sorted by stable native ID; sparse IDs never allocate an ID-sized array.
    instructions: Vec<(NodeId, Instruction)>,
    stats: PlanStats,
}

impl<'a> ScalarPlan<'a> {
    /// Use the same structural validation/topological order as the evaluator.
    /// Unrecognized nodes are opaque boundaries, not assumed pure.
    pub fn compile(graph: &'a Graph, cancel: &dyn Fn() -> bool) -> Result<Self, String> {
        // A one-shot cancellation remains latched even if a reference kernel
        // consumes it during speculative constant folding.
        let stopped = Cell::new(false);
        let stop = || {
            if !stopped.get() && cancel() {
                stopped.set(true);
            }
            stopped.get()
        };
        engine::cancelled(&stop)?;
        let order = graph.topological_nodes()?;
        let mut instructions: BTreeMap<NodeId, Instruction> = BTreeMap::new();
        let mut folded_values = BTreeMap::new();
        let mut common = BTreeMap::new();
        let mut stats = PlanStats::default();
        for node in order {
            engine::cancelled(&stop)?;
            let Some(mut instruction) = Instruction::lower(node) else {
                continue;
            };
            let signature = (instruction.op, instruction.operands);
            if let Some(&id) = common.get(&signature) {
                instruction.representative = Some(id);
                stats.common_expressions += 1;
            } else {
                common.insert(signature, node.id);
            }
            if let Some(bits) = instruction.resolve(|id| {
                instructions
                    .get(&id)
                    .and_then(|prior| prior.folded)
                    .map(|folded| folded.output)
            }) {
                let key = (instruction.op, bits);
                let result = if let Some(&value) = folded_values.get(&key) {
                    stats.fold_reuses += 1;
                    Some(value)
                } else {
                    let value = kernel(instruction.op, bits, &stop);
                    if let Some(value) = value {
                        folded_values.insert(key, value);
                    }
                    value
                };
                if let Some(output) = result {
                    instruction.folded = Some(Folded {
                        inputs: bits,
                        output,
                    });
                    stats.folded += 1;
                }
            }
            instructions.insert(node.id, instruction);
        }
        engine::cancelled(&stop)?;
        stats.instructions = instructions.len();
        stats.reference_nodes = graph.nodes.len() - stats.instructions;
        Ok(Self {
            graph,
            instructions: instructions.into_iter().collect(),
            stats,
        })
    }

    pub fn stats(&self) -> PlanStats {
        self.stats
    }

    /// The conservative default for unsupported or unknown IDs is Reference.
    pub fn target(&self, id: NodeId) -> ExecutionTarget {
        if self.instruction(id).is_some() {
            ExecutionTarget::GuardedCpuF64
        } else {
            ExecutionTarget::Reference
        }
    }

    /// Retained plan object and vector capacity in bytes. Excludes the borrowed
    /// graph, allocator overhead, temporary compilation maps and evaluator RSS.
    pub fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.instructions.capacity() * std::mem::size_of::<(NodeId, Instruction)>()
    }

    fn instruction(&self, id: NodeId) -> Option<&Instruction> {
        let index = self
            .instructions
            .binary_search_by_key(&id, |(node_id, _)| *node_id)
            .ok()?;
        Some(&self.instructions[index].1)
    }

    pub(crate) fn graph(&self) -> &'a Graph {
        self.graph
    }

    /// Fast successful root-scalar path. The ordinary evaluator still publishes
    /// every node and applies its aggregate weight budget in its original order.
    pub(crate) fn try_evaluate(
        &self,
        id: NodeId,
        outputs: &BTreeMap<NodeId, Result<Tree, String>>,
        cancel: &dyn Fn() -> bool,
    ) -> Option<Result<Tree, String>> {
        let instruction = self.instruction(id)?;
        if cancel() {
            return None;
        }
        let read = |id| root_scalar(outputs.get(&id)?.as_ref().ok()?);
        let bits = instruction.resolve(read)?;
        let value = if let Some(folded) = instruction.folded.filter(|f| f.inputs == bits) {
            folded.output
        } else if let Some(value) = instruction.representative.and_then(read) {
            // Only a successful, already-published equivalent can be reused.
            // Concurrent misses in the same batch simply use the normal kernel.
            value
        } else {
            kernel(instruction.op, bits, cancel)?
        };
        Some(engine::checked_tree(
            Tree::single(Value::Number(f64::from_bits(value))),
            cancel,
        ))
    }
}
