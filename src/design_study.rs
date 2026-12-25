//! Bounded, local design comparison and deterministic parameter snapshots.
//! No clock, optimization algorithm, undo stack, or native file schema lives here.
use crate::engine::Evaluation;
use crate::model::{DataType, Graph, InputSpec, NodeId, NodeKind, Tree, Value};
use crate::persistence::{self, Project};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs::File;
use std::io::Read;
use std::path::Path;

pub const MAX_CANDIDATES: usize = 100;
pub const MAX_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_PREVIEW_POINTS: usize = 128;
pub const MAX_FRAME: u32 = 9_999;
const MAX_TRACKS: usize = 32;
const MAX_KEYS: usize = 1024;
const MAX_SIDECAR_BYTES: usize = 40 * 1024 * 1024;
const VERSION: u32 = 1;

fn encode_project(project: &Project) -> Result<String, String> {
    String::from_utf8(persistence::encode_normal_copy(project)?).map_err(|e| e.to_string())
}

fn decode_project(snapshot: &str) -> Result<Project, String> {
    persistence::decode_project(snapshot.as_bytes())
}

/// This is an editable local scalar, not a connected, dynamic, baked or
/// disabled input. Reuse the registered numeric contract (including integers).
pub fn editable_input(graph: &Graph, id: NodeId, key: &str) -> Result<InputSpec, String> {
    let node = graph.node(id).ok_or("対象ノードがありません")?;
    if node.off || node.baked.is_some() || node.inputs.contains_key(key) {
        return Err("接続・固定・無効の入力は変更できません".into());
    }
    let spec = node
        .kind
        .spec()
        .inputs
        .iter()
        .find(|p| p.key == key && p.kind == DataType::Number && p.default.is_some())
        .ok_or("編集可能な数値入力ではありません")?;
    Ok(if node.kind == NodeKind::Number && key == "value" {
        graph.number_control_spec(id).unwrap_or(*spec)
    } else {
        *spec
    })
}

fn check_value(spec: InputSpec, value: f64) -> Result<(), String> {
    if !value.is_finite()
        || !(spec.min..=spec.max).contains(&value)
        || (spec.integer && value.fract() != 0.)
    {
        return Err("値が宣言された数値入力の範囲外です".into());
    }
    Ok(())
}

/// Return a new graph only if the captured version differs exclusively in
/// editable scalar parameters. Never replace scripts, topology, baked data,
/// selection, or unrelated document metadata with content from a sidecar.
fn parameter_candidate(live: &Graph, captured: &Graph) -> Result<Graph, String> {
    live.validate()?;
    captured.validate()?;
    if live.nodes.len() != captured.nodes.len() {
        return Err("別の設計グラフです".into());
    }
    let mut result = live.clone();
    for ((updated, current), target) in result
        .nodes
        .iter_mut()
        .zip(&live.nodes)
        .zip(&captured.nodes)
    {
        if current.id != target.id || current.kind != target.kind {
            return Err("ノードの種類が変わりました".into());
        }
        for (key, &value) in &target.params {
            if current.params.get(key).map(|v| v.to_bits()) == Some(value.to_bits()) {
                continue;
            }
            check_value(editable_input(live, target.id, key)?, value)?;
            updated.params.insert(key.clone(), value);
        }
    }
    if &result != captured || !persistence::same_parameter_bits(&result, captured) {
        return Err("数値以外の設計状態が変更されています。採用できません".into());
    }
    result.validate()?;
    Ok(result)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metrics {
    pub objective: Option<NodeId>,
    /// The existing evaluated scalar must be <= the explicit limit.
    pub constraint: Option<(NodeId, f64)>,
}

fn valid_metrics(metrics: Metrics) -> bool {
    metrics
        .constraint
        .is_none_or(|(_, limit)| limit.is_finite())
}

fn scalar(tree: &Tree) -> Option<f64> {
    if tree.item_count() != 1 {
        return None;
    }
    tree.branches.values().flatten().next()?.number().ok()
}

fn output_scalar(evaluation: &Evaluation, id: NodeId) -> Option<f64> {
    scalar(evaluation.outputs.get(&id)?.as_ref().ok()?)
}

/// Sample existing evaluated geometry only. This is not a tessellation or a
/// precision preview. No geometry evaluation or image allocation occurs here.
fn preview_points(tree: &Tree) -> Vec<[f64; 2]> {
    let mut points = Vec::new();
    for value in tree.branches.values().flatten() {
        let vertices = match value {
            Value::Point(point) => std::slice::from_ref(point),
            Value::Curve(curve) => curve.points.as_slice(),
            Value::Mesh(mesh) => mesh.vertices.as_slice(),
            _ => continue,
        };
        let remaining = MAX_PREVIEW_POINTS - points.len();
        if remaining == 0 {
            break;
        }
        let stride = vertices.len().div_ceil(remaining).max(1);
        points.extend(
            vertices
                .iter()
                .step_by(stride)
                .filter(|p| p.iter().all(|v| v.is_finite()))
                .take(remaining)
                .map(|p| [p[0], p[1]]),
        );
    }
    points
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    snapshot: String,
    pub objective: Option<f64>,
    pub constraint_value: Option<f64>,
    pub failed_nodes: usize,
    pub missing_nodes: usize,
    pub preview_node: Option<NodeId>,
    pub preview: Vec<[f64; 2]>,
}

impl Candidate {
    pub fn project(&self) -> Result<Project, String> {
        decode_project(&self.snapshot)
    }

    pub fn adopt(&self, project: &mut Project) -> Result<(), String> {
        let snapshot = self.project()?;
        let graph = parameter_candidate(&project.graph, &snapshot.graph)?;
        project.graph = graph;
        Ok(())
    }

    pub fn complete(&self) -> bool {
        self.failed_nodes == 0 && self.missing_nodes == 0
    }

    pub fn constraint_violated(&self, metrics: Metrics) -> Option<bool> {
        let (_, limit) = metrics.constraint?;
        Some(self.constraint_value? > limit)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gallery {
    metrics: Metrics,
    candidates: Vec<Candidate>,
}

impl Gallery {
    pub fn candidates(&self) -> &[Candidate] {
        &self.candidates
    }

    pub fn metrics(&self) -> Metrics {
        self.metrics
    }

    pub fn snapshot_bytes(&self) -> usize {
        self.candidates.iter().map(|c| c.snapshot.len()).sum()
    }

    /// Capture completed outputs belonging to this exact graph. Native UI
    /// callers must reject stale/in-flight evaluations before calling.
    /// Existing optimization nodes may supply metrics; no solver is run here.
    pub fn capture(
        &mut self,
        project: &Project,
        evaluation: &Evaluation,
        metrics: Metrics,
        preview_node: Option<NodeId>,
    ) -> Result<(), String> {
        if evaluation.cancelled || !valid_metrics(metrics) {
            return Err("中断済み評価または無効な制約です".into());
        }
        if self.candidates.len() >= MAX_CANDIDATES {
            return Err("候補数の上限に達しました".into());
        }
        if let Some(first) = self.candidates.first() {
            if self.metrics != metrics {
                return Err("比較条件を変更するには候補を消去してください".into());
            }
            let source = first.project()?;
            parameter_candidate(&source.graph, &project.graph)?;
            parameter_candidate(&project.graph, &source.graph)?;
        }
        for id in [
            metrics.objective,
            metrics.constraint.map(|(id, _)| id),
            preview_node,
        ]
        .into_iter()
        .flatten()
        {
            if project.graph.node(id).is_none() {
                return Err("比較対象のノードがありません".into());
            }
        }
        let snapshot = encode_project(project)?;
        if self.snapshot_bytes().saturating_add(snapshot.len()) > MAX_SNAPSHOT_BYTES {
            return Err("候補スナップショットの容量上限に達しました".into());
        }
        let failed_nodes = project
            .graph
            .nodes
            .iter()
            .filter(|n| evaluation.outputs.get(&n.id).is_some_and(Result::is_err))
            .count();
        let missing_nodes = project
            .graph
            .nodes
            .iter()
            .filter(|n| !evaluation.outputs.contains_key(&n.id))
            .count();
        let preview = preview_node
            .and_then(|id| evaluation.outputs.get(&id))
            .and_then(|result| result.as_ref().ok())
            .map(preview_points)
            .unwrap_or_default();
        self.metrics = metrics;
        self.candidates.push(Candidate {
            snapshot,
            objective: metrics
                .objective
                .and_then(|id| output_scalar(evaluation, id)),
            constraint_value: metrics
                .constraint
                .and_then(|(id, _)| output_scalar(evaluation, id)),
            failed_nodes,
            missing_nodes,
            preview_node,
            preview,
        });
        Ok(())
    }

    pub fn duplicate(&mut self, index: usize) -> Result<(), String> {
        let original = self.candidates.get(index).ok_or("候補がありません")?;
        if self.candidates.len() >= MAX_CANDIDATES
            || self
                .snapshot_bytes()
                .saturating_add(original.snapshot.len())
                > MAX_SNAPSHOT_BYTES
        {
            return Err("候補の上限に達しました".into());
        }
        self.candidates.push(original.clone());
        Ok(())
    }

    pub fn remove(&mut self, index: usize) -> Result<(), String> {
        if index >= self.candidates.len() {
            return Err("候補がありません".into());
        }
        self.candidates.remove(index);
        Ok(())
    }

    /// Unknown and failed metrics always sort last, in either direction.
    /// Constraint failures remain visible; callers may explicitly filter them.
    pub fn order(&self, descending: bool, feasible_only: bool) -> Vec<usize> {
        let eligible = |c: &Candidate| {
            c.complete()
                && (self.metrics.objective.is_none() || c.objective.is_some())
                && (self.metrics.constraint.is_none()
                    || c.constraint_violated(self.metrics) == Some(false))
        };
        let mut indices: Vec<_> = (0..self.candidates.len())
            .filter(|&i| !feasible_only || eligible(&self.candidates[i]))
            .collect();
        indices.sort_by(|&a, &b| {
            let value = |i: usize| {
                let c = &self.candidates[i];
                c.complete().then_some(c.objective).flatten()
            };
            match (value(a), value(b)) {
                (Some(x), Some(y)) => {
                    if descending {
                        y.total_cmp(&x)
                    } else {
                        x.total_cmp(&y)
                    }
                }
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            }
            .then_with(|| a.cmp(&b))
        });
        indices
    }

    fn validate(&self) -> Result<(), String> {
        if !valid_metrics(self.metrics)
            || self.candidates.len() > MAX_CANDIDATES
            || self.snapshot_bytes() > MAX_SNAPSHOT_BYTES
        {
            return Err("候補ファイルの上限または比較条件が無効です".into());
        }
        let mut first = None;
        for c in &self.candidates {
            if c.preview.len() > MAX_PREVIEW_POINTS
                || c.preview.iter().flatten().any(|v| !v.is_finite())
                || (c.preview_node.is_none() && !c.preview.is_empty())
                || c.objective.is_some_and(|v| !v.is_finite())
                || c.constraint_value.is_some_and(|v| !v.is_finite())
                || (self.metrics.objective.is_none() && c.objective.is_some())
                || (self.metrics.constraint.is_none() && c.constraint_value.is_some())
            {
                return Err("候補の記録が無効です".into());
            }
            let p = c.project()?;
            let count = p.graph.nodes.len();
            if c.failed_nodes.saturating_add(c.missing_nodes) > count
                || [
                    self.metrics.objective,
                    self.metrics.constraint.map(|(id, _)| id),
                    c.preview_node,
                ]
                .into_iter()
                .flatten()
                .any(|id| p.graph.node(id).is_none())
            {
                return Err("候補の計算記録が無効です".into());
            }
            if let Some(base) = &first {
                parameter_candidate(base, &p.graph)?;
                parameter_candidate(&p.graph, base)?;
            } else {
                first = Some(p.graph);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Interpolation {
    Hold,
    Linear,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    frame: u32,
    value: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Track {
    node: NodeId,
    key: String,
    interpolation: Interpolation,
    keys: Vec<Key>,
}

impl Track {
    fn sample(&self, frame: u32) -> f64 {
        let upper = self.keys.partition_point(|key| key.frame <= frame);
        if upper == 0 {
            return self.keys[0].value;
        }
        let left = self.keys[upper - 1];
        if left.frame == frame
            || upper == self.keys.len()
            || self.interpolation == Interpolation::Hold
        {
            return left.value;
        }
        let right = self.keys[upper];
        let t = f64::from(frame - left.frame) / f64::from(right.frame - left.frame);
        left.value * (1. - t) + right.value * t
    }
}

/// Small read-only UI view; no graph decode or evaluation on scrub.
pub struct TrackSummary {
    pub node: NodeId,
    pub key: String,
    pub interpolation: Interpolation,
    pub frames: Vec<u32>,
    pub value: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timeline {
    base: String,
    fps: u32,
    end: u32,
    tracks: Vec<Track>,
}

impl Timeline {
    pub fn new(project: &Project, fps: u32, end: u32) -> Result<Self, String> {
        let timeline = Self {
            base: encode_project(project)?,
            fps,
            end,
            tracks: Vec::new(),
        };
        timeline.validate()?;
        Ok(timeline)
    }

    pub fn end(&self) -> u32 {
        self.end
    }

    pub fn fps(&self) -> u32 {
        self.fps
    }

    pub fn track_summary(&self, frame: u32) -> Result<Vec<TrackSummary>, String> {
        self.frame_seconds(frame)?;
        if self.tracks.len() > MAX_TRACKS
            || self.tracks.iter().map(|t| t.keys.len()).sum::<usize>() > MAX_KEYS
        {
            return Err("キーフレームの上限を超えています".into());
        }
        self.tracks
            .iter()
            .map(|track| {
                if track.keys.is_empty()
                    || track.keys.windows(2).any(|w| w[0].frame >= w[1].frame)
                    || track
                        .keys
                        .iter()
                        .any(|k| k.frame > self.end || !k.value.is_finite())
                {
                    return Err("無効なキーフレームです".into());
                }
                let value = track.sample(frame);
                if !value.is_finite() {
                    return Err("補間結果が数値の範囲外です".into());
                }
                Ok(TrackSummary {
                    node: track.node,
                    key: track.key.clone(),
                    interpolation: track.interpolation,
                    frames: track.keys.iter().map(|k| k.frame).collect(),
                    value,
                })
            })
            .collect()
    }

    pub fn frame_seconds(&self, frame: u32) -> Result<f64, String> {
        if frame > self.end || self.end > MAX_FRAME || !(1..=120).contains(&self.fps) {
            return Err("フレーム範囲または FPS が無効です".into());
        }
        Ok(f64::from(frame) / f64::from(self.fps))
    }

    fn validate(&self) -> Result<Project, String> {
        self.frame_seconds(self.end)?;
        let base = decode_project(&self.base)?;
        if self.tracks.len() > MAX_TRACKS
            || self.tracks.iter().map(|t| t.keys.len()).sum::<usize>() > MAX_KEYS
        {
            return Err("キーフレームの上限を超えています".into());
        }
        let mut seen = BTreeSet::new();
        for track in &self.tracks {
            let spec = editable_input(&base.graph, track.node, &track.key)?;
            if !seen.insert((track.node, &track.key))
                || track.keys.is_empty()
                || track.keys.windows(2).any(|w| w[0].frame >= w[1].frame)
                || (spec.integer && track.interpolation == Interpolation::Linear)
            {
                return Err("キーフレームまたは補間方式が無効です".into());
            }
            for key in &track.keys {
                self.frame_seconds(key.frame)?;
                check_value(spec, key.value)?;
            }
        }
        Ok(base)
    }

    /// Insert or replace a key atomically; the interpolation mode is per track.
    pub fn record(
        &mut self,
        node: NodeId,
        key: &str,
        frame: u32,
        value: f64,
        interpolation: Interpolation,
    ) -> Result<(), String> {
        self.frame_seconds(frame)?;
        let mut candidate = self.clone();
        if let Some(track) = candidate
            .tracks
            .iter_mut()
            .find(|t| t.node == node && t.key == key)
        {
            track.interpolation = interpolation;
            match track.keys.binary_search_by_key(&frame, |k| k.frame) {
                Ok(i) => track.keys[i].value = value,
                Err(i) => track.keys.insert(i, Key { frame, value }),
            }
        } else {
            candidate.tracks.push(Track {
                node,
                key: key.into(),
                interpolation,
                keys: vec![Key { frame, value }],
            });
        }
        candidate.validate()?;
        *self = candidate;
        Ok(())
    }

    /// Remove one exact key; remove an empty track without touching the graph.
    pub fn remove_key(&mut self, node: NodeId, key: &str, frame: u32) -> Result<(), String> {
        self.frame_seconds(frame)?;
        let mut candidate = self.clone();
        let index = candidate
            .tracks
            .iter()
            .position(|t| t.node == node && t.key == key)
            .ok_or("トラックがありません")?;
        let track = &mut candidate.tracks[index];
        let index_key = track
            .keys
            .binary_search_by_key(&frame, |k| k.frame)
            .map_err(|_| "このフレームにキーがありません")?;
        track.keys.remove(index_key);
        if track.keys.is_empty() {
            candidate.tracks.remove(index);
        }
        candidate.validate()?;
        *self = candidate;
        Ok(())
    }

    pub fn snapshot(&self, frame: u32) -> Result<Project, String> {
        let base = self.validate()?;
        self.materialize(&base, frame)
    }

    fn materialize(&self, source: &Project, frame: u32) -> Result<Project, String> {
        self.frame_seconds(frame)?;
        let mut base = source.clone();
        for track in &self.tracks {
            let value = track.sample(frame);
            check_value(editable_input(&base.graph, track.node, &track.key)?, value)?;
            base.graph
                .node_mut(track.node)
                .ok_or("対象ノードがありません")?
                .params
                .insert(track.key.clone(), value);
        }
        base.validate()?;
        Ok(base)
    }

    /// Explicit adoption only. Scrubbing and offline frames never alter the
    /// original project or add undo entries. The native editor owns Undo.
    pub fn adopt(&self, frame: u32, project: &mut Project) -> Result<(), String> {
        let snapshot = self.snapshot(frame)?;
        let mut candidate = project.graph.clone();
        for track in &self.tracks {
            let value = track.sample(frame);
            check_value(
                editable_input(&project.graph, track.node, &track.key)?,
                value,
            )?;
            candidate
                .node_mut(track.node)
                .ok_or("対象ノードがありません")?
                .params
                .insert(track.key.clone(), value);
        }
        if candidate != snapshot.graph
            || !persistence::same_parameter_bits(&candidate, &snapshot.graph)
        {
            return Err("基準作品から時間軸以外の変更があります。採用できません".into());
        }
        candidate.validate()?;
        project.graph = candidate;
        Ok(())
    }

    /// Sequential offline evaluation through the existing restricted API.
    /// No queued frames, no wall-clock dependency and no retained geometry.
    pub fn visit_frames(
        &self,
        cancel: &(dyn Fn() -> bool + Sync),
        mut visitor: impl FnMut(u32, &Project, &Evaluation) -> Result<(), String>,
    ) -> Result<(), String> {
        let base = self.validate()?;
        for frame in 0..=self.end {
            if cancel() {
                return Err("フレーム評価を中止しました".into());
            }
            let project = self.materialize(&base, frame)?;
            let evaluation = crate::graph_api::evaluate(&project.graph, cancel)?;
            if evaluation.cancelled || cancel() {
                return Err("フレーム評価を中止しました".into());
            }
            visitor(frame, &project, &evaluation)?;
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Study {
    version: u32,
    pub gallery: Gallery,
    pub timeline: Option<Timeline>,
}

impl Default for Study {
    fn default() -> Self {
        Self {
            version: VERSION,
            gallery: Gallery::default(),
            timeline: None,
        }
    }
}

impl Study {
    fn validate(&self) -> Result<(), String> {
        if self.version != VERSION {
            return Err("未対応の設計比較ファイル形式です".into());
        }
        self.gallery.validate()?;
        if let Some(timeline) = &self.timeline {
            timeline.validate()?;
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_SIDECAR_BYTES {
            return Err("設計比較ファイルの容量上限を超えています".into());
        }
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_SIDECAR_BYTES {
            return Err("設計比較ファイルの容量上限を超えています".into());
        }
        let study: Self =
            serde_json::from_slice(bytes).map_err(|_| "設計比較ファイルが無効です")?;
        study.validate()?;
        Ok(study)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if !path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".nodesstudy.json"))
        {
            return Err("比較ファイル名は .nodesstudy.json を使用してください".into());
        }
        persistence::save_bytes_atomic(path, &self.encode()?)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        if !std::fs::metadata(path)
            .map_err(|e| e.to_string())?
            .is_file()
        {
            return Err("通常のファイルを選んでください".into());
        }
        let file = File::open(path).map_err(|e| e.to_string())?;
        if !file.metadata().map_err(|e| e.to_string())?.is_file() {
            return Err("通常のファイルを選んでください".into());
        }
        let mut bytes = Vec::new();
        file.take((MAX_SIDECAR_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        Self::decode(&bytes)
    }
}

/// Only formulas independently mapped to existing registered node operations.
/// This describes the operation, not a symbolic derivation of arbitrary trees.
fn formula(kind: NodeKind) -> Option<&'static str> {
    match kind {
        NodeKind::Add => Some("A + B"),
        NodeKind::Subtract => Some("A - B"),
        NodeKind::Multiply => Some("A × B"),
        NodeKind::Divide => Some("A / B (B ≠ 0)"),
        NodeKind::Power => Some("base^exponent (定義域に制限あり)"),
        _ => None,
    }
}

/// The caller must pass current evaluation or None, never a stale result.
/// No raw name, file path, script, error string, annotation or geometry is
/// emitted. Numeric inputs/outputs require explicit opt-in. No AI is invoked.
pub fn report_markdown(
    project: &Project,
    evaluation: Option<&Evaluation>,
    numbers: bool,
) -> String {
    const MAX_REPORT_NODES: usize = 512;
    let mut text = String::from("# NODES3D 設計グラフ解説\n\n");
    let mut nodes: Vec<_> = project.graph.nodes.iter().collect();
    nodes.sort_by_key(|n| n.id);
    let count = nodes.len();
    nodes.truncate(MAX_REPORT_NODES);
    let ids: BTreeSet<_> = nodes.iter().map(|n| n.id).collect();
    let evaluation = evaluation.filter(|e| !e.cancelled);
    let _ = writeln!(
        text,
        "ノード数: {count} / 形式 v{}\n",
        project.schema_version
    );
    if count > nodes.len() {
        let _ = writeln!(
            text,
            "先頭 {MAX_REPORT_NODES} ノードのみ記載（残り省略）。\n"
        );
    }
    text.push_str(
        "登録情報と明示接続を記載。単位が登録されていない値は不明。\
         クラスタ内部・隠れた依存・固定値の内容・ユーザー式・生のエラーは省略。\n\n\
         ## 接続図\n\n\x60\x60\x60mermaid\ngraph TD\n",
    );
    for node in &nodes {
        let _ = writeln!(text, "  n{}[\"{}: {:?}\"]", node.id, node.id, node.kind);
    }
    for node in &nodes {
        for spec in node.kind.spec().inputs {
            if let Some(source) = node.inputs.get(spec.key).filter(|&&id| ids.contains(&id)) {
                let _ = writeln!(text, "  n{} --> n{}", source, node.id);
            }
        }
    }
    text.push_str("\x60\x60\x60\n\n## ノード詳細\n");
    for node in nodes {
        let spec = node.kind.spec();
        let _ = writeln!(
            text,
            "\n### #{} {} ({:?})\n\n{}",
            node.id, spec.label, node.kind, spec.description
        );
        if let Some(expression) = formula(node.kind) {
            let _ = writeln!(text, "\n演算式（要素単位）: {expression}");
        }
        for port in spec.inputs {
            let unit = match (node.kind, port.key) {
                (NodeKind::Timer, "elapsed" | "interval") => "秒",
                (NodeKind::Point, "x" | "y" | "z") => "mm",
                _ => "不明 / 未登録",
            };
            let _ = write!(text, "\n- {} ({:?}; 単位: {unit})", port.key, port.kind);
            if let Some(source) = node.inputs.get(port.key) {
                let _ = write!(text, " ← #{source}");
            } else if numbers
                && let Some(value) = node.params.get(port.key).copied().or(port.default)
            {
                let _ = write!(text, " = {value}");
            }
        }
        let unit = match node.kind {
            NodeKind::Timer => "回",
            NodeKind::Point => "mm",
            _ => "不明・未登録",
        };
        let _ = writeln!(text, "\n\n出力型: {:?} / 単位: {unit}", spec.output);
        if node.off {
            text.push_str("状態: 無効\n");
        }
        if node.baked.is_some() {
            text.push_str("状態: 固定済み（内容非公開）\n");
        }
        match evaluation.and_then(|e| e.outputs.get(&node.id)) {
            Some(Ok(tree)) => {
                let _ = writeln!(
                    text,
                    "Data Tree: {} 枝、{} 要素",
                    tree.branches.len(),
                    tree.item_count()
                );
                if numbers && let Some(value) = scalar(tree) {
                    let _ = writeln!(text, "単一数値結果: {value}");
                }
            }
            Some(Err(_)) => text.push_str("計算エラー（詳細はアプリ内診断）\n"),
            None => text.push_str("未評価 / 結果なし\n"),
        }
    }
    text
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Offline static diagram for the first 64 stable IDs. The document includes
/// the fuller Markdown diagram and details separately; no user text is used.
fn report_svg(project: &Project) -> String {
    const LIMIT: usize = 64;
    const COLUMNS: usize = 4;
    let mut nodes: Vec<_> = project.graph.nodes.iter().collect();
    nodes.sort_by_key(|n| n.id);
    let count = nodes.len();
    nodes.truncate(LIMIT);
    let height = nodes.len().div_ceil(COLUMNS).max(1) * 90 + 20;
    let positions: std::collections::BTreeMap<_, _> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id, (20 + i % COLUMNS * 200, 20 + i / COLUMNS * 90)))
        .collect();
    let mut svg = format!(
        "<svg role=\"img\" aria-label=\"設計グラフの明示接続\" \
         xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 820 {height}\" \
         style=\"width:100%;max-width:1000px;height:auto;background:#fff\">\
         <defs><marker id=\"arrow\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" \
         markerWidth=\"6\" markerHeight=\"6\" orient=\"auto\">\
         <path d=\"M0 0L10 5L0 10Z\" fill=\"#53677b\"/></marker></defs>"
    );
    for n in &nodes {
        let (x, y) = positions[&n.id];
        for spec in n.kind.spec().inputs {
            if let Some(&(sx, sy)) = n.inputs.get(spec.key).and_then(|id| positions.get(id)) {
                let _ = write!(
                    svg,
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{x}\" y2=\"{}\" \
                     stroke=\"#53677b\" stroke-width=\"1.5\" marker-end=\"url(#arrow)\"/>",
                    sx + 160,
                    sy + 25,
                    y + 25
                );
            }
        }
    }
    for n in nodes {
        let (x, y) = positions[&n.id];
        let label: String = n.kind.spec().label.chars().take(12).collect();
        let label = escape_html(&label);
        let _ = write!(
            svg,
            "<rect x=\"{x}\" y=\"{y}\" width=\"160\" height=\"50\" rx=\"6\" \
             fill=\"#e8eef4\" stroke=\"#53677b\"/>\
             <text x=\"{}\" y=\"{}\" font-size=\"12\" fill=\"#1a2c3d\">#{}</text>\
             <text x=\"{}\" y=\"{}\" font-size=\"12\" fill=\"#1a2c3d\">{label}</text>",
            x + 8,
            y + 18,
            n.id,
            x + 8,
            y + 35
        );
    }
    svg.push_str("</svg>");
    if count > LIMIT {
        let _ = write!(svg, "<p>接続図は先頭{LIMIT}ノードのみ表示。</p>");
    }
    svg
}

/// Standalone HTML: an inert, actual SVG and escaped report text. No script,
/// CDN, external rendering, network, user-provided name, or raw diagnostics.
pub fn report_html(project: &Project, evaluation: Option<&Evaluation>, numbers: bool) -> String {
    let report = escape_html(&report_markdown(project, evaluation, numbers));
    let diagram = report_svg(project);
    format!(
        "<!doctype html><html lang=\"ja\"><meta charset=\"utf-8\"><title>NODES3D 設計グラフ解説</title>\
         <body><main><h1>NODES3D 設計グラフ解説</h1><h2>明示接続図</h2>{diagram}\
         <pre style=\"white-space:pre-wrap;overflow-wrap:anywhere\">{report}</pre></main></body></html>"
    )
}
