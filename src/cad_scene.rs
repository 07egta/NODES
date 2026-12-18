//! Document-local CAD objects, independent of graph preview and evaluation.
//!
//! Geometry is stored with the existing bounded Bake codec. Reference nodes
//! are explicit snapshots for the legacy evaluator, not a second editable
//! scene. No operation silently converts exact geometry into a mesh.
use crate::baked;
use crate::engine::{self, Evaluator};
use crate::model::{DataType, Graph, NodeId, NodeKind, Tree, Value};
use crate::persistence::{self, Project};
use crate::surface_kernel::{ExactSurface, Surface, SurfaceValue};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

mod presentation;
mod selection;
pub use presentation::{
    CadLayerStyle, CadLineType, CadObjectPresentation, EffectiveCadPresentation,
};
pub use selection::{CadSelectionFilter, CadSelectionKind};

pub const MAX_CAD_OBJECTS: usize = 1024;
pub const MAX_CAD_REFERENCES: usize = 4096;
pub const MAX_CAD_BYTES: usize = 2 * 1024 * 1024;
pub type Transform = [[f64; 4]; 4];
pub const IDENTITY_TRANSFORM: Transform = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 1., 0.],
    [0., 0., 0., 1.],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ObjectId(pub u64);

/// Project coordinates are millimetres. A layer is a document-local name/path,
/// not the transient preview layer ID. Advanced metadata/layers are separate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CadMetadata {
    pub name: String,
    pub layer: String,
    pub color: [u8; 4],
    pub attributes: BTreeMap<String, String>,
}

impl Default for CadMetadata {
    fn default() -> Self {
        Self {
            name: String::new(),
            layer: "Default".into(),
            color: [180, 180, 180, 255],
            attributes: BTreeMap::new(),
        }
    }
}

impl CadMetadata {
    fn validate(&self) -> Result<(), String> {
        let text_ok = |s: &str, limit| s.len() <= limit && !s.contains('\0');
        if !text_ok(&self.name, 512)
            || self.layer.is_empty()
            || !text_ok(&self.layer, 512)
            || self.attributes.len() > 128
            || self
                .attributes
                .iter()
                .any(|(k, v)| k.is_empty() || !text_ok(k, 256) || !text_ok(v, 4096))
        {
            return Err("CAD オブジェクトの属性が無効です。".into());
        }
        Ok(())
    }
}

/// The primary output's explicit branch/item address. This is provenance,
/// not a topological ID or automatic correspondence across graph revisions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSlot {
    pub node: NodeId,
    pub path: Vec<u32>,
    pub index: usize,
}

impl SourceSlot {
    fn validate(&self) -> Result<(), String> {
        if self.path.len() > 32 || self.index >= crate::model::MAX_ITEMS {
            return Err("生成元のデータツリー位置が無効です。".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CadObject {
    id: ObjectId,
    /// A single local-space geometry value. Arc shares immutable snapshots
    /// across project history. The legacy graph's Bake data is not canonical.
    geometry: Arc<serde_json::Value>,
    metadata: CadMetadata,
    #[serde(default, skip_serializing_if = "CadObjectPresentation::is_default")]
    presentation: CadObjectPresentation,
    transform: Transform,
    source: Option<SourceSlot>,
    revision: u64,
}

/// Read-only geometry fields used by the CAD properties panel.
/// A failed world transform must not erase a successfully decoded local kind.
pub struct CadGeometryProperties {
    pub kind: DataType,
    pub world_point: Result<Option<[f64; 3]>, String>,
}

#[cfg(test)]
mod geometry_properties_tests {
    use super::*;
    use crate::model::Mesh;
    use std::cell::Cell;

    thread_local! {
        static WORK: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    }

    pub(super) fn record_decode() {
        WORK.with(|work| {
            let (decode, transform) = work.get();
            work.set((decode + 1, transform));
        });
    }

    pub(super) fn record_transform() {
        WORK.with(|work| {
            let (decode, transform) = work.get();
            work.set((decode, transform + 1));
        });
    }

    fn measured<T>(f: impl FnOnce() -> T) -> (T, (usize, usize)) {
        WORK.with(|work| work.set((0, 0)));
        let result = f();
        (result, WORK.with(Cell::get))
    }

    type View = Result<(DataType, Result<Option<[f64; 3]>, String>), String>;

    fn world_point(value: Value) -> Option<[f64; 3]> {
        if let Value::Point(point) = value {
            Some(point)
        } else {
            None
        }
    }

    fn former_panel(object: &CadObject) -> View {
        let kind = object.local_value(&|| false).map(|value| value.kind());
        let world = object.world_value(&|| false).map(world_point);
        kind.map(|kind| (kind, world))
    }

    fn fused_panel(object: &CadObject) -> View {
        object
            .geometry_properties()
            .map(|display| (display.kind, display.world_point))
    }

    fn fixture(value: &Value) -> CadObject {
        let mut transform = IDENTITY_TRANSFORM;
        transform[0][3] = 10.0;
        transform[1][3] = -20.0;
        transform[2][3] = 30.0;
        CadObject {
            id: ObjectId(0),
            geometry: encode_geometry(value, &|| false).unwrap(),
            metadata: CadMetadata::default(),
            presentation: CadObjectPresentation::default(),
            transform,
            source: None,
            revision: 0,
        }
    }

    #[test]
    fn geometry_properties_decode_once_for_transformed_point_and_mesh() {
        let point = fixture(&Value::Point([1.0, 2.0, 3.0]));
        let mesh = fixture(&Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2]],
        })));
        for (object, expected) in [
            (point, (DataType::Point, Some([11.0, -18.0, 33.0]))),
            (mesh, (DataType::Mesh, None)),
        ] {
            let before = object.clone();
            let (old, old_work) = measured(|| former_panel(&object));
            let (fused, fused_work) = measured(|| fused_panel(&object));
            assert_eq!(fused, Ok((expected.0, Ok(expected.1))));
            assert_eq!(fused, old);
            assert_eq!(old_work, (2, 1));
            assert_eq!(fused_work, (1, 1));
            assert_eq!(object, before);
        }
    }

    #[test]
    fn geometry_properties_preserve_malformed_and_world_error_boundaries() {
        let mut bad_geometry = fixture(&Value::Point([1.0, 2.0, 3.0]));
        Arc::make_mut(&mut bad_geometry.geometry)["branches"][0]["items"][0]["point"] =
            serde_json::json!([1.0]);
        assert_eq!(bad_geometry.geometry_type(), Some(DataType::Point));
        let (old, old_work) = measured(|| former_panel(&bad_geometry));
        let (fused, fused_work) = measured(|| fused_panel(&bad_geometry));
        assert!(old.is_err());
        assert_eq!(fused, old);
        assert_eq!(old_work, (2, 0));
        assert_eq!(fused_work, (1, 0));

        let mut bad_world = fixture(&Value::Point([1.0, 2.0, 3.0]));
        bad_world.transform[1][1] = 0.0;
        let (old, old_work) = measured(|| former_panel(&bad_world));
        let (fused, fused_work) = measured(|| fused_panel(&bad_world));
        assert!(matches!(&old, Ok((DataType::Point, Err(_)))));
        assert_eq!(fused, old);
        assert_eq!(old_work, (2, 1));
        assert_eq!(fused_work, (1, 1));
    }
}

impl CadObject {
    pub fn id(&self) -> ObjectId {
        self.id
    }

    pub fn metadata(&self) -> &CadMetadata {
        &self.metadata
    }

    pub fn presentation(&self) -> &CadObjectPresentation {
        &self.presentation
    }

    pub fn transform(&self) -> Transform {
        self.transform
    }

    pub fn source(&self) -> Option<&SourceSlot> {
        self.source.as_ref()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Read the existing validated Bake item discriminant without decoding or
    /// tessellating geometry. Unknown tags are not misidentified as a type.
    pub fn geometry_type(&self) -> Option<DataType> {
        match self
            .geometry
            .get("branches")?
            .get(0)?
            .get("items")?
            .get(0)?
            .get("type")?
            .as_str()?
        {
            "point" => Some(DataType::Point),
            "curve" => Some(DataType::Curve),
            "surface" => Some(DataType::Surface),
            "brep" => Some(DataType::Brep),
            "mesh" => Some(DataType::Mesh),
            "cage" => Some(DataType::Cage),
            _ => None,
        }
    }

    pub fn local_value(&self, cancel: &dyn Fn() -> bool) -> Result<Value, String> {
        decode_geometry(&self.geometry, cancel)
    }

    /// Reuse exact existing transformations, refusing unsupported surface
    /// representations instead of converting their preview mesh.
    pub fn world_value(&self, cancel: &dyn Fn() -> bool) -> Result<Value, String> {
        let local = self.local_value(cancel)?;
        transform_value(&local, self.transform, cancel)
    }

    /// Inspect one immutable object with a single decode and the same checked
    /// world transform as `world_value`. Only points have a displayed position.
    pub fn geometry_properties(&self) -> Result<CadGeometryProperties, String> {
        let cancel = &|| false;
        let local = self.local_value(cancel)?;
        let kind = local.kind();
        let world_point = transform_value(&local, self.transform, cancel).map(|value| {
            if let Value::Point(point) = value {
                Some(point)
            } else {
                None
            }
        });
        Ok(CadGeometryProperties { kind, world_point })
    }

    fn advance_revision(&mut self) -> Result<(), String> {
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or("CAD オブジェクトの revision が上限です。")?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CadReference {
    pub node: NodeId,
    pub object: ObjectId,
    pub snapshot_revision: u64,
    /// Stable checksum of the exact stored snapshot, not an authentication token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    snapshot_fingerprint: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CadDiagnostic {
    MissingSource { object: ObjectId, node: NodeId },
    MissingReferenceNode { object: ObjectId, node: NodeId },
    ChangedReferenceNode { object: ObjectId, node: NodeId },
    StaleReference { object: ObjectId, node: NodeId },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CadScene {
    next_id: u64,
    objects: Vec<CadObject>,
    references: Vec<CadReference>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    layer_styles: BTreeMap<String, CadLayerStyle>,
}

impl CadScene {
    /// Once used, keep the ID high-water mark even after deleting everything.
    /// Only a never-used scene may be omitted for old v1 compatibility.
    pub fn is_pristine(&self) -> bool {
        self.next_id == 0
            && self.objects.is_empty()
            && self.references.is_empty()
            && self.layer_styles.is_empty()
    }

    /// Undo and redo may restore geometry, but IDs already handed out in this
    /// document must never be allocated to unrelated objects on a new branch.
    pub(crate) fn preserve_id_high_water(&mut self, other: &Self) {
        self.next_id = self.next_id.max(other.next_id);
    }

    pub fn objects(&self) -> &[CadObject] {
        &self.objects
    }

    pub fn references(&self) -> &[CadReference] {
        &self.references
    }

    pub fn get(&self, id: ObjectId) -> Option<&CadObject> {
        self.objects
            .binary_search_by_key(&id, CadObject::id)
            .ok()
            .map(|i| &self.objects[i])
    }

    fn get_mut(&mut self, id: ObjectId) -> Result<&mut CadObject, String> {
        let i = self
            .objects
            .binary_search_by_key(&id, CadObject::id)
            .map_err(|_| "CAD オブジェクトが見つかりません。".to_string())?;
        Ok(&mut self.objects[i])
    }

    pub fn diagnostics(&self, graph: &Graph) -> Vec<CadDiagnostic> {
        let mut diagnostics = Vec::new();
        for object in &self.objects {
            if let Some(source) = &object.source
                && graph.node(source.node).is_none()
            {
                diagnostics.push(CadDiagnostic::MissingSource {
                    object: object.id,
                    node: source.node,
                });
            }
        }
        for reference in &self.references {
            let object = reference.object;
            let node = reference.node;
            if graph.node(node).is_none() {
                diagnostics.push(CadDiagnostic::MissingReferenceNode { object, node });
            } else if !reference_matches(graph, reference) {
                diagnostics.push(CadDiagnostic::ChangedReferenceNode { object, node });
            } else if self
                .get(object)
                .is_some_and(|o| o.revision != reference.snapshot_revision)
            {
                diagnostics.push(CadDiagnostic::StaleReference { object, node });
            }
        }
        diagnostics
    }

    pub(crate) fn validate(&self, graph: &Graph, cancel: &dyn Fn() -> bool) -> Result<(), String> {
        if self.is_pristine() {
            return Ok(());
        }
        if self.objects.len() > MAX_CAD_OBJECTS
            || self.references.len() > MAX_CAD_REFERENCES
            || self.objects.windows(2).any(|w| w[0].id >= w[1].id)
            || self.objects.iter().any(|o| o.id.0 >= self.next_id)
        {
            return Err("CAD オブジェクトの個数または ID が無効です。".into());
        }
        self.validate_layer_styles()?;
        let mut seen = BTreeSet::new();
        for reference in &self.references {
            let object = self
                .get(reference.object)
                .ok_or("CAD 参照先が存在しません。")?;
            if !seen.insert(reference.node)
                || reference.node >= graph.next_id
                || reference.snapshot_revision > object.revision
            {
                return Err("CAD ノード参照が無効です。".into());
            }
        }
        for object in &self.objects {
            object.metadata.validate()?;
            validate_transform(object.transform)?;
            if let Some(source) = &object.source {
                source.validate()?;
                if source.node >= graph.next_id {
                    return Err("CAD 生成元 ID が無効です。".into());
                }
            }
        }
        if serde_json::to_vec(self).map_err(|e| e.to_string())?.len() > MAX_CAD_BYTES {
            return Err("CAD オブジェクトの合計サイズが 2 MiB を超えます。".into());
        }
        self.validate_cycles(graph)?;
        for object in &self.objects {
            engine::cancelled(cancel)?;
            object.world_value(cancel)?;
        }
        Ok(())
    }

    /// Add the potential explicit refresh dependencies to ordinary live
    /// graph wires (including wireless parameters). Frozen detached values
    /// do not contribute an edge. Missing nodes are diagnostics, not data loss.
    pub fn validate_cycles(&self, graph: &Graph) -> Result<(), String> {
        if self.references.is_empty() {
            return Ok(());
        }
        let mut indegree: BTreeMap<_, usize> = graph.nodes.iter().map(|n| (n.id, 0)).collect();
        let mut edges: Vec<_> = graph
            .nodes
            .iter()
            .flat_map(|n| n.inputs.values().map(move |&source| (source, n.id)))
            .collect();
        edges.extend(
            crate::remote_nodes::sources(graph)
                .into_iter()
                .map(|(target, source)| (source, target)),
        );
        for reference in &self.references {
            if reference_matches(graph, reference)
                && let Some(source) = self.get(reference.object).and_then(CadObject::source)
                && indegree.contains_key(&source.node)
            {
                edges.push((source.node, reference.node));
            }
        }
        let mut outgoing: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
        for (source, target) in edges {
            if !indegree.contains_key(&source) {
                return Err("存在しないノードへの接続があります。".into());
            }
            *indegree.get_mut(&target).ok_or("接続先が存在しません。")? += 1;
            outgoing.entry(source).or_default().push(target);
        }
        let mut ready: VecDeque<_> = indegree
            .iter()
            .filter_map(|(&id, &count)| (count == 0).then_some(id))
            .collect();
        let mut visited = 0;
        while let Some(id) = ready.pop_front() {
            visited += 1;
            if let Some(children) = outgoing.get(&id) {
                for child in children {
                    let count = indegree.get_mut(child).ok_or("接続先が存在しません。")?;
                    *count -= 1;
                    if *count == 0 {
                        ready.push_back(*child);
                    }
                }
            }
        }
        if visited != indegree.len() {
            return Err(
                "CAD オブジェクトとノードの参照が循環します。リンクを解除してください。".into(),
            );
        }
        Ok(())
    }
}

fn is_reference_node(graph: &Graph, id: NodeId) -> bool {
    graph.node(id).is_some_and(|n| {
        n.kind == NodeKind::Reroute
            && n.inputs.is_empty()
            && n.baked.as_ref().is_some_and(|b| b.inputs.is_empty())
    })
}

// FNV-1a over the bounded Bake JSON. This detects accidental replacement
// without a second stored shape, and is stable across save/reload and processes.
fn reference_fingerprint(graph: &Graph, id: NodeId) -> Option<u64> {
    if !is_reference_node(graph, id) {
        return None;
    }
    let data = &graph.node(id)?.baked.as_ref()?.data;
    let bytes = serde_json::to_vec(data).ok()?;
    if bytes.len() > baked::MAX_BAKED_BYTES {
        return None;
    }
    Some(bytes.iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    }))
}

fn reference_matches(graph: &Graph, reference: &CadReference) -> bool {
    reference
        .snapshot_fingerprint
        .is_some_and(|expected| reference_fingerprint(graph, reference.node) == Some(expected))
}

fn geometry_kind(value: &Value) -> Result<(), String> {
    match value {
        Value::Point(_)
        | Value::Curve(_)
        | Value::Surface(_)
        | Value::Brep(_)
        | Value::Mesh(_)
        | Value::Cage(_) => Ok(()),
        _ => Err("この値は独立 CAD 形状として保存できません。".into()),
    }
}

fn compatible_geometry(old: &Value, new: &Value) -> Result<(), String> {
    if old.kind() != new.kind()
        || matches!((old, new), (Value::Curve(a), Value::Curve(b)) if a.geometry.is_some() && b.geometry.is_none())
    {
        return Err(
            "形状の種類または精度が変わる置換はできません。別のオブジェクトを作成してください。"
                .into(),
        );
    }
    Ok(())
}

fn decode_geometry(data: &serde_json::Value, cancel: &dyn Fn() -> bool) -> Result<Value, String> {
    #[cfg(test)]
    geometry_properties_tests::record_decode();
    if serde_json::to_vec(data).map_err(|e| e.to_string())?.len() > baked::MAX_BAKED_BYTES {
        return Err("CAD 形状のサイズが 1 MiB を超えます。".into());
    }
    let mut tree = baked::decode_tree(data, cancel)?;
    if tree.branches.len() != 1 || tree.item_count() != 1 {
        return Err("CAD オブジェクトには一つの形状が必要です。".into());
    }
    let value = tree
        .branches
        .remove(&vec![0])
        .and_then(|mut items| items.pop())
        .ok_or("CAD 形状のデータツリーが無効です。")?;
    geometry_kind(&value)?;
    Ok(value)
}

fn encode_geometry(
    value: &Value,
    cancel: &dyn Fn() -> bool,
) -> Result<Arc<serde_json::Value>, String> {
    geometry_kind(value)?;
    let tree = engine::checked_tree(Tree::single(value.clone()), cancel)?;
    let (data, _) = baked::encode_data(&tree)?;
    let decoded = decode_geometry(&data, cancel)?;
    compatible_geometry(value, &decoded)?;
    Ok(Arc::new(data))
}

fn validate_transform(m: Transform) -> Result<(), String> {
    if m.iter()
        .flatten()
        .any(|x| !x.is_finite() || x.abs() > 1.0e9)
        || m[3] != [0., 0., 0., 1.]
    {
        return Err("CAD 変換行列が無効です。".into());
    }
    let [a, b, c, _] = m;
    let det = a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0]);
    // Refuse singular/mirrored transformations here; a mirror command needs
    // orientation-aware topology handling (not part of this scene contract).
    if !det.is_finite() || det <= 0. {
        return Err("特異または鏡映変換はこの CAD 変換 API では未対応です。".into());
    }
    Ok(())
}

fn transform_value(
    value: &Value,
    m: Transform,
    cancel: &dyn Fn() -> bool,
) -> Result<Value, String> {
    #[cfg(test)]
    geometry_properties_tests::record_transform();
    validate_transform(m)?;
    engine::cancelled(cancel)?;
    if m == IDENTITY_TRANSFORM {
        return Ok(value.clone());
    }
    let vector =
        |p: [f64; 3]| std::array::from_fn(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2]);
    let point = |p: [f64; 3]| {
        let v: [f64; 3] = vector(p);
        std::array::from_fn(|i| v[i] + m[i][3])
    };
    let transformed = match value {
        Value::Point(_) | Value::Curve(_) | Value::Mesh(_) => {
            engine::map_affine_shape(value, point, cancel)?
        }
        Value::Surface(s) => {
            let form = match s.geometry().exact_form()? {
                ExactSurface::Plane { origin, u, v } => ExactSurface::Plane {
                    origin: point(origin),
                    u: vector(u),
                    v: vector(v),
                },
                ExactSurface::Nurbs {
                    nu,
                    nv,
                    pu,
                    pv,
                    ku,
                    kv,
                    points,
                    weights,
                } => ExactSurface::Nurbs {
                    nu,
                    nv,
                    pu,
                    pv,
                    ku,
                    kv,
                    points: points.into_iter().map(point).collect(),
                    weights,
                },
                _ => {
                    return Err(
                        "この解析曲面の厳密な変換は未対応です。形状は変更されません。".into(),
                    );
                }
            };
            let surface = Surface::from_exact_form(form)?;
            Value::Surface(Arc::new(SurfaceValue::new(surface, cancel)?))
        }
        Value::Brep(b) => {
            let mut copies = crate::kernel_ops::transformed_copies(b, &[m], "CAD 変換", cancel)?;
            let body = copies.pop().ok_or("CAD B-rep の変換結果がありません。")?;
            Value::Brep(Arc::new(body))
        }
        Value::Cage(c) => {
            let cage = crate::subd::Cage::from_stored(
                c.vertices().iter().copied().map(point).collect(),
                c.faces().to_vec(),
                c.creases().clone(),
                c.semi_sharp_edges().clone(),
                cancel,
            )?;
            Value::Cage(Arc::new(cage))
        }
        _ => return Err("この CAD 形状の変換は未対応です。".into()),
    };
    engine::checked_tree(Tree::single(transformed.clone()), cancel)?;
    compatible_geometry(value, &transformed)?;
    Ok(transformed)
}

fn read_source(
    project: &Project,
    source: &SourceSlot,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Value, String> {
    source.validate()?;
    project.validate_with_cancel(cancel)?;
    if project.graph.node(source.node).is_none() {
        return Err("CAD オブジェクトの生成元が削除されています。".into());
    }
    let evaluation = Evaluator::default().evaluate(&project.graph, cancel);
    if evaluation.cancelled {
        return Err("計算を停止しました。".into());
    }
    engine::cancelled(cancel)?;
    let tree = evaluation
        .outputs
        .get(&source.node)
        .ok_or("生成元の出力がありません。")?
        .as_ref()
        .map_err(Clone::clone)?;
    tree.branches
        .get(&source.path)
        .and_then(|items| items.get(source.index))
        .cloned()
        .ok_or_else(|| "生成元の形状が見つかりません。".into())
}

/// All public edits stage a whole project (sharing immutable CAD geometry)
/// and check the same document and file-size constraints as normal saves.
/// The caller may checkpoint the pre-edit Project with the existing History.
fn commit(
    project: &mut Project,
    candidate: Project,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    candidate.validate_with_cancel(cancel)?;
    persistence::check_encoded_size(&candidate)?;
    engine::cancelled(cancel)?;
    *project = candidate;
    Ok(())
}

impl Project {
    /// Insert a direct CAD shape into a document, including a graph-free one.
    pub fn cad_insert(
        &mut self,
        value: &Value,
        metadata: CadMetadata,
        cancel: &dyn Fn() -> bool,
    ) -> Result<ObjectId, String> {
        self.cad_insert_with_source(value, metadata, None, cancel)
    }

    /// Bake one selected primary-output item without changing the source node.
    /// Re-evaluate the current graph rather than a possibly stale viewport.
    pub fn cad_bake(
        &mut self,
        source: SourceSlot,
        metadata: CadMetadata,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<ObjectId, String> {
        let value = read_source(self, &source, cancel)?;
        self.cad_insert_with_source(&value, metadata, Some(source), cancel)
    }

    fn cad_insert_with_source(
        &mut self,
        value: &Value,
        metadata: CadMetadata,
        source: Option<SourceSlot>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<ObjectId, String> {
        metadata.validate()?;
        if self.cad_scene.objects.len() >= MAX_CAD_OBJECTS {
            return Err("CAD オブジェクト数が上限です。".into());
        }
        let geometry = encode_geometry(value, cancel)?;
        let mut candidate = self.clone();
        let id = ObjectId(candidate.cad_scene.next_id);
        candidate.cad_scene.next_id = id.0.checked_add(1).ok_or("CAD ID が上限です。")?;
        candidate.cad_scene.objects.push(CadObject {
            id,
            geometry,
            metadata,
            presentation: CadObjectPresentation::default(),
            transform: IDENTITY_TRANSFORM,
            source,
            revision: 0,
        });
        commit(self, candidate, cancel)?;
        Ok(id)
    }

    /// Copy the exact stored local shape, placement and metadata into a new
    /// independent object. Source and downstream reference links are not copied.
    /// The original immutable geometry payload is shared until either is edited.
    pub fn cad_duplicate(
        &mut self,
        id: ObjectId,
        cancel: &dyn Fn() -> bool,
    ) -> Result<ObjectId, String> {
        engine::cancelled(cancel)?;
        if self.cad_scene.objects.len() >= MAX_CAD_OBJECTS {
            return Err("CAD オブジェクト数が上限です。".into());
        }
        let mut object = self
            .cad_scene
            .get(id)
            .ok_or("CAD オブジェクトが見つかりません。")?
            .clone();
        let mut candidate = self.clone();
        let new_id = ObjectId(candidate.cad_scene.next_id);
        candidate.cad_scene.next_id = new_id.0.checked_add(1).ok_or("CAD ID が上限です。")?;
        object.id = new_id;
        object.source = None;
        object.revision = 0;
        candidate.cad_scene.objects.push(object);
        commit(self, candidate, cancel)?;
        Ok(new_id)
    }

    /// Duplicate a selection as one atomic document edit, preserving input order.
    /// This reuses the same stored shape and metadata contract as cad_duplicate.
    /// Duplicate source IDs are rejected rather than creating accidental copies.
    /// The caller takes one History checkpoint immediately before this operation.
    pub fn cad_duplicate_many(
        &mut self,
        ids: &[ObjectId],
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<ObjectId>, String> {
        engine::cancelled(cancel)?;
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let count = self
            .cad_scene
            .objects
            .len()
            .checked_add(ids.len())
            .ok_or("CAD オブジェクト数が上限です。")?;
        if count > MAX_CAD_OBJECTS {
            return Err("CAD オブジェクト数が上限です。".into());
        }
        let mut seen = BTreeSet::new();
        let mut originals = Vec::with_capacity(ids.len());
        for &id in ids {
            engine::cancelled(cancel)?;
            if !seen.insert(id) {
                return Err("CAD 複製対象が重複しています。".into());
            }
            originals.push(
                self.cad_scene
                    .get(id)
                    .ok_or("CAD オブジェクトが見つかりません。")?
                    .clone(),
            );
        }
        let mut candidate = self.clone();
        let mut result = Vec::with_capacity(originals.len());
        for mut object in originals {
            engine::cancelled(cancel)?;
            let id = ObjectId(candidate.cad_scene.next_id);
            candidate.cad_scene.next_id = id.0.checked_add(1).ok_or("CAD ID が上限です。")?;
            object.id = id;
            object.source = None;
            object.revision = 0;
            candidate.cad_scene.objects.push(object);
            result.push(id);
        }
        commit(self, candidate, cancel)?;
        Ok(result)
    }

    /// Replace only the independent local shape. Source and downstream
    /// snapshot nodes are unchanged until an explicit refresh.
    pub fn cad_replace_geometry(
        &mut self,
        id: ObjectId,
        value: &Value,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        self.cad_scene.require_unlocked(id)?;
        let mut candidate = self.clone();
        let object = candidate.cad_scene.get_mut(id)?;
        compatible_geometry(&object.local_value(cancel)?, value)?;
        let geometry = encode_geometry(value, cancel)?;
        if object.geometry != geometry {
            object.geometry = geometry;
            object.advance_revision()?;
        }
        commit(self, candidate, cancel)
    }

    pub fn cad_set_transform(
        &mut self,
        id: ObjectId,
        transform: Transform,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        self.cad_scene.require_unlocked(id)?;
        let mut candidate = self.clone();
        let object = candidate.cad_scene.get_mut(id)?;
        if object.transform != transform {
            object.transform = transform;
            object.advance_revision()?;
        }
        commit(self, candidate, cancel)
    }

    pub fn cad_set_metadata(&mut self, id: ObjectId, metadata: CadMetadata) -> Result<(), String> {
        metadata.validate()?;
        let mut candidate = self.clone();
        candidate.cad_scene.get_mut(id)?.metadata = metadata;
        commit(self, candidate, &|| false)
    }

    /// Explicitly replace the local geometry from its current source slot.
    /// Keep the independent object's ID, attributes and placement. The caller
    /// must confirm the slot still identifies the intended geometry.
    pub fn cad_refresh_source(
        &mut self,
        id: ObjectId,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<(), String> {
        self.cad_scene.require_unlocked(id)?;
        let source = self
            .cad_scene
            .get(id)
            .and_then(CadObject::source)
            .ok_or("CAD オブジェクトに生成元リンクがありません。")?
            .clone();
        let value = read_source(self, &source, cancel)?;
        self.cad_replace_geometry(id, &value, cancel)
    }

    pub fn cad_detach_source(&mut self, id: ObjectId) -> Result<(), String> {
        let mut candidate = self.clone();
        candidate.cad_scene.get_mut(id)?.source = None;
        commit(self, candidate, &|| false)
    }

    /// Create an ordinary frozen Reroute output that feeds the existing
    /// evaluator and downstream nodes. The CAD object remains authoritative.
    pub fn cad_reference(
        &mut self,
        id: ObjectId,
        position: [f32; 2],
        cancel: &dyn Fn() -> bool,
    ) -> Result<NodeId, String> {
        if self.cad_scene.references.len() >= MAX_CAD_REFERENCES {
            return Err("CAD 参照数が上限です。".into());
        }
        let object = self
            .cad_scene
            .get(id)
            .ok_or("CAD オブジェクトがありません。")?;
        let world = object.world_value(cancel)?;
        let revision = object.revision;
        let mut candidate = self.clone();
        let node = candidate.graph.add(NodeKind::Reroute, position)?;
        candidate.graph.bake_node(node, &Tree::single(world))?;
        candidate
            .graph
            .node_mut(node)
            .ok_or("CAD 参照ノードがありません。")?
            .name = format!("CAD {}", id.0);
        let fingerprint = reference_fingerprint(&candidate.graph, node)
            .ok_or("CAD 参照の固定値を確認できません。")?;
        candidate.cad_scene.references.push(CadReference {
            node,
            object: id,
            snapshot_revision: revision,
            snapshot_fingerprint: Some(fingerprint),
        });
        commit(self, candidate, cancel)?;
        Ok(node)
    }

    /// Refresh one reference's snapshot, preserving its ID and downstream
    /// wires. Refuse a deleted/repurposed node rather than replacing it.
    pub fn cad_refresh_reference(
        &mut self,
        node: NodeId,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        let mut candidate = self.clone();
        let index = candidate
            .cad_scene
            .references
            .iter()
            .position(|r| r.node == node)
            .ok_or("CAD 参照が見つかりません。")?;
        if !reference_matches(&candidate.graph, &candidate.cad_scene.references[index]) {
            return Err("CAD 参照ノードが削除または変更されています。".into());
        }
        let object = candidate
            .cad_scene
            .get(candidate.cad_scene.references[index].object)
            .ok_or("CAD 参照先が存在しません。")?;
        let world = object.world_value(cancel)?;
        let revision = object.revision;
        candidate
            .graph
            .node_mut(node)
            .ok_or("CAD 参照ノードがありません。")?
            .baked = None;
        candidate.graph.bake_node(node, &Tree::single(world))?;
        let fingerprint = reference_fingerprint(&candidate.graph, node)
            .ok_or("CAD 参照の固定値を確認できません。")?;
        candidate.cad_scene.references[index].snapshot_revision = revision;
        candidate.cad_scene.references[index].snapshot_fingerprint = Some(fingerprint);
        commit(self, candidate, cancel)
    }

    /// Remove the link, not the node or its last snapshot. A deleted node's
    /// stale reference can also be removed explicitly.
    pub fn cad_detach_reference(&mut self, node: NodeId) -> Result<(), String> {
        let mut candidate = self.clone();
        let before = candidate.cad_scene.references.len();
        candidate.cad_scene.references.retain(|r| r.node != node);
        if before == candidate.cad_scene.references.len() {
            return Err("CAD 参照が見つかりません。".into());
        }
        commit(self, candidate, &|| false)
    }

    /// No implicit cascading deletion of references or source nodes.
    pub fn cad_remove(&mut self, id: ObjectId) -> Result<(), String> {
        self.cad_scene.require_unlocked(id)?;
        let mut candidate = self.clone();
        if candidate
            .cad_scene
            .references
            .iter()
            .any(|r| r.object == id)
        {
            return Err("CAD オブジェクトは参照中です。先にリンクを解除してください。".into());
        }
        let before = candidate.cad_scene.objects.len();
        candidate.cad_scene.objects.retain(|o| o.id != id);
        if before == candidate.cad_scene.objects.len() {
            return Err("CAD オブジェクトが見つかりません。".into());
        }
        commit(self, candidate, &|| false)
    }

    /// Use this entry point for graph wiring when a CAD scene is present.
    /// It validates the potential explicit-refresh dependencies atomically.
    pub fn cad_connect(&mut self, from: NodeId, to: NodeId, input: &str) -> Result<(), String> {
        let mut candidate = self.clone();
        candidate.graph.connect(from, to, input)?;
        commit(self, candidate, &|| false)
    }
}
