//! Typed, independently versioned function contracts over existing cluster definitions.
//!
//! A function owns a validated part snapshot; calls never mutate the source project.
//! This is a library API, not a new NodeKind or a replacement for the cluster evaluator.
use crate::cluster::{self, ClusterDef, PartFile};
use crate::model::{DataType, Graph, MAX_TOTAL_WEIGHT, NodeId, NodeKind, Tree, Value};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub mod structured_loop;

pub const FUNCTION_SCHEMA_VERSION: u32 = 1;
pub const MAX_FUNCTION_BYTES: usize = cluster::MAX_PART_BYTES + 64 * 1024;
pub const MAX_FUNCTION_OUTPUTS: usize = 32;
pub const MAX_FUNCTION_DEFINITIONS: usize = 64;
const FORMAT: &str = "nodes-function-graph";
const MAX_KEY_BYTES: usize = 128;

/// Exact identity of a published contract. Major zero is reserved.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionRef {
    pub id: String,
    pub major: u32,
    pub minor: u32,
}

/// Defaults are portable literal trees, independent of the inner nodes' slider defaults.
/// A missing default is a required argument; EmptyTree is an explicitly supplied value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArgumentDefault {
    Number(f64),
    Point([f64; 3]),
    EmptyTree,
}

impl ArgumentDefault {
    fn tree(&self) -> Tree {
        match self {
            Self::Number(value) => Tree::single(Value::Number(*value)),
            Self::Point(value) => Tree::single(Value::Point(*value)),
            Self::EmptyTree => Tree::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionInput {
    pub name: String,
    /// Index in the root ClusterDef's exposed input list, not a display label.
    pub slot: usize,
    pub kind: DataType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<ArgumentDefault>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionOutput {
    pub name: String,
    /// Primary output of an inner node of the root definition.
    pub node: NodeId,
    pub kind: DataType,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredFunction {
    format: String,
    schema_version: u32,
    reference: FunctionRef,
    inputs: Vec<FunctionInput>,
    outputs: Vec<FunctionOutput>,
    part: PartFile,
}

/// A validated, immutable snapshot. Use encode/decode for the standalone envelope;
/// the existing .morph and .morphpart schemas do not change.
#[derive(Clone, Debug)]
pub struct FunctionDefinition {
    stored: StoredFunction,
}

#[derive(Debug)]
pub struct FunctionCall {
    pub target: FunctionRef,
    pub arguments: BTreeMap<String, Tree>,
}

/// Explicit version resolution. Registering an already used identity is an error,
/// even if the caller supplies an otherwise valid replacement.
#[derive(Default)]
pub struct FunctionLibrary {
    definitions: BTreeMap<FunctionRef, FunctionDefinition>,
}

impl FunctionLibrary {
    pub fn register(&mut self, definition: FunctionDefinition) -> Result<(), String> {
        if self.definitions.contains_key(definition.reference()) {
            return Err("関数の ID とバージョンが既に登録されています。".into());
        }
        if self.definitions.len() >= MAX_FUNCTION_DEFINITIONS {
            return Err("関数定義数が上限を超えました。".into());
        }
        self.definitions
            .insert(definition.reference().clone(), definition);
        Ok(())
    }

    pub fn get(&self, reference: &FunctionRef) -> Option<&FunctionDefinition> {
        self.definitions.get(reference)
    }

    pub fn invoke(
        &self,
        call: FunctionCall,
        cancel: &dyn Fn() -> bool,
    ) -> Result<BTreeMap<String, Tree>, String> {
        self.get(&call.target)
            .ok_or("指定された関数のバージョンが登録されていません。")?
            .invoke(call, cancel)
    }

    /// Select a versioned function using a single finite numeric condition.
    /// Both declared output contracts must agree by name and type; only the
    /// selected branch's argument builder and graph execute. This is a callable
    /// boundary, not an arbitrary graph-wire conditional or a new evaluator.
    pub fn invoke_if(
        &self,
        condition: &Tree,
        when_true: &FunctionRef,
        when_false: &FunctionRef,
        arguments: impl FnOnce(
            &FunctionRef,
            &dyn Fn() -> bool,
        ) -> Result<BTreeMap<String, Tree>, String>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<BTreeMap<String, Tree>, String> {
        let stopped = std::cell::Cell::new(false);
        let cancel = &|| {
            let value = stopped.get() || cancel();
            stopped.set(value);
            value
        };
        crate::engine::cancelled(cancel)?;
        let condition = finite_scalar(condition)?;
        let yes = self.get(when_true).ok_or("真分岐の関数がありません。")?;
        let no = self.get(when_false).ok_or("偽分岐の関数がありません。")?;
        if yes.outputs().len() != no.outputs().len()
            || yes.outputs().iter().any(|output| {
                !no.outputs()
                    .iter()
                    .any(|other| output.name == other.name && output.kind == other.kind)
            })
        {
            return Err("条件分岐の出力名または型が一致しません。".into());
        }
        let selected = if condition != 0. { yes } else { no };
        crate::engine::cancelled(cancel)?;
        let supplied = arguments(selected.reference(), cancel)?;
        crate::engine::cancelled(cancel)?;
        selected.invoke(
            FunctionCall {
                target: selected.reference().clone(),
                arguments: supplied,
            },
            cancel,
        )
    }

    /// Objective-function adapter for an external solver. Requires a declared
    /// Number result with exactly one finite numeric item in exactly one branch.
    /// All ordinary function validation, limits and error handling still apply.
    pub fn invoke_scalar(
        &self,
        call: FunctionCall,
        output: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<f64, String> {
        crate::engine::cancelled(cancel)?;
        let definition = self.get(&call.target).ok_or("目的関数がありません。")?;
        if !definition
            .outputs()
            .iter()
            .any(|port| port.name == output && port.kind == DataType::Number)
        {
            return Err("目的関数の数値出力が宣言されていません。".into());
        }
        let values = definition.invoke(call, cancel)?;
        finite_scalar(values.get(output).ok_or("目的関数の出力がありません。")?)
    }
}

impl FunctionDefinition {
    /// Capture an existing cluster and its transitive dependencies without changing
    /// the project or assigning a second kind of cluster ID.
    pub fn from_cluster(
        graph: &Graph,
        root: u64,
        reference: FunctionRef,
        inputs: Vec<FunctionInput>,
        outputs: Vec<FunctionOutput>,
    ) -> Result<Self, String> {
        cluster::validate_graph(graph)?;
        let part = cluster::export_part(graph, root)?;
        Self::validated(StoredFunction {
            format: FORMAT.into(),
            schema_version: FUNCTION_SCHEMA_VERSION,
            reference,
            inputs,
            outputs,
            part: cluster::parse_part(part.as_bytes())?,
        })
    }

    pub fn reference(&self) -> &FunctionRef {
        &self.stored.reference
    }

    pub fn inputs(&self) -> &[FunctionInput] {
        &self.stored.inputs
    }

    pub fn outputs(&self) -> &[FunctionOutput] {
        &self.stored.outputs
    }

    /// Strict, bounded, standalone JSON. Decoding never invokes the function.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_FUNCTION_BYTES {
            return Err("関数ファイルが大きすぎます。".into());
        }
        let stored = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        Self::validated(stored)
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(&self.stored).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_FUNCTION_BYTES {
            return Err("関数ファイルが大きすぎます。".into());
        }
        Ok(bytes)
    }

    fn validated(mut stored: StoredFunction) -> Result<Self, String> {
        if stored.format != FORMAT || stored.schema_version != FUNCTION_SCHEMA_VERSION {
            return Err("未対応の関数ファイル形式またはスキーマです。".into());
        }
        check_key(&stored.reference.id)?;
        if stored.reference.major == 0 {
            return Err("関数のメジャーバージョンは 1 以上にしてください。".into());
        }
        // Reuse the ordinary part validator, including missing definitions,
        // cyclic dependencies, nesting depth, input fan-out and graph topology.
        let part_bytes = serde_json::to_vec(&stored.part).map_err(|e| e.to_string())?;
        stored.part = cluster::parse_part(&part_bytes)?;
        check_contract(&stored)?;
        let result = Self { stored };
        result.encode()?;
        Ok(result)
    }

    /// A minor upgrade may reorder bindings and add optional arguments or outputs.
    /// All old names, declared types and defaults must retain their contract.
    /// This checks interface compatibility, not mathematical equivalence.
    pub fn check_compatible_upgrade_from(&self, old: &Self) -> Result<(), String> {
        let new_ref = self.reference();
        let old_ref = old.reference();
        if new_ref.id != old_ref.id
            || new_ref.major != old_ref.major
            || new_ref.minor <= old_ref.minor
        {
            return Err("同じ関数の、同一メジャー内の新しいマイナー版ではありません。".into());
        }
        for previous in old.inputs() {
            let next = self
                .inputs()
                .iter()
                .find(|input| input.name == previous.name)
                .ok_or_else(|| format!("入力「{}」が削除されました。", previous.name))?;
            if previous.kind != next.kind || !same_default(&previous.default, &next.default) {
                return Err(format!(
                    "入力「{}」の型または既定値が変わりました。",
                    previous.name
                ));
            }
        }
        for next in self.inputs() {
            if next.default.is_none() && !old.inputs().iter().any(|input| input.name == next.name) {
                return Err(format!("必須入力「{}」が追加されました。", next.name));
            }
        }
        for previous in old.outputs() {
            let next = self
                .outputs()
                .iter()
                .find(|output| output.name == previous.name)
                .ok_or_else(|| format!("出力「{}」が削除されました。", previous.name))?;
            if previous.kind != next.kind {
                return Err(format!("出力「{}」の型が変わりました。", previous.name));
            }
        }
        Ok(())
    }

    /// Invoke a trusted definition through the existing cluster execution path.
    /// Arguments and outputs are validated as complete trees, not flattened lists.
    /// All named outputs are taken from one execution, or no result is returned.
    pub fn invoke(
        &self,
        mut call: FunctionCall,
        cancel: &dyn Fn() -> bool,
    ) -> Result<BTreeMap<String, Tree>, String> {
        let stopped = std::cell::Cell::new(false);
        let cancel = &|| {
            let value = stopped.get() || cancel();
            stopped.set(value);
            value
        };
        crate::engine::cancelled(cancel)?;
        if &call.target != self.reference() {
            return Err("呼び出し先の関数 ID またはバージョンが一致しません。".into());
        }
        for key in call.arguments.keys() {
            if !self.inputs().iter().any(|input| input.name == *key) {
                return Err(format!("不明な関数入力「{key}」。"));
            }
        }
        let part = &self.stored.part;
        let root = definition(part, part.root)?;
        let mut slots = vec![Tree::default(); root.inputs.len()];
        let mut weight = 0usize;
        for input in self.inputs() {
            crate::engine::cancelled(cancel)?;
            let tree = match call.arguments.remove(&input.name) {
                Some(tree) => tree,
                None => input
                    .default
                    .as_ref()
                    .map(ArgumentDefault::tree)
                    .ok_or_else(|| format!("必須入力「{}」がありません。", input.name))?,
            };
            let tree = checked_argument(tree, input.kind, cancel)
                .map_err(|e| format!("入力「{}」: {e}", input.name))?;
            weight = weight.saturating_add(tree.weight());
            if weight > MAX_TOTAL_WEIGHT / 2 {
                return Err("関数入力の合計が容量の上限を超えました。".into());
            }
            slots[input.slot] = tree;
        }
        let requested: Vec<_> = self.outputs().iter().map(|output| output.node).collect();
        let mut values =
            cluster::evaluate_function_outputs(&part.clusters, root, slots, &requested, cancel)?;
        let mut outputs = BTreeMap::new();
        let mut weight = 0usize;
        for output in self.outputs() {
            crate::engine::cancelled(cancel)?;
            let tree = values
                .remove(&output.node)
                .ok_or("指定された関数出力がありません。")?;
            let tree = checked_argument(tree, output.kind, cancel)
                .map_err(|e| format!("出力「{}」: {e}", output.name))?;
            weight = weight.saturating_add(tree.weight());
            if weight > MAX_TOTAL_WEIGHT {
                return Err("関数出力の合計が容量の上限を超えました。".into());
            }
            outputs.insert(output.name.clone(), tree);
        }
        crate::engine::cancelled(cancel)?;
        Ok(outputs)
    }
}

fn finite_scalar(tree: &Tree) -> Result<f64, String> {
    let mut branches = tree.branches.values();
    if let Some(values) = branches.next()
        && branches.next().is_none()
        && let [Value::Number(value)] = values.as_slice()
        && value.is_finite()
    {
        return Ok(*value);
    }
    Err("1 枝に有限の数値を 1 個だけ指定してください。".into())
}

fn check_key(key: &str) -> Result<(), String> {
    if key.is_empty()
        || key.len() > MAX_KEY_BYTES
        || key.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("関数 ID または入出力名が無効です。".into());
    }
    Ok(())
}

fn definition(part: &PartFile, id: u64) -> Result<&ClusterDef, String> {
    part.clusters
        .iter()
        .find(|def| def.id == id)
        .ok_or_else(|| format!("部品 ID {id} の定義がありません。"))
}

// DataType::accepts is deliberately permissive for editor wiring involving
// abstract types. For an API contract, compare sets of actual Value kinds.
const CONCRETE_KINDS: [DataType; 9] = [
    DataType::Number,
    DataType::Point,
    DataType::Curve,
    DataType::Mesh,
    DataType::Surface,
    DataType::Solid,
    DataType::Brep,
    DataType::Cage,
    DataType::Gcode,
];

fn subset(source: DataType, target: DataType) -> bool {
    CONCRETE_KINDS
        .into_iter()
        .all(|kind| !source.accepts(kind) || target.accepts(kind))
}

fn overlaps(a: DataType, b: DataType) -> bool {
    CONCRETE_KINDS
        .into_iter()
        .any(|kind| a.accepts(kind) && b.accepts(kind))
}

fn checked_argument(tree: Tree, kind: DataType, cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    crate::engine::cancelled(cancel)?;
    crate::data_tree::validate_topology(&tree)?;
    if tree
        .branches
        .values()
        .flatten()
        .any(|value| !kind.accepts(value.kind()))
    {
        return Err(format!("型「{}」と一致しない値があります。", kind.label()));
    }
    crate::engine::checked_tree(tree, cancel)
}

fn check_contract(stored: &StoredFunction) -> Result<(), String> {
    let root = definition(&stored.part, stored.part.root)?;
    if stored.inputs.len() != root.inputs.len() {
        return Err("すべての公開入力に関数引数を 1 個ずつ指定してください。".into());
    }
    if stored.outputs.is_empty() || stored.outputs.len() > MAX_FUNCTION_OUTPUTS {
        return Err(format!(
            "関数出力は 1〜{MAX_FUNCTION_OUTPUTS} 個にしてください。"
        ));
    }
    let mut names = BTreeSet::new();
    let mut slots = BTreeSet::new();
    for input in &stored.inputs {
        check_key(&input.name)?;
        if !names.insert(input.name.as_str()) || !slots.insert(input.slot) {
            return Err("関数入力名または入力スロットが重複しています。".into());
        }
        if let Some(default) = &input.default {
            checked_argument(default.tree(), input.kind, &|| false)
                .map_err(|e| format!("既定値「{}」: {e}", input.name))?;
        }
        check_slot(
            &stored.part,
            root,
            input.slot,
            input.kind,
            input.default.as_ref(),
            &mut BTreeSet::new(),
        )
        .map_err(|e| format!("入力「{}」: {e}", input.name))?;
    }
    let mut names = BTreeSet::new();
    let mut nodes = BTreeSet::new();
    for output in &stored.outputs {
        check_key(&output.name)?;
        if !names.insert(output.name.as_str()) || !nodes.insert(output.node) {
            return Err("関数出力名または出力ノードが重複しています。".into());
        }
        let actual = output_kind(&stored.part, root, output.node)?;
        if !overlaps(actual, output.kind) {
            return Err(format!(
                "出力「{}」の型を生成できないノードです。",
                output.name
            ));
        }
    }
    Ok(())
}

/// Validate every fan-out target, including nested exposed slots. The part
/// validator has already checked definition cycles/depth. Memoization prevents
/// repeatedly walking shared nested definitions for the same declared type.
fn check_slot(
    part: &PartFile,
    def: &ClusterDef,
    slot: usize,
    kind: DataType,
    default: Option<&ArgumentDefault>,
    seen: &mut BTreeSet<(u64, usize)>,
) -> Result<(), String> {
    if !seen.insert((def.id, slot)) {
        return Ok(());
    }
    let port = def
        .inputs
        .get(slot)
        .ok_or("公開入力スロットが存在しません。")?;
    for (id, key) in port.targets() {
        let node = def.graph.node(id).ok_or("公開入力の対象がありません。")?;
        if node.off || node.baked.is_some() {
            return Err("無効化または固定されたノードに関数入力を接続できません。".into());
        }
        if node.kind == NodeKind::Cluster {
            let child = definition(part, node.cluster.ok_or("入れ子の定義がありません。")?)?;
            let child_slot = key
                .strip_prefix("in")
                .and_then(|text| text.parse::<usize>().ok())
                .filter(|index| format!("in{index}") == key)
                .ok_or("入れ子の公開入力キーが無効です。")?;
            check_slot(part, child, child_slot, kind, default, seen)?;
        } else {
            let spec = node
                .kind
                .spec()
                .inputs
                .iter()
                .find(|spec| spec.key == key)
                .ok_or("公開入力の対象ポートがありません。")?;
            if !subset(kind, spec.kind) {
                return Err(format!(
                    "型「{}」は「{}」の入力「{key}」に適合しません。",
                    kind.label(),
                    node.name
                ));
            }
            if spec.kind == DataType::Number
                && spec.default.is_some()
                && let Some(ArgumentDefault::Number(value)) = default
                && (*value < spec.min || *value > spec.max || (spec.integer && value.fract() != 0.))
            {
                return Err(format!(
                    "既定値が「{}」の入力「{key}」の範囲または整数条件に適合しません。",
                    node.name
                ));
            }
        }
    }
    Ok(())
}

fn output_kind(part: &PartFile, def: &ClusterDef, node: NodeId) -> Result<DataType, String> {
    let node = def.graph.node(node).ok_or("出力ノードが存在しません。")?;
    if node.baked.is_some() || node.off {
        return Ok(DataType::Any);
    }
    if node.kind == NodeKind::Cluster {
        let child = definition(part, node.cluster.ok_or("入れ子の定義がありません。")?)?;
        return output_kind(part, child, child.output);
    }
    Ok(node.kind.spec().output)
}

fn same_default(a: &Option<ArgumentDefault>, b: &Option<ArgumentDefault>) -> bool {
    match (a, b) {
        (None, None) | (Some(ArgumentDefault::EmptyTree), Some(ArgumentDefault::EmptyTree)) => true,
        (Some(ArgumentDefault::Number(a)), Some(ArgumentDefault::Number(b))) => {
            a.to_bits() == b.to_bits()
        }
        (Some(ArgumentDefault::Point(a)), Some(ArgumentDefault::Point(b))) => {
            a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits())
        }
        _ => false,
    }
}
