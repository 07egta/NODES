//! UI-independent, staged CAD commands. A preview owns a private graph candidate;
//! the live document is only replaced by a matching, explicitly confirmed result.
//! Example adapters use the existing node evaluator/kernel (no new geometry math).
use crate::engine::{Evaluation, Evaluator};
use crate::model::{DataType, Graph, NodeId, NodeKind, Tree, Value};
use crate::persistence::same_parameter_bits;
use std::collections::VecDeque;
use std::sync::Arc;

const COORD_LIMIT: f64 = 100_000.;
const MAX_PREVIEW_WEIGHT: usize = 500_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandKind {
    Line,
    Box,
    MoveBrep,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArgType {
    Point,
    Length,
    BrepNode,
}

/// Canonical physical unit of numeric command arguments, independent of UI text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandUnit {
    Millimeter,
}

/// Native selection needed by a step. The evaluated value is checked again
/// before preview; this describes the required selection, not a geometry cache.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectionRequirement {
    SingleBrepNode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Step {
    pub label: &'static str,
    pub arg_type: ArgType,
}

impl Step {
    pub const fn unit(self) -> Option<CommandUnit> {
        match self.arg_type {
            ArgType::Point | ArgType::Length => Some(CommandUnit::Millimeter),
            ArgType::BrepNode => None,
        }
    }

    pub const fn selection_requirement(self) -> Option<SelectionRequirement> {
        match self.arg_type {
            ArgType::BrepNode => Some(SelectionRequirement::SingleBrepNode),
            ArgType::Point | ArgType::Length => None,
        }
    }

    /// Check the argument type, numeric range and referenced node kind/state.
    /// A successful check does not replace the runner's cross-step or preview checks.
    pub fn validate_arg(self, arg: Arg, graph: &Graph) -> Result<(), String> {
        arg.validate(self.arg_type, graph)
    }
}

impl CommandKind {
    pub const ALL: [Self; 3] = [Self::Line, Self::Box, Self::MoveBrep];

    pub fn id(self) -> &'static str {
        match self {
            Self::Line => "cad.line",
            Self::Box => "cad.box",
            Self::MoveBrep => "cad.move_brep",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Line => "直線 (Line)",
            Self::Box => "厳密直方体 (Box)",
            Self::MoveBrep => "B-rep 移動 (Move)",
        }
    }

    /// Stable IDs and explicit aliases only; fuzzy matches never execute commands.
    pub fn aliases(self) -> &'static [&'static str] {
        match self {
            Self::Line => &["Line", "直線", "ちょくせん"],
            Self::Box => &["Box", "厳密直方体", "直方体", "ちょくほうたい"],
            Self::MoveBrep => &["Move", "MoveBrep", "移動", "B-rep 移動", "いどう"],
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.trim();
        Self::ALL.into_iter().find(|kind| {
            kind.id().eq_ignore_ascii_case(name)
                || kind
                    .aliases()
                    .iter()
                    .any(|alias| alias.eq_ignore_ascii_case(name))
        })
    }

    /// Search is advisory: exact resolution remains the only text execution path.
    /// Exact, prefix and substring matches are ranked in that order; ties keep
    /// the registry order. All aliases are drawn from the same typed registry.
    pub fn search(query: &str) -> Vec<Self> {
        let query = query.trim().to_ascii_lowercase();
        if query.is_empty() {
            return Self::ALL.to_vec();
        }
        let mut matches: Vec<_> = Self::ALL
            .into_iter()
            .filter_map(|kind| {
                let rank = kind
                    .aliases()
                    .iter()
                    .copied()
                    .chain([kind.id(), kind.label()])
                    .filter_map(|name| {
                        let name = name.to_ascii_lowercase();
                        if name == query {
                            Some(0)
                        } else if name.starts_with(&query) {
                            Some(1)
                        } else if name.contains(&query) {
                            Some(2)
                        } else {
                            None
                        }
                    })
                    .min()?;
                Some((rank, kind))
            })
            .collect();
        matches.sort_by_key(|(rank, _)| *rank);
        matches.into_iter().map(|(_, kind)| kind).collect()
    }

    /// Stable named-text keys in the same order as the typed v1 arguments.
    /// These identifiers are independent of translated prompt labels.
    pub fn option_keys(self) -> &'static [&'static str] {
        match self {
            Self::Line => &["start", "end"],
            Self::Box => &["origin", "width", "depth", "height"],
            Self::MoveBrep => &["source", "delta"],
        }
    }

    pub fn steps(self) -> &'static [Step] {
        match self {
            Self::Line => &[
                Step {
                    label: "始点 X, Y, Z (mm)",
                    arg_type: ArgType::Point,
                },
                Step {
                    label: "終点 X, Y, Z (mm)",
                    arg_type: ArgType::Point,
                },
            ],
            Self::Box => &[
                Step {
                    label: "底面中心 X, Y, Z (mm)",
                    arg_type: ArgType::Point,
                },
                Step {
                    label: "幅 (mm)",
                    arg_type: ArgType::Length,
                },
                Step {
                    label: "奥行 (mm)",
                    arg_type: ArgType::Length,
                },
                Step {
                    label: "高さ (mm)",
                    arg_type: ArgType::Length,
                },
            ],
            Self::MoveBrep => &[
                Step {
                    label: "移動元の B-rep ノード",
                    arg_type: ArgType::BrepNode,
                },
                Step {
                    label: "移動量 X, Y, Z (mm)",
                    arg_type: ArgType::Point,
                },
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Arg {
    Point([f64; 3]),
    Length(f64),
    BrepNode(NodeId),
}

impl Arg {
    pub fn parse_numeric(arg_type: ArgType, text: &str) -> Result<Self, String> {
        // Bound input independently of the frontend, and never coerce bad input.
        if text.len() > 256 {
            return Err("入力が長すぎます。".into());
        }
        fn number(text: &str) -> Result<f64, String> {
            // Text input is converted to canonical millimetres; typed JSON
            // arguments retain their existing numeric millimetre contract.
            let text = text.trim().to_ascii_lowercase();
            let (numeric, scale) = [
                ("mm", 1.),
                ("cm", 10.),
                ("in", 25.4),
                ("ft", 304.8),
                ("m", 1000.),
            ]
            .into_iter()
            .find_map(|(suffix, scale)| text.strip_suffix(suffix).map(|n| (n.trim(), scale)))
            .unwrap_or((text.as_str(), 1.));
            let value: f64 = numeric
                .parse()
                .map_err(|_| "数値と単位を確認してください。")?;
            let value = value * scale;
            let value: f64 = text
                .trim()
                .parse()
                .map_err(|_| "数値を入力してください。")?;
            if !value.is_finite() {
                return Err("有限の数値を入力してください。".into());
            }
            Ok(value)
        }
        match arg_type {
            ArgType::Point => {
                let parts: Vec<_> = if text.contains(',') {
                    text.split(',').collect()
                } else {
                    text.split_whitespace().collect()
                };
                let [x, y, z] = parts.as_slice() else {
                    return Err("X, Y, Z の3数値を指定してください。".into());
                };
                Ok(Self::Point([number(x)?, number(y)?, number(z)?]))
            }
            ArgType::Length => Ok(Self::Length(number(text)?)),
            ArgType::BrepNode => Err("形状参照を指定してください。".into()),
        }
    }

    fn validate(self, expected: ArgType, base: &Graph) -> Result<(), String> {
        match (expected, self) {
            (ArgType::Point, Self::Point(point))
                if point
                    .iter()
                    .all(|v| v.is_finite() && v.abs() <= COORD_LIMIT) =>
            {
                Ok(())
            }
            (ArgType::Length, Self::Length(value))
                if value.is_finite() && (0.01..=COORD_LIMIT).contains(&value) =>
            {
                Ok(())
            }
            (ArgType::BrepNode, Self::BrepNode(id))
                if base
                    .node(id)
                    .is_some_and(|n| !n.off && n.kind.spec().output == DataType::Brep) =>
            {
                Ok(())
            }
            _ => Err("引数の型、範囲、または形状参照が無効です。".into()),
        }
    }
}

struct Session {
    kind: CommandKind,
    revision: u64,
    base: Arc<Graph>,
    args: Vec<Arg>,
    at: [f32; 2],
    pending: Option<u64>,
    ready: Option<Prepared>,
}

impl Session {
    fn check(&self, graph: &Graph, revision: u64) -> Result<(), String> {
        if self.revision != revision
            || self.base.as_ref() != graph
            || !same_parameter_bits(&self.base, graph)
        {
            return Err("作品が変更されました。取消してコマンドを開始し直してください。".into());
        }
        Ok(())
    }

    fn invalidate(&mut self) {
        self.pending = None;
        self.ready = None;
    }
}

/// One command at a time. Repeat remembers only the last confirmed command kind,
/// never stale object IDs or previous input values.
#[derive(Default)]
pub struct CommandRunner {
    active: Option<Session>,
    last: Option<CommandKind>,
    serial: u64,
    history: VecDeque<CommandKind>,
}

impl CommandRunner {
    pub fn kind(&self) -> Option<CommandKind> {
        self.active.as_ref().map(|s| s.kind)
    }

    pub fn last(&self) -> Option<CommandKind> {
        self.last
    }

    /// Confirmed command kinds only; no stale selections or argument values.
    pub fn history(&self) -> &VecDeque<CommandKind> {
        &self.history
    }

    pub fn args(&self) -> &[Arg] {
        self.active.as_ref().map_or(&[], |s| s.args.as_slice())
    }

    pub fn next_step(&self) -> Option<Step> {
        let session = self.active.as_ref()?;
        session.kind.steps().get(session.args.len()).copied()
    }

    pub fn pending(&self) -> bool {
        self.active.as_ref().is_some_and(|s| s.pending.is_some())
    }

    pub fn preview(&self) -> Option<&Tree> {
        self.active.as_ref()?.ready.as_ref().map(|p| &p.tree)
    }

    /// Fast invalidation check for interactive hosts; request/confirm still
    /// compare the entire graph snapshot before running or changing anything.
    pub fn is_revision_current(&self, revision: u64) -> bool {
        self.active
            .as_ref()
            .is_none_or(|session| session.revision == revision)
    }

    pub fn check_document(&self, graph: &Graph, revision: u64) -> Result<(), String> {
        match &self.active {
            Some(session) => session.check(graph, revision),
            None => Ok(()),
        }
    }

    pub fn start(
        &mut self,
        kind: CommandKind,
        graph: &Graph,
        revision: u64,
        at: [f32; 2],
    ) -> Result<(), String> {
        if self.active.is_some() {
            return Err("別のコマンドが実行中です。".into());
        }
        if !at.iter().all(|v| v.is_finite() && v.abs() <= 999_000.) {
            return Err("配置位置が無効です。".into());
        }
        self.active = Some(Session {
            kind,
            revision,
            base: Arc::new(graph.clone()),
            args: Vec::new(),
            at,
            pending: None,
            ready: None,
        });
        Ok(())
    }

    /// Start and submit a full invocation atomically with respect to session
    /// state. Never cancel a pre-existing active command on a failed start.
    pub fn start_with_args(
        &mut self,
        kind: CommandKind,
        args: &[Arg],
        graph: &Graph,
        revision: u64,
        at: [f32; 2],
    ) -> Result<(), String> {
        if args.len() != kind.steps().len() {
            return Err("コマンドの引数数が一致しません。".into());
        }
        self.start(kind, graph, revision, at)?;
        for &arg in args {
            if let Err(error) = self.submit(arg) {
                self.cancel();
                return Err(error);
            }
        }
        Ok(())
    }

    pub fn repeat(&mut self, graph: &Graph, revision: u64, at: [f32; 2]) -> Result<(), String> {
        let kind = self.last.ok_or("確定したコマンドがありません。")?;
        self.start(kind, graph, revision, at)
    }

    pub fn submit(&mut self, arg: Arg) -> Result<(), String> {
        let session = self
            .active
            .as_mut()
            .ok_or("コマンドが開始されていません。")?;
        let step = session
            .kind
            .steps()
            .get(session.args.len())
            .ok_or("すべての引数が指定されています。")?;
        step.validate_arg(arg, &session.base)?;
        if let (CommandKind::Line, [Arg::Point(a)], Arg::Point(b)) =
            (session.kind, session.args.as_slice(), arg)
            && a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f64>() < 1e-12
        {
            return Err("始点と終点を離してください。".into());
        }
        if session.kind == CommandKind::MoveBrep
            && let Arg::Point(delta) = arg
            && delta.iter().all(|v| *v == 0.)
        {
            return Err("移動量を指定してください。".into());
        }
        session.invalidate();
        session.args.push(arg);
        Ok(())
    }

    pub fn back(&mut self) -> Option<Arg> {
        let session = self.active.as_mut()?;
        let arg = session.args.pop()?;
        session.invalidate();
        Some(arg)
    }

    pub fn cancel(&mut self) {
        self.active = None;
    }

    /// The host supplies evaluation only if it corresponds to this exact graph
    /// revision. No live graph, worker cache, or history is mutated by a request.
    pub fn request_preview(
        &mut self,
        graph: &Graph,
        revision: u64,
        evaluation: Option<&Evaluation>,
    ) -> Result<PreviewRequest, String> {
        let session = self
            .active
            .as_mut()
            .ok_or("コマンドが開始されていません。")?;
        session.check(graph, revision)?;
        if session.pending.is_some() || session.args.len() != session.kind.steps().len() {
            return Err("プレビューを開始できない状態です。".into());
        }
        let source = if let [Arg::BrepNode(id), ..] = session.args.as_slice() {
            let evaluation = evaluation
                .filter(|e| !e.cancelled)
                .ok_or("作品の最新計算を待ってください。")?;
            let tree = evaluation
                .outputs
                .get(id)
                .ok_or("移動元の出力がありません。")?
                .as_ref()
                .map_err(Clone::clone)?;
            if tree.branches.len() != 1 || tree.item_count() != 1 {
                return Err("単一の B-rep だけを選択してください。".into());
            }
            let value = tree
                .branches
                .values()
                .flatten()
                .next()
                .ok_or("出力が空です。")?;
            if !matches!(value, Value::Brep(_)) || tree.weight() > MAX_PREVIEW_WEIGHT {
                return Err("B-rep の型またはプレビュー上限を確認してください。".into());
            }
            Some(value.clone())
        } else {
            None
        };
        self.serial = self
            .serial
            .checked_add(1)
            .ok_or("プレビュー ID の上限です。")?;
        session.pending = Some(self.serial);
        session.ready = None;
        Ok(PreviewRequest {
            ticket: self.serial,
            kind: session.kind,
            args: session.args.clone(),
            base: Arc::clone(&session.base),
            source,
            at: session.at,
        })
    }

    /// Reject late replies after Back, Cancel, a new command, or a failed preview.
    pub fn accept_preview(&mut self, prepared: Prepared) -> bool {
        let Some(session) = self.active.as_mut() else {
            return false;
        };
        if session.pending != Some(prepared.ticket) || !Arc::ptr_eq(&session.base, &prepared.base) {
            return false;
        }
        session.pending = None;
        session.ready = Some(prepared);
        true
    }

    pub fn reject_preview(&mut self, ticket: u64) -> bool {
        let Some(session) = self.active.as_mut() else {
            return false;
        };
        if session.pending != Some(ticket) {
            return false;
        }
        session.invalidate();
        true
    }

    /// A single atomic replacement. The caller's normal edit tracker owns Undo/Redo.
    pub fn confirm(&mut self, graph: &mut Graph, revision: u64) -> Result<NodeId, String> {
        let session = self
            .active
            .as_ref()
            .ok_or("コマンドが開始されていません。")?;
        session.check(graph, revision)?;
        if session.ready.is_none() {
            return Err("有効なプレビューを確定してください。".into());
        }
        let session = self.active.take().ok_or("コマンドが開始されていません。")?;
        let prepared = session.ready.ok_or("プレビューがありません。")?;
        *graph = prepared.graph;
        self.last = Some(session.kind);
        if self.history.len() >= 32 {
            let _ = self.history.pop_front();
        }
        self.history.push_back(session.kind);
        Ok(prepared.output)
    }
}

/// Versioned transport-neutral invocation for restricted, headless hosts.
/// Numeric lengths and XYZ are in millimetres. Selection uses native node IDs.
/// Creating a ready runner does not mutate the source graph or confirm anything.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Invocation {
    pub version: u32,
    pub command: String,
    pub args: Vec<Arg>,
}

impl Invocation {
    /// Explicit named text grammar: exact command; key=value; key=value.
    /// All keys are required exactly once; order is arbitrary. Numeric units
    /// are converted to v1 millimetres. No command or geometry is executed.
    pub fn from_named_text(text: &str) -> Result<Self, String> {
        if text.len() > 1024 {
            return Err("コマンド入力が長すぎます。".into());
        }
        let mut fields = text.trim().split(';');
        let name = fields.next().unwrap_or_default();
        let kind = CommandKind::from_name(name).ok_or("未知のコマンドです。")?;
        let keys = kind.option_keys();
        let mut args = vec![None; keys.len()];
        for field in fields {
            let (key, value) = field
                .split_once('=')
                .ok_or("key=value を指定してください。")?;
            let index = keys
                .iter()
                .position(|candidate| candidate.eq_ignore_ascii_case(key.trim()))
                .ok_or("未知のオプションです。")?;
            if args[index].is_some() {
                return Err("オプションが重複しています。".into());
            }
            let arg = match kind.steps()[index].arg_type {
                ArgType::BrepNode => Arg::BrepNode(
                    value
                        .trim()
                        .parse::<NodeId>()
                        .map_err(|_| "形状参照 ID が無効です。")?,
                ),
                other => Arg::parse_numeric(other, value)?,
            };
            args[index] = Some(arg);
        }
        let args = args
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or("必須オプションが不足しています。")?;
        Ok(Self {
            version: 1,
            command: kind.id().into(),
            args,
        })
    }

    pub fn prepare(
        &self,
        graph: &Graph,
        revision: u64,
        at: [f32; 2],
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<CommandRunner, String> {
        if self.version != 1 || self.command.len() > 128 || stop() {
            return Err("コマンドの版、名前、または取消状態が無効です。".into());
        }
        let kind = CommandKind::from_name(&self.command).ok_or("未知のコマンドです。")?;
        if self.args.len() != kind.steps().len() {
            return Err("コマンドの引数数が一致しません。".into());
        }
        // Headless clients must never execute scripts or external imports.
        crate::graph_api::validate_safe_with_cancel(graph, stop)?;
        let mut runner = CommandRunner::default();
        runner.start_with_args(kind, &self.args, graph, revision, at)?;
        let evaluation = if kind == CommandKind::MoveBrep {
            Some(crate::graph_api::evaluate(graph, stop)?)
        } else {
            None
        };
        let request = runner.request_preview(graph, revision, evaluation.as_ref())?;
        let prepared = request.run(stop)?;
        if stop() || !runner.accept_preview(prepared) {
            return Err("コマンドが取り消されたか、プレビューが無効です。".into());
        }
        Ok(runner)
    }
}

pub struct PreviewRequest {
    ticket: u64,
    kind: CommandKind,
    args: Vec<Arg>,
    base: Arc<Graph>,
    source: Option<Value>,
    at: [f32; 2],
}

/// Cannot be constructed by a frontend or altered after computation.
pub struct Prepared {
    ticket: u64,
    base: Arc<Graph>,
    graph: Graph,
    output: NodeId,
    tree: Tree,
}

impl PreviewRequest {
    pub fn ticket(&self) -> u64 {
        self.ticket
    }

    pub fn run(self, stop: &(dyn Fn() -> bool + Sync)) -> Result<Prepared, String> {
        if stop() {
            return Err("取消されました。".into());
        }
        let mut graph = self.base.as_ref().clone();
        let output = append(&mut graph, self.kind, &self.args, self.at)?;
        graph.topological_order()?;
        let tree = if let [Arg::BrepNode(_), Arg::Point(delta)] = self.args.as_slice() {
            // The existing exact adapter can run against a single accepted value,
            // without evaluating unrelated scripts, import nodes or the whole work.
            let source = self.source.as_ref().ok_or("移動元がありません。")?;
            let [x, y, z] = delta.map(Value::Number);
            let result = crate::nurbs_nodes::run(NodeKind::ExactMove, &[source, &x, &y, &z], stop)?;
            let mut result = result.into_iter();
            let value = result.next().ok_or("出力がありません。")?;
            if result.next().is_some() || !matches!(value, Value::Brep(_)) {
                return Err("単一の B-rep 出力が必要です。".into());
            }
            Tree::single(value)
        } else {
            // Evaluate just the new nodes using the same production evaluator.
            let mut isolated = Graph::default();
            let id = append(&mut isolated, self.kind, &self.args, [0., 0.])?;
            let mut evaluation = Evaluator::default().evaluate(&isolated, stop);
            if evaluation.cancelled {
                return Err("取消されました。".into());
            }
            evaluation
                .outputs
                .remove(&id)
                .ok_or("出力がありません。")??
        };
        if stop() || tree.item_count() == 0 || tree.weight() > MAX_PREVIEW_WEIGHT {
            return Err("取消、空の出力、またはプレビュー上限です。".into());
        }
        Ok(Prepared {
            ticket: self.ticket,
            base: self.base,
            graph,
            output,
            tree,
        })
    }
}

fn add(
    graph: &mut Graph,
    kind: NodeKind,
    position: [f32; 2],
    params: &[(&str, f64)],
    visible: bool,
) -> Result<NodeId, String> {
    let id = graph.add(kind, position)?;
    let node = graph.node_mut(id).ok_or("新規ノードがありません。")?;
    for &(key, value) in params {
        let slot = node
            .params
            .get_mut(key)
            .ok_or("コマンド引数が未登録です。")?;
        *slot = value;
    }
    node.preview = visible;
    Ok(id)
}

fn xyz(point: [f64; 3]) -> [(&'static str, f64); 3] {
    [("x", point[0]), ("y", point[1]), ("z", point[2])]
}

/// Only adds nodes and connections; never rewrites an existing source or its wires.
fn append(
    graph: &mut Graph,
    kind: CommandKind,
    args: &[Arg],
    at: [f32; 2],
) -> Result<NodeId, String> {
    let right = [at[0] + 280., at[1]];
    match (kind, args) {
        (CommandKind::Line, [Arg::Point(a), Arg::Point(b)]) => {
            let a = add(graph, NodeKind::Point, at, &xyz(*a), false)?;
            let b = add(
                graph,
                NodeKind::Point,
                [at[0], at[1] + 180.],
                &xyz(*b),
                false,
            )?;
            let line = add(graph, NodeKind::CurveLine, right, &[], true)?;
            graph.connect(a, line, "a")?;
            graph.connect(b, line, "b")?;
            Ok(line)
        }
        (
            CommandKind::Box,
            [
                Arg::Point(center),
                Arg::Length(w),
                Arg::Length(d),
                Arg::Length(h),
            ],
        ) => {
            let moved = center.iter().any(|v| *v != 0.);
            let b = add(
                graph,
                NodeKind::ExactBox,
                at,
                &[("width", *w), ("depth", *d), ("height", *h)],
                !moved,
            )?;
            if !moved {
                return Ok(b);
            }
            let moved = add(graph, NodeKind::ExactMove, right, &xyz(*center), true)?;
            graph.connect(b, moved, "brep")?;
            Ok(moved)
        }
        (CommandKind::MoveBrep, [Arg::BrepNode(source), Arg::Point(delta)]) => {
            let id = add(graph, NodeKind::ExactMove, at, &xyz(*delta), true)?;
            graph.connect(*source, id, "brep")?;
            Ok(id)
        }
        _ => Err("コマンドの引数が不足しています。".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{History, Project};

    fn line(runner: &mut CommandRunner, graph: &Graph) {
        runner.start(CommandKind::Line, graph, 1, [0., 0.]).unwrap();
        runner.submit(Arg::Point([1., 2., 3.])).unwrap();
        runner.submit(Arg::Point([4., 5., 6.])).unwrap();
    }

    fn prepare(runner: &mut CommandRunner, graph: &Graph) -> Prepared {
        runner
            .request_preview(graph, 1, None)
            .unwrap()
            .run(&|| false)
            .unwrap()
    }

    #[test]
    fn registry_units_and_selection_validation_are_shared() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let brep = graph.add(NodeKind::ExactBox, [0., 0.]).unwrap();
        for kind in CommandKind::ALL {
            for step in kind.steps() {
                if step.arg_type == ArgType::BrepNode {
                    assert_eq!(step.unit(), None);
                    assert_eq!(
                        step.selection_requirement(),
                        Some(SelectionRequirement::SingleBrepNode)
                    );
                    assert!(step.validate_arg(Arg::BrepNode(point), &graph).is_err());
                    assert!(step.validate_arg(Arg::BrepNode(brep), &graph).is_ok());
                    assert!(step.validate_arg(Arg::Point([0.; 3]), &graph).is_err());
                } else {
                    assert_eq!(step.unit(), Some(CommandUnit::Millimeter));
                    assert_eq!(step.selection_requirement(), None);
                }
            }
        }

        let step = CommandKind::MoveBrep.steps()[0];
        graph.node_mut(brep).unwrap().off = true;
        assert!(step.validate_arg(Arg::BrepNode(brep), &graph).is_err());
        let mut runner = CommandRunner::default();
        runner
            .start(CommandKind::MoveBrep, &graph, 0, [0.; 2])
            .unwrap();
        assert!(runner.submit(Arg::BrepNode(brep)).is_err());
        assert!(runner.args().is_empty());
    }

    #[test]
    fn command_search_is_ranked_and_never_executes_partial_names() {
        assert_eq!(CommandKind::search(""), CommandKind::ALL.to_vec());
        assert_eq!(CommandKind::search(" LIN "), vec![CommandKind::Line]);
        assert_eq!(
            CommandKind::search("ちょく"),
            vec![CommandKind::Line, CommandKind::Box]
        );
        assert_eq!(CommandKind::search("cad.move"), vec![CommandKind::MoveBrep]);
        assert!(CommandKind::search("not-a-command").is_empty());
        assert_eq!(CommandKind::from_name("lin"), None);
        assert_eq!(CommandKind::from_name("ちょく"), None);
    }

    #[test]
    fn text_units_convert_to_canonical_mm_without_relaxing_validation() {
        for (text, mm) in [
            ("10", 10.),
            ("10mm", 10.),
            ("1 CM", 10.),
            ("0.01m", 10.),
            ("1in", 25.4),
            ("1ft", 304.8),
        ] {
            assert_eq!(
                Arg::parse_numeric(ArgType::Length, text),
                Ok(Arg::Length(mm))
            );
        }
        assert_eq!(
            Arg::parse_numeric(ArgType::Point, "1 cm, 0.02m, 30mm"),
            Ok(Arg::Point([10., 20., 30.]))
        );
        assert_eq!(
            Arg::parse_numeric(ArgType::Point, "1cm 2cm 3cm"),
            Ok(Arg::Point([10., 20., 30.]))
        );
        for text in ["1km", "1m2", "1cm mm", "mm", "NaNmm", "1e308m"] {
            assert!(Arg::parse_numeric(ArgType::Length, text).is_err());
        }
        let graph = Graph::default();
        let mut runner = CommandRunner::default();
        runner.start(CommandKind::Line, &graph, 0, [0.; 2]).unwrap();
        let out_of_range = Arg::parse_numeric(ArgType::Point, "101m, 0, 0").unwrap();
        assert!(runner.submit(out_of_range).is_err());
        assert!(runner.args().is_empty());
    }

    #[test]
    fn typed_steps_and_bad_input_do_not_advance() {
        let g = Graph::default();
        let mut r = CommandRunner::default();
        r.start(CommandKind::Line, &g, 1, [0., 0.]).unwrap();
        assert!(r.submit(Arg::Length(12.)).is_err());
        assert!(r.submit(Arg::Point([f64::NAN, 0., 0.])).is_err());
        assert!(r.submit(Arg::Point([100_001., 0., 0.])).is_err());
        assert!(r.args().is_empty());
        assert!(Arg::parse_numeric(ArgType::Point, "1,,2,3").is_err());
        assert!(Arg::parse_numeric(ArgType::Length, "inf").is_err());
        r.submit(Arg::parse_numeric(ArgType::Point, "1, 2, 3").unwrap())
            .unwrap();
        assert!(r.submit(Arg::Point([1., 2., 3.])).is_err());
        assert_eq!(r.args().len(), 1);
        assert_eq!(r.back(), Some(Arg::Point([1., 2., 3.])));
        assert_eq!(r.next_step().unwrap().arg_type, ArgType::Point);
    }

    #[test]
    fn preview_and_cancel_leave_graph_and_next_id_unchanged() {
        let g = Graph::default();
        let mut live = g.clone();
        let mut r = CommandRunner::default();
        line(&mut r, &g);
        assert!(r.confirm(&mut live, 1).is_err());
        let preview = prepare(&mut r, &g);
        assert!(r.accept_preview(preview));
        assert!(r.preview().is_some());
        r.cancel();
        assert!(r.confirm(&mut live, 1).is_err());
        assert_eq!(live, g);
        assert_eq!(r.last(), None);
    }

    #[test]
    fn confirm_uses_existing_geometry_and_history_once() {
        let mut p = Project::new("command", Graph::default());
        let before = p.clone();
        let mut history = History::default();
        let mut r = CommandRunner::default();
        line(&mut r, &p.graph);
        let ready = prepare(&mut r, &p.graph);
        assert!(r.accept_preview(ready));
        let preview = r.preview().unwrap().clone();
        history.checkpoint(&p);
        let id = r.confirm(&mut p.graph, 1).unwrap();
        assert_eq!(p.graph.nodes.len(), 3);
        assert!(r.confirm(&mut p.graph, 1).is_err());
        let e = Evaluator::default().evaluate(&p.graph, &|| false);
        assert_eq!(e.outputs[&id].as_ref().unwrap(), &preview);
        let result = e.outputs[&id].as_ref().unwrap();
        let Value::Curve(curve) = result.branches.values().flatten().next().unwrap() else {
            panic!("expected exact line");
        };
        assert_eq!(curve.points.first(), Some(&[1., 2., 3.]));
        assert_eq!(curve.points.last(), Some(&[4., 5., 6.]));
        assert!(history.undo(&mut p));
        assert_eq!(p, before);
        assert!(history.redo(&mut p));
        assert_eq!(p.graph.nodes.len(), 3);
        assert_eq!(r.last(), Some(CommandKind::Line));
        r.repeat(&p.graph, 2, [0., 0.]).unwrap();
        assert!(r.args().is_empty());
    }

    #[test]
    fn stale_graph_or_revision_never_overwrites_new_edits() {
        let mut g = Graph::default();
        let mut r = CommandRunner::default();
        line(&mut r, &g);
        let preview = prepare(&mut r, &g);
        assert!(r.accept_preview(preview));
        assert!(r.confirm(&mut g, 2).is_err());
        g.add(NodeKind::Point, [0., 0.]).unwrap();
        let changed = g.clone();
        assert!(r.confirm(&mut g, 1).is_err());
        assert_eq!(g, changed);
    }

    #[test]
    fn late_preview_cannot_revive_cancelled_or_rewound_command() {
        let g = Graph::default();
        let mut r = CommandRunner::default();
        line(&mut r, &g);
        let old = r.request_preview(&g, 1, None).unwrap();
        let _ = r.back();
        r.submit(Arg::Point([8., 9., 10.])).unwrap();
        let new = prepare(&mut r, &g);
        assert!(!r.accept_preview(old.run(&|| false).unwrap()));
        assert!(r.accept_preview(new));
        r.cancel();
        line(&mut r, &g);
        let old = prepare(&mut r, &g);
        r.cancel();
        line(&mut r, &g);
        let new = prepare(&mut r, &g);
        assert!(!r.accept_preview(old));
        assert!(r.accept_preview(new));
    }

    #[test]
    fn failed_preview_can_retry_and_does_not_change_repeat() {
        let g = Graph::default();
        let mut r = CommandRunner::default();
        line(&mut r, &g);
        let request = r.request_preview(&g, 1, None).unwrap();
        let ticket = request.ticket();
        assert!(request.run(&|| true).is_err());
        assert!(r.reject_preview(ticket));
        assert!(!r.pending());
        assert_eq!(r.last(), None);
        let ready = prepare(&mut r, &g);
        assert!(r.accept_preview(ready));
    }

    #[test]
    fn exact_box_and_move_reuse_kernel_without_rewriting_source() {
        let mut g = Graph::default();
        let mut r = CommandRunner::default();
        r.start(CommandKind::Box, &g, 1, [0., 0.]).unwrap();
        r.submit(Arg::Point([2., 3., 4.])).unwrap();
        assert!(r.submit(Arg::Length(-1.)).is_err());
        for length in [2., 3., 4.] {
            r.submit(Arg::Length(length)).unwrap();
        }
        let ready = prepare(&mut r, &g);
        assert!(r.accept_preview(ready));
        let source = r.confirm(&mut g, 1).unwrap();
        let before = g.clone();
        let e = Evaluator::default().evaluate(&g, &|| false);
        r.start(CommandKind::MoveBrep, &g, 2, [0., 0.]).unwrap();
        r.submit(Arg::BrepNode(source)).unwrap();
        r.submit(Arg::Point([10., 0., 0.])).unwrap();
        assert!(r.request_preview(&g, 2, None).is_err());
        let request = r.request_preview(&g, 2, Some(&e)).unwrap();
        assert!(r.accept_preview(request.run(&|| false).unwrap()));
        let id = r.confirm(&mut g, 2).unwrap();
        assert_eq!(&g.nodes[..before.nodes.len()], before.nodes.as_slice());
        let e = Evaluator::default().evaluate(&g, &|| false);
        let value = e.outputs[&id]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next()
            .unwrap();
        let Value::Brep(brep) = value else {
            panic!("expected B-rep")
        };
        assert!((brep.volume().unwrap() - 24.).abs() < 1e-6);
        let min_x = brep
            .preview()
            .vertices
            .iter()
            .map(|p| p[0])
            .fold(f64::INFINITY, f64::min);
        assert!((min_x - 11.).abs() < 1e-6);
    }

    #[test]
    fn prepared_results_are_bound_to_the_originating_session() {
        let g = Graph::default();
        let mut a = CommandRunner::default();
        let mut b = CommandRunner::default();
        line(&mut a, &g);
        line(&mut b, &g);
        let a_preview = prepare(&mut a, &g);
        let b_preview = prepare(&mut b, &g);
        assert!(!b.accept_preview(a_preview));
        assert!(b.accept_preview(b_preview));
    }

    #[test]
    fn signed_zero_edit_is_not_silently_overwritten() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let mut runner = CommandRunner::default();
        line(&mut runner, &graph);
        let prepared = prepare(&mut runner, &graph);
        assert!(runner.accept_preview(prepared));
        graph
            .node_mut(point)
            .unwrap()
            .params
            .insert("x".into(), -0.);
        assert!(runner.confirm(&mut graph, 1).is_err());
        assert_eq!(
            graph.node(point).unwrap().params["x"].to_bits(),
            (-0.0_f64).to_bits()
        );
    }

    #[test]
    fn full_id_space_failure_is_atomic() {
        let mut g = Graph {
            next_id: NodeId::MAX,
            ..Graph::default()
        };
        let before = g.clone();
        let mut r = CommandRunner::default();
        line(&mut r, &g);
        let request = r.request_preview(&g, 1, None).unwrap();
        let ticket = request.ticket();
        assert!(request.run(&|| false).is_err());
        assert!(r.reject_preview(ticket));
        assert!(r.confirm(&mut g, 1).is_err());
        assert_eq!(g, before);
    }
}
