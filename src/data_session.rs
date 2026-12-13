//! Session-local recording and a clock-independent Data Dam release policy.
//! Only callers that have adopted an evaluation may pass its serial here.
use crate::data_tree::{MAX_DEPTH, validate_topology};
use crate::engine::Evaluation;
use crate::model::{
    DataType, Graph, MAX_ITEMS, Node, NodeId, NodeKind, NodeSpec, Tree, Value, g, i,
};
use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::sync::Arc;

pub const MAX_RECORDS: usize = 1024;
pub const MAX_RECORD_WEIGHT: usize = 32_768;

#[derive(Clone, Debug)]
pub struct Recorder {
    samples: VecDeque<Arc<Tree>>,
    capacity: usize,
    weight: usize,
    branches: usize,
    items: usize,
    last_serial: Option<u64>,
}

fn branch_count(tree: &Tree) -> usize {
    tree.branches.len().max(1)
}

fn record_weight(tree: &Tree) -> usize {
    if tree.branches.is_empty() {
        2
    } else {
        tree.weight().saturating_add(tree.branches.len())
    }
}

fn same_tree(a: &Tree, b: &Tree) -> bool {
    a.branches.len() == b.branches.len()
        && a.branches
            .iter()
            .zip(&b.branches)
            .all(|((pa, va), (pb, vb))| {
                pa == pb
                    && va.len() == vb.len()
                    && va.iter().zip(vb).all(|(a, b)| match (a, b) {
                        (Value::Number(a), Value::Number(b)) => a.to_bits() == b.to_bits(),
                        (Value::Point(a), Value::Point(b)) => {
                            a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits())
                        }
                        // Shared geometry is immutable. Pointer identity avoids
                        // unbounded deep comparisons and approximate equality.
                        (Value::Curve(a), Value::Curve(b)) => Arc::ptr_eq(a, b),
                        (Value::Mesh(a), Value::Mesh(b)) => Arc::ptr_eq(a, b),
                        (Value::Surface(a), Value::Surface(b)) => Arc::ptr_eq(a, b),
                        (Value::Solid(a), Value::Solid(b)) => Arc::ptr_eq(a, b),
                        (Value::Brep(a), Value::Brep(b)) => Arc::ptr_eq(a, b),
                        (Value::Cage(a), Value::Cage(b)) => Arc::ptr_eq(a, b),
                        (Value::Gcode(a), Value::Gcode(b)) => Arc::ptr_eq(a, b),
                        _ => false,
                    })
            })
}

impl Recorder {
    pub fn new(capacity: usize) -> Result<Self, String> {
        if !(1..=MAX_RECORDS).contains(&capacity) {
            return Err("記録件数の上限が無効です。".into());
        }
        Ok(Self {
            samples: VecDeque::new(),
            capacity,
            weight: 0,
            branches: 0,
            items: 0,
            last_serial: None,
        })
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn weight(&self) -> usize {
        self.weight
    }

    /// Reset the session. The caller must also reset on document replacement.
    pub fn reset(&mut self) {
        self.samples.clear();
        self.weight = 0;
        self.branches = 0;
        self.items = 0;
        self.last_serial = None;
    }

    /// Observe one successfully adopted revision. Cancelled, failed and stale
    /// results never change the recorder. The serial is an adoption sequence,
    /// not a wall-clock value or the graph's NodeId.
    pub fn observe(
        &mut self,
        serial: u64,
        evaluation: &Evaluation,
        node: NodeId,
    ) -> Result<bool, String> {
        if evaluation.cancelled || self.last_serial.is_some_and(|old| serial <= old) {
            return Ok(false);
        }
        let tree = evaluation
            .outputs
            .get(&node)
            .ok_or("記録元の計算結果がありません。")?
            .as_ref()
            .map_err(Clone::clone)?;
        let changed = self.record_tree(tree)?;
        self.last_serial = Some(serial);
        Ok(changed)
    }

    fn record_tree(&mut self, tree: &Tree) -> Result<bool, String> {
        validate_topology(tree)?;
        if tree.branches.keys().any(|path| path.len() >= MAX_DEPTH) {
            return Err("記録の枝階層が深すぎます。".into());
        }
        let weight = record_weight(tree);
        let branches = branch_count(tree);
        let items = tree.item_count();
        if weight > MAX_RECORD_WEIGHT || branches > MAX_ITEMS || items > MAX_ITEMS {
            return Err("1回の記録が容量上限を超えました。".into());
        }
        if self.samples.back().is_some_and(|old| same_tree(old, tree)) {
            return Ok(false);
        }

        // Only mutate after all fallible validation. Bound the entire history
        // before cloning a sample, including the path prefix and empty trees.
        while self.samples.len() >= self.capacity
            || self.weight.saturating_add(weight) > MAX_RECORD_WEIGHT
            || self.branches.saturating_add(branches) > MAX_ITEMS
            || self.items.saturating_add(items) > MAX_ITEMS
        {
            self.evict_one()?;
        }
        self.samples.push_back(Arc::new(tree.clone()));
        self.weight += weight;
        self.branches += branches;
        self.items += items;
        Ok(true)
    }

    fn evict_one(&mut self) -> Result<(), String> {
        let old = self.samples.pop_front().ok_or("記録容量が不正です。")?;
        self.weight -= record_weight(&old);
        self.branches -= branch_count(&old);
        self.items -= old.item_count();
        Ok(())
    }

    fn set_capacity(&mut self, capacity: usize) -> Result<(), String> {
        if !(1..=MAX_RECORDS).contains(&capacity) {
            return Err("記録件数の上限が無効です。".into());
        }
        self.capacity = capacity;
        while self.samples.len() > capacity {
            self.evict_one()?;
        }
        Ok(())
    }

    /// Oldest retained sample has index 0; each original path is prefixed by
    /// that sample index. Empty branches and a completely empty sample survive.
    pub fn snapshot(&self) -> Result<Tree, String> {
        let mut result = Tree::default();
        for (index, tree) in self.samples.iter().enumerate() {
            if tree.branches.is_empty() {
                result.branches.insert(vec![index as u32], Vec::new());
            }
            for (path, values) in &tree.branches {
                let mut prefixed = vec![index as u32];
                prefixed.extend_from_slice(path);
                result.branches.insert(prefixed, values.clone());
            }
        }
        validate_topology(&result)?;
        Ok(result)
    }

    /// Explicitly publish a saved native snapshot without modifying evaluation
    /// or the UI-only recorder owned by PR #1160. The baked codec may reject
    /// unsupported geometry types; on failure the graph is unchanged.
    pub fn publish_fixed(&self, graph: &mut Graph, position: [f32; 2]) -> Result<NodeId, String> {
        let tree = self.snapshot()?;
        let mut candidate = graph.clone();
        let id = candidate.add(NodeKind::Reroute, position)?;
        candidate.bake_node(id, &tree)?;
        candidate
            .node_mut(id)
            .ok_or("記録ノードがありません。")?
            .name = "データ記録（固定）".into();
        candidate.validate()?;
        *graph = candidate;
        Ok(id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseMode {
    Manual,
    Automatic { interval_ms: u64 },
}

/// Policy only. The held Tree and evaluator scheduling are owned by the Data
/// Dam implementation. Caller supplies monotonic logical time and a button
/// counter; no system clock, sleeps, or background thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReleaseClock {
    last_now: Option<u64>,
    last_manual: u64,
    mode: Option<ReleaseMode>,
    last_release: Option<u64>,
}

impl ReleaseClock {
    /// Produce a candidate state. Commit it only after the release evaluation
    /// is successfully adopted; retrying the same inputs is deterministic.
    /// Automatic mode releases immediately on entry, then at most once per
    /// interval. Button presses also release immediately and reset the interval.
    pub fn plan(
        self,
        mode: ReleaseMode,
        now_ms: u64,
        manual_counter: u64,
    ) -> Result<(Self, bool), String> {
        if self.last_now.is_some_and(|last| now_ms < last) || manual_counter < self.last_manual {
            return Err("時刻または更新カウンターが逆行しました。".into());
        }
        let changed = self.mode != Some(mode);
        let pressed = manual_counter > self.last_manual;
        let automatic = match mode {
            ReleaseMode::Manual => false,
            ReleaseMode::Automatic { interval_ms } => {
                if interval_ms == 0 {
                    return Err("自動更新間隔は 1 ms 以上にしてください。".into());
                }
                changed
                    || self
                        .last_release
                        .is_none_or(|last| now_ms - last >= interval_ms)
            }
        };
        let release = pressed || automatic;
        let next = Self {
            last_now: Some(now_ms),
            last_manual: manual_counter,
            mode: Some(mode),
            last_release: if release {
                Some(now_ms)
            } else {
                self.last_release
            },
        };
        Ok((next, release))
    }
}

pub(crate) const MAX_ACTIVE_RECORDERS: usize = 16;

pub(crate) static RECORDER_SPEC: NodeSpec = NodeSpec {
    label: "データレコーダー",
    category: "データ",
    description: "入力が変化するたびに枝を保持します。容量を超える古い記録を破棄し、リセット番号を変更すると記録を初期化します。作品を開き直すと記録は初期化されます。",
    keywords: "data recorder history record データ 記録 履歴 レコーダー",
    inputs: &[
        g("data", "データ", DataType::Any),
        i("capacity", "記録件数", 64., 1., MAX_RECORDS as f64),
        i("reset", "リセット番号", 0., 0., 1_000_000.),
    ],
    output: DataType::Any,
};

#[derive(Clone)]
pub(crate) struct GraphRecorder {
    recorder: Recorder,
    reset: u64,
    source: Option<NodeId>,
}

fn scalar(tree: &Tree) -> Result<f64, String> {
    if tree.item_count() != 1 {
        return Err("記録件数とリセット番号は単一の数値が必要です。".into());
    }
    tree.branches
        .values()
        .flatten()
        .next()
        .ok_or_else(|| "記録設定がありません。".to_string())?
        .number()
}

pub(crate) fn evaluate_recorder(
    node: &Node,
    outputs: &BTreeMap<NodeId, Result<Tree, String>>,
    previous: Option<&GraphRecorder>,
    cancel: &dyn Fn() -> bool,
) -> Result<(GraphRecorder, Tree), String> {
    let inputs = crate::engine::node_inputs(node, outputs, cancel)?;
    let data = inputs.first().ok_or("記録データがありません。")?;
    let capacity = scalar(inputs.get(1).ok_or("記録件数がありません。")?)? as usize;
    let reset = scalar(inputs.get(2).ok_or("リセット番号がありません。")?)? as u64;
    let source = node.inputs.get("data").copied();
    let mut state =
        if let Some(previous) = previous.filter(|p| p.reset == reset && p.source == source) {
            previous.clone()
        } else {
            GraphRecorder {
                recorder: Recorder::new(capacity)?,
                reset,
                source,
            }
        };
    state.recorder.set_capacity(capacity)?;
    crate::engine::cancelled(cancel)?;
    state.recorder.record_tree(data)?;
    let snapshot = crate::engine::checked_tree(state.recorder.snapshot()?, cancel)?;
    Ok((state, snapshot))
}
