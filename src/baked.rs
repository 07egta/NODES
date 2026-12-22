//! 「値として固定」（Bake / Internalise 相当、Issue #76）。
//!
//! 固定したノードは、その時点の出力を作品の中に JSON で保持し、上流との接続を切り離す。
//! 切り離した接続は `Baked::inputs` に残し、「固定を解除」で戻す。固定中は再計算せず、
//! 保持した値を返す（評価側は `decode_tree` を通す。結果はキャッシュされる）。
//!
//! 保存形式は `.morph` のノードの任意フィールド `baked`（末尾追加・既定では書かない）。
//! 対応する値は数値・点・メッシュ（従来どおり）・パス・Null に加え、NURBS 曲線（非周期・らせん以外）、
//! 厳密な曲面（平面・NURBS（非周期）・円錐台・球・トーラス）、厳密 B-rep（STEP 文字列）、
//! 多角形の SubD ケージ（格子・T-spline を除く）。ソリッド（閉じた箱）・Gコードは断る。
//! 旧版は未知の値の種類を読めないため、こうした値を含む作品は旧版で開けない。
use crate::curve_geometry::{CurveGeometry, NurbsCurve};
use crate::kernel_bridge as kb;
use crate::model::{Baked, Curve, Graph, MAX_ITEMS, MAX_TOTAL_WEIGHT, Mesh, NodeId, Tree, Value};
use crate::subd::Cage;
use crate::surface_kernel::{ExactSurface, Surface, SurfaceValue};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::sync::Arc;

/// Serialized size limit of one fixed value.
pub const MAX_BAKED_BYTES: usize = 1024 * 1024;
/// Serialized size limit of all fixed values in one work (the file limit is 8 MiB).
pub const MAX_BAKED_TOTAL_BYTES: usize = 4 * 1024 * 1024;
/// Longest branch path accepted in a fixed value (matches `checked_tree`).
const MAX_PATH_LEN: usize = 32;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TreeJson<T> {
    branches: Vec<BranchJson<T>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BranchJson<T> {
    path: Vec<u32>,
    items: Vec<T>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ItemJson {
    Number {
        value: f64,
    },
    Point {
        point: [f64; 3],
    },
    Mesh {
        vertices: Vec<[f64; 3]>,
        triangles: Vec<[u32; 3]>,
    },
    Path {
        path: Vec<u32>,
    },
    Null,
    Text {
        text: String,
    },
    /// A NURBS curve (or point list) with the display points it had when fixed.
    Curve {
        curve: CurveJson,
    },
    /// An exact surface (plane, NURBS, frustum, sphere or torus).
    Surface {
        surface: ExactSurface,
    },
    /// An exact B-rep, stored as the kernel's STEP text (NURBS faces are kept exactly).
    /// A recovered Boolean fallback preview is stored only when it is in use.
    Brep {
        step: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recovered_preview: Option<RecoveredPreviewJson>,
    },
    /// A plain polygon SubD cage (grid and T-spline cages are refused).
    Cage {
        cage: CageJson,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecoveredPreviewJson {
    vertices: Vec<[f64; 3]>,
    triangles: Vec<[u32; 3]>,
}

#[derive(Serialize)]
struct RecoveredPreviewRef<'a> {
    vertices: &'a [[f64; 3]],
    triangles: &'a [[u32; 3]],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CurveJson {
    points: Vec<[f64; 3]>,
    closed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nurbs: Option<NurbsJson>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NurbsJson {
    degree: usize,
    knots: Vec<f64>,
    weights: Vec<f64>,
    points: Vec<[f64; 3]>,
    interval: [f64; 2],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CageJson {
    vertices: Vec<[f64; 3]>,
    faces: Vec<Vec<u32>>,
    creases: Vec<[u32; 2]>,
    semi_sharp: Vec<SemiSharpJson>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SemiSharpJson {
    edge: [u32; 2],
    weight: f64,
}

// Encoding is read-only: keep the exact same JSON fields as ItemJson while
// borrowing large arrays from the evaluated, immutable geometry. Decoding
// continues to own its data and the on-disk format is unchanged.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ItemRef<'a> {
    Number {
        value: f64,
    },
    Point {
        point: [f64; 3],
    },
    Mesh {
        vertices: &'a [[f64; 3]],
        triangles: &'a [[u32; 3]],
    },
    Path {
        path: &'a [u32],
    },
    Null,
    Text {
        text: &'a str,
    },
    Curve {
        curve: CurveRef<'a>,
    },
    Surface {
        surface: ExactSurface,
    },
    Brep {
        step: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        recovered_preview: Option<RecoveredPreviewRef<'a>>,
    },
    Cage {
        cage: CageRef<'a>,
    },
}

#[derive(Serialize)]
struct CurveRef<'a> {
    points: &'a [[f64; 3]],
    closed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    nurbs: Option<NurbsRef<'a>>,
}

#[derive(Serialize)]
struct NurbsRef<'a> {
    degree: usize,
    knots: &'a [f64],
    weights: Vec<f64>,
    points: Vec<[f64; 3]>,
    interval: [f64; 2],
}

#[derive(Serialize)]
struct CageRef<'a> {
    vertices: &'a [[f64; 3]],
    faces: &'a [Vec<u32>],
    creases: Vec<[u32; 2]>,
    semi_sharp: Vec<SemiSharpJson>,
}

#[derive(Default)]
struct LimitedJson {
    bytes: Vec<u8>,
    attempted: usize,
}

impl Write for LimitedJson {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        self.attempted = self.bytes.len().saturating_add(chunk.len());
        if self.attempted > MAX_BAKED_BYTES {
            return Err(io::Error::other("fixed value size limit"));
        }
        self.bytes.extend_from_slice(chunk);
        Ok(chunk.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn finite(p: [f64; 3]) -> bool {
    p.iter().all(|c| c.is_finite())
}

/// The count and coordinate bounds `restore_recovered_preview` requires. Both
/// sides must use the same constants: the mesh node limits, not the larger
/// kernel tessellation limit.
fn preview_within_limits(preview: &Mesh) -> bool {
    preview.vertices.len() <= crate::model::MAX_VERTICES
        && preview.triangles.len() <= crate::model::MAX_TRIANGLES
        && preview.vertices.iter().all(|p| {
            finite(*p)
                && p.iter()
                    .all(|coordinate| coordinate.abs() <= kb::limits::MAX_COORDINATE)
        })
        // Every index must be in range before the reader's volume/bounds pass
        // indexes the vertices directly.
        && preview
            .triangles
            .iter()
            .flatten()
            .all(|&id| (id as usize) < preview.vertices.len())
}

/// The same checks the reader applies, so a preview that would be dropped on
/// load is never stored in the first place. The validation is delegated to the
/// reader's own `restore_recovered_preview` on a throwaway copy, which keeps
/// the counts, coordinate range, watertightness, volume and bounds rules in
/// lockstep. The body is unchanged either way.
fn preview_storage_error(body: &kb::BrepValue, preview: &Mesh) -> Result<(), String> {
    // Cheap rejection before copying a large body.
    if !preview_within_limits(preview) {
        return Err("回復した表示メッシュが保存できる個数または座標の範囲を超えています。".into());
    }
    let mut candidate = body.clone();
    candidate.restore_recovered_preview(preview.clone(), &|| false)
}

fn encode_brep<'a>(
    body: &kb::BrepValue,
    recovered_preview: Option<&'a Mesh>,
) -> Result<ItemRef<'a>, String> {
    // STEP keeps the NURBS faces exactly; the stored string must fit the limit.
    let step = kb::step_export(&[body], &|| false)
        .map_err(|_| "この B-rep は値として固定できません。".to_string())?;
    if step.len() > MAX_BAKED_BYTES {
        return Err(size_error(step.len()));
    }
    // A preview the reader would reject is display-only and skipped; the exact
    // STEP body is still stored, and the in-memory fallback is not modified.
    let recovered_preview = recovered_preview
        .filter(|preview| preview_storage_error(body, preview).is_ok())
        .map(|preview| RecoveredPreviewRef {
            vertices: preview.vertices.as_slice(),
            triangles: preview.triangles.as_slice(),
        });
    Ok(ItemRef::Brep {
        step,
        recovered_preview,
    })
}

fn encode_item(value: &Value) -> Result<ItemRef<'_>, String> {
    match value {
        Value::Number(v) if v.is_finite() => Ok(ItemRef::Number { value: *v }),
        Value::Point(p) if finite(*p) => Ok(ItemRef::Point { point: *p }),
        Value::Mesh(m) => {
            // Refuse a single oversized mesh before scanning its coordinates.
            // Each JSON triplet plus its separators needs about eight bytes.
            let lower_bound = (m.vertices.len() + m.triangles.len()).saturating_mul(8);
            if lower_bound > MAX_BAKED_BYTES {
                return Err(size_error(lower_bound));
            }
            if !m.vertices.iter().all(|p| finite(*p)) {
                return Err("メッシュの座標が有限の数値ではありません。".into());
            }
            Ok(ItemRef::Mesh {
                vertices: &m.vertices,
                triangles: &m.triangles,
            })
        }
        Value::Path(p) => {
            crate::data_tree::validate_path(p)?;
            Ok(ItemRef::Path { path: p.as_slice() })
        }
        Value::Null => Ok(ItemRef::Null),
        Value::Curve(c) => encode_curve(c).map(|curve| ItemRef::Curve { curve }),
        Value::Surface(s) => {
            let surface = s
                .geometry()
                .exact_form()
                .map_err(|_| "この曲面は値として固定できません。".to_string())?;
            Ok(ItemRef::Surface { surface })
        }
        Value::Brep(b) => encode_brep(b, b.recovered_preview().map(|preview| preview.as_ref())),
        Value::Cage(c) => encode_cage(c).map(|cage| ItemRef::Cage { cage }),
        Value::Text(t) => {
            if t.len() > crate::text_nodes::MAX_TEXT_BYTES {
                return Err(crate::text_nodes::too_long_message());
            }
            Ok(ItemRef::Text { text: t })
        }
        other => Err(format!(
            "「{}」は値として固定できません。固定できるのは数値・点・メッシュ・文字列・パス・Null・曲線・曲面・B-rep・SubD（格子とT-splineを除く）です。",
            other.kind().label()
        )),
    }
}

fn encode_curve(c: &Curve) -> Result<CurveRef<'_>, String> {
    if !c.points.iter().all(|p| finite(*p)) {
        return Err("曲線の座標が有限の数値ではありません。".into());
    }
    let nurbs = match &c.geometry {
        None => None,
        Some(g) => {
            let n = g.as_nurbs().ok_or(
                "らせん曲線は値として固定できません。NURBS 曲線に変換してから固定してください。",
            )?;
            if n.periodic() {
                return Err(
                    "周期的な曲線は値として固定できません。開いた曲線にしてから固定してください。"
                        .into(),
                );
            }
            Some(NurbsRef {
                degree: n.degree(),
                knots: n.knots(),
                weights: n.weights(),
                points: n.control_points(),
                interval: g.domain(),
            })
        }
    };
    Ok(CurveRef {
        points: &c.points,
        closed: c.closed,
        nurbs,
    })
}

fn encode_cage(c: &Cage) -> Result<CageRef<'_>, String> {
    if c.grid().is_some() || c.tspline().is_some() {
        return Err(
            "格子ケージと T-spline ケージは値として固定できません。「T-spline → B-rep」で厳密な面にしてから固定してください。"
                .into(),
        );
    }
    Ok(CageRef {
        vertices: c.vertices(),
        faces: c.faces(),
        creases: c.creases().iter().map(|&(a, b)| [a, b]).collect(),
        semi_sharp: c
            .semi_sharp_edges()
            .iter()
            .map(|(&(a, b), &weight)| SemiSharpJson {
                edge: [a, b],
                weight,
            })
            .collect(),
    })
}

fn preview_dropped_notice(reason: &str) -> String {
    format!(
        "表示用プレビューを検証できなかったため破棄しました（{reason}）。形状データは保持しています。"
    )
}

fn decode_item(
    item: ItemJson,
    cancel: &dyn Fn() -> bool,
    notices: &mut Vec<String>,
) -> Result<Value, String> {
    Ok(match item {
        ItemJson::Number { value } => Value::Number(value),
        ItemJson::Point { point } => Value::Point(point),
        ItemJson::Mesh {
            vertices,
            triangles,
        } => Value::Mesh(Arc::new(Mesh {
            vertices,
            triangles,
        })),
        ItemJson::Path { path } => {
            crate::data_tree::validate_path(&path)?;
            Value::Path(path)
        }
        ItemJson::Null => Value::Null,
        ItemJson::Text { text } => Value::Text(Arc::from(text)),
        ItemJson::Curve { curve } => Value::Curve(Arc::new(decode_curve(curve)?)),
        ItemJson::Surface { surface } => {
            let geometry = Surface::from_exact_form(surface)?;
            Value::Surface(Arc::new(SurfaceValue::new(geometry, cancel)?))
        }
        ItemJson::Brep {
            step,
            recovered_preview,
        } => {
            let mut bodies = kb::step_import(&step, cancel)?;
            if bodies.len() != 1 {
                return Err("固定された B-rep の個数が正しくありません。".into());
            }
            let mut body = bodies.remove(0);
            if let Some(preview) = recovered_preview {
                // The preview is a display-only cache. A preview that no longer
                // matches the exact body must never stop a project from opening:
                // keep the body and report the drop to the caller.
                let indices_valid = preview
                    .triangles
                    .iter()
                    .flatten()
                    .all(|&id| (id as usize) < preview.vertices.len());
                if !indices_valid {
                    notices.push(preview_dropped_notice("三角形の頂点番号が範囲外です"));
                } else if !body.native_is_closed() {
                    notices.push(preview_dropped_notice(
                        "回復した表示メッシュには閉じた B-rep が必要です",
                    ));
                } else {
                    match body.restore_recovered_preview(
                        Mesh {
                            vertices: preview.vertices,
                            triangles: preview.triangles,
                        },
                        cancel,
                    ) {
                        Ok(()) => {}
                        Err(error) if error == kb::STOPPED => return Err(error),
                        Err(error) => notices.push(preview_dropped_notice(&error)),
                    }
                }
            }
            Value::Brep(Arc::new(body))
        }
        ItemJson::Cage { cage } => {
            let creases = cage.creases.into_iter().map(|[a, b]| (a, b)).collect();
            let semi = cage
                .semi_sharp
                .into_iter()
                .map(|s| ((s.edge[0], s.edge[1]), s.weight))
                .collect();
            Value::Cage(Arc::new(Cage::from_stored(
                cage.vertices,
                cage.faces,
                creases,
                semi,
                cancel,
            )?))
        }
    })
}

fn decode_curve(c: CurveJson) -> Result<Curve, String> {
    let geometry = match c.nurbs {
        None => None,
        Some(n) => {
            let nurbs = NurbsCurve::new(n.degree, n.points, n.weights, n.knots)?;
            Some(CurveGeometry::nurbs_on_interval(nurbs, n.interval)?)
        }
    };
    Ok(Curve {
        points: c.points,
        closed: c.closed,
        geometry,
    })
}

fn size_error(bytes: usize) -> String {
    format!(
        "固定できる大きさは 1 MB までです（この値は約 {:.1} MB 以上）。分割数を減らすか、小さい部分を選んでください。",
        bytes as f64 / 1_048_576.0
    )
}

/// Encodes a tree as the stored JSON. Returns the JSON and its serialized size in bytes.
pub(crate) fn encode_data(tree: &Tree) -> Result<(serde_json::Value, usize), String> {
    // Refuse invalid snapshots before encoding or cutting the node's wires.
    crate::data_tree::validate_topology(tree)?;
    let mut branches = Vec::with_capacity(tree.branches.len());
    for (path, items) in &tree.branches {
        let items = items
            .iter()
            .map(encode_item)
            .collect::<Result<Vec<_>, _>>()?;
        branches.push(BranchJson {
            path: path.clone(),
            items,
        });
    }
    let mut limited = LimitedJson::default();
    if serde_json::to_writer(&mut limited, &TreeJson { branches }).is_err() {
        if limited.attempted > MAX_BAKED_BYTES {
            return Err(size_error(limited.attempted));
        }
        return Err("値を固定用の形式に変換できませんでした。".into());
    }
    let data = serde_json::from_slice(&limited.bytes)
        .map_err(|_| "値を固定用の形式に変換できませんでした。".to_string())?;
    Ok((data, limited.bytes.len()))
}

fn stored_bytes(data: &serde_json::Value) -> usize {
    serde_json::to_string(data).map_or(usize::MAX, |s| s.len())
}

/// Decodes a stored value into a tree. The result goes through the same checks as a
/// computed output, so a damaged file gives an error instead of bad geometry.
pub(crate) fn decode_tree(
    data: &serde_json::Value,
    cancel: &dyn Fn() -> bool,
) -> Result<Tree, String> {
    decode_tree_noticing(data, cancel, &mut Vec::new())
}

/// [`decode_tree`] that also collects non-fatal display notices (for example a
/// recovered preview that had to be dropped). The geometry is always kept.
pub(crate) fn decode_tree_noticing(
    data: &serde_json::Value,
    cancel: &dyn Fn() -> bool,
    notices: &mut Vec<String>,
) -> Result<Tree, String> {
    let json = <TreeJson<ItemJson> as Deserialize>::deserialize(data)
        .map_err(|_| "固定された値を読み込めません。ファイルが壊れている可能性があります。")?;
    // Validate topology before any exact geometry is reconstructed. A compact
    // surface/STEP payload can expand substantially during decoding, so the
    // serialized byte limit alone is not a bound on retained geometry.
    if json.branches.len() > MAX_ITEMS {
        return Err("データツリーが大きすぎます。".into());
    }
    let limit_error =
        || "生成データが上限を超えました。分割数や配列の個数を減らしてください。".to_string();
    let mut weight = 0usize;
    let mut count = 0usize;
    {
        let mut paths = BTreeSet::new();
        for branch in &json.branches {
            if branch.path.len() > MAX_PATH_LEN {
                return Err("固定された値の枝が深すぎます。".into());
            }
            if !paths.insert(branch.path.as_slice()) {
                return Err("固定された値の枝が重複しています。".into());
            }
            count = count.saturating_add(branch.items.len());
            weight = weight.saturating_add(branch.path.len()).saturating_add(1);
            if count > MAX_ITEMS || weight > MAX_TOTAL_WEIGHT / 2 {
                return Err(limit_error());
            }
        }
    }
    let mut branches = BTreeMap::new();
    for branch in json.branches {
        let mut items = Vec::with_capacity(branch.items.len());
        for item in branch.items {
            let value = decode_item(item, cancel, notices)?;
            weight = weight.saturating_add(value.weight());
            if weight > MAX_TOTAL_WEIGHT / 2 {
                return Err(limit_error());
            }
            items.push(value);
        }
        branches.insert(branch.path, items);
    }
    crate::engine::checked_tree(Tree { branches }, cancel)
}

fn has_recovered_preview(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(object) => {
            object.contains_key("recovered_preview") || object.values().any(has_recovered_preview)
        }
        serde_json::Value::Array(items) => items.iter().any(has_recovered_preview),
        _ => false,
    }
}

/// Drop stored previews that the reader would refuse before the document is
/// validated, so a damaged display-only cache cannot prevent a project from
/// opening. Every item keeps its exact stored geometry; only the failed
/// `recovered_preview` field is removed. Reasons are appended to `notices`.
pub(crate) fn repair_data(
    data: &mut serde_json::Value,
    cancel: &dyn Fn() -> bool,
    notices: &mut Vec<String>,
) -> Result<(), String> {
    if !has_recovered_preview(data) {
        return Ok(());
    }
    let Some(branches) = data.get_mut("branches").and_then(|b| b.as_array_mut()) else {
        return Ok(());
    };
    for branch in branches {
        let Some(items) = branch.get_mut("items").and_then(|i| i.as_array_mut()) else {
            continue;
        };
        for item in items {
            if item.get("recovered_preview").is_none() {
                continue;
            }
            // Decode this item alone so a failed preview is attributed to it.
            // A structurally broken preview is display-only too: drop just that
            // field and retry. Any other damage is still a hard error.
            let decoded: ItemJson = match serde_json::from_value(item.clone()) {
                Ok(decoded) => decoded,
                Err(_) => {
                    let mut without_preview = item.clone();
                    if let Some(object) = without_preview.as_object_mut() {
                        object.remove("recovered_preview");
                    }
                    if serde_json::from_value::<ItemJson>(without_preview.clone()).is_err() {
                        return Err(
                            "固定された値を読み込めません。ファイルが壊れている可能性があります。"
                                .into(),
                        );
                    }
                    *item = without_preview;
                    notices.push(preview_dropped_notice(
                        "表示用プレビューの形式が壊れています",
                    ));
                    continue;
                }
            };
            let mut item_notices = Vec::new();
            decode_item(decoded, cancel, &mut item_notices)?;
            if item_notices.is_empty() {
                continue;
            }
            if let Some(object) = item.as_object_mut() {
                object.remove("recovered_preview");
            }
            notices.extend(item_notices);
        }
    }
    Ok(())
}

fn label_notices(notices: &mut [String], from: usize, label: &str) {
    for notice in &mut notices[from..] {
        *notice = format!("{label}: {notice}");
    }
}

/// Repair the display-only caches of every fixed value in a graph before load
/// validation. Cluster definitions are stored flat, so one level covers them.
pub(crate) fn repair_recovered_previews(
    graph: &mut Graph,
    cancel: &dyn Fn() -> bool,
    notices: &mut Vec<String>,
) -> Result<(), String> {
    for node in &mut graph.nodes {
        let Some(baked) = node.baked.as_mut() else {
            continue;
        };
        let before = notices.len();
        repair_data(Arc::make_mut(&mut baked.data), cancel, notices)?;
        let label = format!("ノード「{}」", node.name);
        label_notices(notices, before, &label);
    }
    for definition in &mut graph.clusters {
        for node in &mut definition.graph.nodes {
            let Some(baked) = node.baked.as_mut() else {
                continue;
            };
            let before = notices.len();
            repair_data(Arc::make_mut(&mut baked.data), cancel, notices)?;
            let label = format!("部品「{}」のノード「{}」", definition.name, node.name);
            label_notices(notices, before, &label);
        }
    }
    Ok(())
}

impl Graph {
    /// 「値として固定」: stores `tree` (the node's current output) in the node and cuts its
    /// input wires. Atomic: on error the graph is unchanged.
    pub fn bake_node(&mut self, id: NodeId, tree: &Tree) -> Result<(), String> {
        let node = self.node(id).ok_or("固定するノードが見つかりません。")?;
        if node.baked.is_some() {
            return Err("このノードはすでに固定されています。".into());
        }
        let (data, bytes) = encode_data(tree)?;
        let used: usize = self
            .nodes
            .iter()
            .filter_map(|n| n.baked.as_ref())
            .map(|b| stored_bytes(&b.data))
            .sum();
        if used.saturating_add(bytes) > MAX_BAKED_TOTAL_BYTES {
            return Err(format!(
                "固定した値の合計が上限 {} MB を超えます。固定を解除してから試してください。",
                MAX_BAKED_TOTAL_BYTES / 1_048_576
            ));
        }
        let node = self
            .node_mut(id)
            .ok_or("固定するノードが見つかりません。")?;
        let inputs = std::mem::take(&mut node.inputs);
        node.baked = Some(Baked {
            inputs,
            data: data.into(),
        });
        Ok(())
    }

    /// 「固定を解除」: restores the wires cut at fixing time. Refused, and left fixed, if a
    /// restored wire would make a cycle or no longer match the node's ports.
    pub fn unbake_node(&mut self, id: NodeId) -> Result<(), String> {
        let live: BTreeSet<NodeId> = self.nodes.iter().map(|n| n.id).collect();
        let node = self
            .node_mut(id)
            .ok_or("固定を解除するノードが見つかりません。")?;
        let baked = node
            .baked
            .take()
            .ok_or("このノードは固定されていません。")?;
        // Wires to nodes that were deleted while fixed are dropped.
        let wires: BTreeMap<String, NodeId> = baked
            .inputs
            .iter()
            .filter(|(_, source)| **source != id && live.contains(source))
            .map(|(key, source)| (key.clone(), *source))
            .collect();
        node.inputs = wires;
        if let Err(error) = self.topological_order() {
            if let Some(node) = self.node_mut(id) {
                node.inputs.clear();
                node.baked = Some(baked);
            }
            return Err(format!(
                "固定を解除すると接続が壊れるため、解除できません。（{error}）"
            ));
        }
        Ok(())
    }
}

/// Checks fixed values on load: source nodes must exist, keys must be inputs of the node,
/// every stored value must decode, and the total must stay within the limit.
pub(crate) fn validate(graph: &Graph, cancel: &dyn Fn() -> bool) -> Result<(), String> {
    for node in &graph.nodes {
        let Some(baked) = &node.baked else {
            continue;
        };
        let specs = node.kind.spec().inputs;
        for (key, source) in &baked.inputs {
            if graph.node(*source).is_none() {
                return Err("固定ノードが存在しないノードを参照しています。".into());
            }
            if !specs.iter().any(|s| s.key == key) {
                return Err("固定ノードに不明な入力があります。".into());
            }
        }
    }
    validate_payloads(graph, cancel)
}

/// Validate stored values separately from their restoration links. A cluster
/// created from a selection can retain frozen links to nodes outside that
/// selection in older v1 projects; those links are not resolved here.
pub(crate) fn validate_payloads(graph: &Graph, cancel: &dyn Fn() -> bool) -> Result<(), String> {
    let mut total = 0usize;
    for baked in graph.nodes.iter().filter_map(|node| node.baked.as_ref()) {
        let bytes = stored_bytes(&baked.data);
        if bytes > MAX_BAKED_BYTES {
            return Err(size_error(bytes));
        }
        total = total.saturating_add(bytes);
        if total > MAX_BAKED_TOTAL_BYTES {
            return Err("固定した値の合計が上限を超えています。".into());
        }
    }
    for baked in graph.nodes.iter().filter_map(|node| node.baked.as_ref()) {
        if cancel() {
            return Err("計算を停止しました。".into());
        }
        decode_tree(&baked.data, cancel)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baked_surface_decode_can_stop_during_fresh_tessellation() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let sphere = Arc::new(SurfaceValue::new(Surface::sphere(2.).unwrap(), &|| false).unwrap());
        let tree = Tree::single(Value::Surface(sphere));
        let (data, _) = encode_data(&tree).unwrap();
        assert_eq!(decode_tree(&data, &|| false).unwrap(), tree);
        let calls = AtomicUsize::new(0);
        let err = decode_tree(&data, &|| calls.fetch_add(1, Ordering::Relaxed) >= 5).unwrap_err();
        assert!(err.contains("停止"), "{err}");
        assert_eq!(calls.load(Ordering::Relaxed), 6);
        assert_eq!(decode_tree(&data, &|| false).unwrap(), tree);
    }

    // The original owned decoder is a schema oracle for the new borrowed
    // encoder: no extra fields, renamed tags or omitted shape data.
    fn assert_legacy_item(encoded: &ItemRef<'_>) {
        let json = serde_json::to_value(encoded).unwrap();
        let owned: ItemJson = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(owned).unwrap(), json);
    }

    #[test]
    fn bake_encoder_borrows_shape_arrays() {
        let mesh = Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2]],
        });
        let value = Value::Mesh(mesh.clone());
        let encoded = encode_item(&value).unwrap();
        let ItemRef::Mesh {
            vertices,
            triangles,
        } = &encoded
        else {
            panic!("expected mesh");
        };
        assert!(std::ptr::eq(*vertices, mesh.vertices.as_slice()));
        assert!(std::ptr::eq(*triangles, mesh.triangles.as_slice()));
        assert_legacy_item(&encoded);

        let geometry = CurveGeometry::circle([0., 0., 0.], [0., 0., 1.], 3.).unwrap();
        let curve = Arc::new(kb::curve_value(geometry, &|| false).unwrap());
        let value = Value::Curve(curve.clone());
        let encoded = encode_item(&value).unwrap();
        let ItemRef::Curve { curve: payload } = &encoded else {
            panic!("expected curve");
        };
        assert!(std::ptr::eq(payload.points, curve.points.as_slice()));
        let nurbs = curve.geometry.as_ref().unwrap().as_nurbs().unwrap();
        assert!(std::ptr::eq(
            payload.nurbs.as_ref().unwrap().knots,
            nurbs.knots()
        ));
        assert_legacy_item(&encoded);

        let cage = Arc::new(Cage::box_cage(2., 3., 4., &|| false).unwrap());
        let value = Value::Cage(cage.clone());
        let encoded = encode_item(&value).unwrap();
        let ItemRef::Cage { cage: payload } = &encoded else {
            panic!("expected cage");
        };
        assert!(std::ptr::eq(payload.vertices, cage.vertices()));
        assert!(std::ptr::eq(payload.faces, cage.faces()));
        assert_legacy_item(&encoded);
    }

    #[test]
    fn bake_preserves_equal_items_and_distinct_nodes_without_double_fixing() {
        use crate::model::NodeKind;

        let mesh = Value::Mesh(Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2]],
        }));
        let tree = Tree {
            branches: BTreeMap::from([
                (vec![2, 4], vec![mesh.clone(), mesh.clone()]),
                (vec![3], Vec::new()),
                (vec![8, 9], vec![mesh]),
            ]),
        };
        let mut graph = Graph::default();
        let first = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
        let second = graph.add(NodeKind::Reroute, [1., 0.]).unwrap();

        graph.bake_node(first, &tree).unwrap();
        let snapshot = graph.clone();
        assert!(graph.bake_node(first, &tree).is_err());
        assert_eq!(graph, snapshot);

        // Equal geometry in different nodes is not a duplicate operation.
        graph.bake_node(second, &tree).unwrap();
        assert_eq!(graph.nodes.len(), 2);
        for id in [first, second] {
            let baked = graph.node(id).unwrap().baked.as_ref().unwrap();
            assert_eq!(decode_tree(&baked.data, &|| false).unwrap(), tree);
            assert_eq!(
                baked.data["branches"][0]["items"].as_array().unwrap().len(),
                2
            );
        }

        // Explicit unfix and re-fix is still allowed.
        graph.unbake_node(first).unwrap();
        graph.bake_node(first, &tree).unwrap();
        let baked = graph.node(first).unwrap().baked.as_ref().unwrap();
        assert_eq!(decode_tree(&baked.data, &|| false).unwrap(), tree);
    }

    #[test]
    fn invalid_fixed_tree_topology_is_rejected_before_reconstruction() {
        let bad_item = serde_json::json!({"type": "brep", "step": "not STEP"});
        let duplicate = serde_json::json!({
            "branches": [
                {"path": [0], "items": [bad_item.clone()]},
                {"path": [0], "items": []}
            ]
        });
        assert!(
            decode_tree(&duplicate, &|| false)
                .unwrap_err()
                .contains("重複")
        );

        let too_many = serde_json::json!({
            "branches": [
                {"path": [0], "items": [bad_item]},
                {"path": [1], "items": vec![serde_json::json!({"type": "number", "value": 1}); MAX_ITEMS]}
            ]
        });
        assert!(stored_bytes(&too_many) <= MAX_BAKED_BYTES);
        assert!(
            decode_tree(&too_many, &|| false)
                .unwrap_err()
                .contains("上限")
        );
    }

    #[test]
    fn compact_surfaces_stop_at_existing_decoded_weight_limit() {
        let sphere = Arc::new(SurfaceValue::new(Surface::sphere(2.).unwrap(), &|| false).unwrap());
        let count = (MAX_TOTAL_WEIGHT / 2 - 2) / sphere.weight() + 1;
        let tree = Tree::single(Value::Surface(sphere));
        let (mut data, _) = encode_data(&tree).unwrap();
        let item = data["branches"][0]["items"][0].clone();
        let mut items = vec![item; count];
        // A malformed final item must never reach the STEP reader after the
        // earlier surfaces have already exceeded the decoded weight limit.
        items.push(serde_json::json!({"type": "brep", "step": "not STEP"}));
        assert!(items.len() <= MAX_ITEMS);
        data["branches"][0]["items"] = serde_json::Value::Array(items);
        assert!(stored_bytes(&data) <= MAX_BAKED_BYTES);
        assert!(decode_tree(&data, &|| false).unwrap_err().contains("上限"));
    }

    #[test]
    fn exact_brep_keeps_the_legacy_schema_and_drops_a_bad_recovered_preview() {
        let tree = Tree::single(Value::Brep(Arc::new(
            kb::box_solid(2., 3., 4., &|| false).unwrap(),
        )));
        let encoded = encode_item(&tree.branches[&vec![0]][0]).unwrap();
        assert_legacy_item(&encoded);
        let (data, _) = encode_data(&tree).unwrap();
        let item = &data["branches"][0]["items"][0];
        assert_eq!(item["type"], "brep");
        assert!(item.get("recovered_preview").is_none());

        let decoded = decode_tree(&data, &|| false).unwrap();
        let mut items = decoded.branches.values().flatten();
        let Some(Value::Brep(body)) = items.next() else {
            panic!("expected brep");
        };
        assert!(items.next().is_none());
        assert!(body.is_closed() && body.native_is_closed());
        assert!(!body.uses_recovered_preview());
        assert!((body.volume().unwrap() - 24.).abs() < 1e-6);

        // A damaged preview is display-only: drop it, keep the exact body and
        // report a non-fatal notice instead of failing the whole load.
        let mut bad = data.clone();
        bad["branches"][0]["items"][0]["recovered_preview"] = serde_json::json!({
            "vertices": [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            "triangles": [[0, 1, 2]]
        });
        let mut notices = Vec::new();
        let decoded = decode_tree_noticing(&bad, &|| false, &mut notices).unwrap();
        let mut items = decoded.branches.values().flatten();
        let Some(Value::Brep(body)) = items.next() else {
            panic!("expected brep");
        };
        assert!(items.next().is_none());
        assert!(body.is_closed() && body.native_is_closed());
        assert!(!body.uses_recovered_preview());
        assert!((body.volume().unwrap() - 24.).abs() < 1e-6);
        assert_eq!(body.face_count(), 6);
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("表示用プレビュー"), "{notices:?}");
        assert!(notices[0].contains("形状データは保持"), "{notices:?}");

        // Out-of-range triangle indices are dropped before the reader indexes
        // the vertex list, so a corrupt preview cannot panic the load.
        let mut out_of_range = data.clone();
        out_of_range["branches"][0]["items"][0]["recovered_preview"] = serde_json::json!({
            "vertices": [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            "triangles": [[0, 1, 3]]
        });
        let mut notices = Vec::new();
        let decoded = decode_tree_noticing(&out_of_range, &|| false, &mut notices).unwrap();
        let mut items = decoded.branches.values().flatten();
        let Some(Value::Brep(body)) = items.next() else {
            panic!("expected brep");
        };
        assert!(items.next().is_none());
        assert!(!body.uses_recovered_preview());
        assert_eq!(notices.len(), 1, "{notices:?}");
    }

    // The recovered Boolean fallback fixture used by the persistence tests.
    fn fallback_body() -> Arc<kb::BrepValue> {
        let stop = || false;
        let sphere = kb::sphere([0., 0., 0.], 5., &stop).unwrap();
        let cylinder = kb::cylinder([0., 0., 0.], [0., 0., 1.], 4.875, 20., &stop).unwrap();
        let cylinder = kb::translate(&cylinder, [0., 0., -10.], &stop).unwrap();
        let body = kb::boolean(&sphere, &cylinder, kb::Bool::Difference, &stop).unwrap();
        assert!(body.is_closed() && body.native_is_closed());
        assert!(body.uses_recovered_preview());
        Arc::new(body)
    }

    #[test]
    fn recovered_preview_writer_uses_the_same_limits_as_the_reader() {
        let body = fallback_body();
        let preview = body.preview().as_ref();
        assert!(preview.vertices.len() <= crate::model::MAX_VERTICES);
        assert!(preview.triangles.len() <= crate::model::MAX_TRIANGLES);
        assert_eq!(preview_storage_error(&body, preview), Ok(()));

        // A preview accepted by the writer round-trips unchanged.
        let tree = Tree::single(Value::Brep(body.clone()));
        let (data, _) = encode_data(&tree).unwrap();
        assert!(
            data["branches"][0]["items"][0]["recovered_preview"].is_object(),
            "the checked fallback preview must be stored"
        );
        assert_eq!(decode_tree(&data, &|| false).unwrap(), tree);

        // Exactly at the reader's triangle limit is allowed; one over is not.
        // The mesh needs a vertex for index 0 to stay in range, otherwise the
        // index check (not the count check) would reject the boundary mesh.
        let at_limit = Mesh {
            vertices: vec![[0., 0., 0.]],
            triangles: vec![[0, 0, 0]; crate::model::MAX_TRIANGLES],
        };
        assert!(preview_within_limits(&at_limit));
        let mut over_limit = at_limit;
        over_limit.triangles.push([0, 0, 0]);
        assert!(!preview_within_limits(&over_limit));
        // The kernel generator limit is larger than the reader's limit, so a
        // preview generated at that size must be skipped by the writer. Check it
        // at compile time: clippy rejects `assert!` on constants, and this keeps
        // the boundary case meaningful if either limit changes.
        const {
            assert!(kb::limits::MAX_TRIANGLES > crate::model::MAX_TRIANGLES);
        }
        let generated_max = Mesh {
            vertices: vec![[0., 0., 0.]],
            triangles: vec![[0, 0, 0]; kb::limits::MAX_TRIANGLES],
        };
        assert!(!preview_within_limits(&generated_max));

        // Coordinates use the reader's range, inclusive at the boundary.
        let at_range = Mesh {
            vertices: vec![[kb::limits::MAX_COORDINATE, 0., 0.]],
            triangles: Vec::new(),
        };
        assert!(preview_within_limits(&at_range));
        let mut over_range = at_range;
        over_range.vertices[0][0] = kb::limits::MAX_COORDINATE * 2.0;
        assert!(!preview_within_limits(&over_range));

        // A preview the reader would refuse is skipped, not stored; the exact
        // STEP body and the in-memory fallback are untouched.
        let mut far = (*preview).clone();
        far.vertices[0][0] = kb::limits::MAX_COORDINATE * 2.0;
        assert!(preview_storage_error(&body, &far).is_err());
        let encoded = encode_brep(&body, Some(&far)).unwrap();
        let json = serde_json::to_value(&encoded).unwrap();
        assert_eq!(json["type"], "brep");
        assert!(json.get("recovered_preview").is_none());
        assert!(body.uses_recovered_preview());

        // Save then restore: the skipped preview still round-trips the exact body.
        let stored = serde_json::json!({
            "branches": [{"path": [0], "items": [json]}]
        });
        let restored = decode_tree(&stored, &|| false).unwrap();
        let mut items = restored.branches.values().flatten();
        let Some(Value::Brep(restored)) = items.next() else {
            panic!("expected brep");
        };
        assert!(items.next().is_none());
        assert!(restored.is_closed() && restored.native_is_closed());
        assert!(!restored.uses_recovered_preview());
        // STEP re-import may split periodic faces differently, so compare the
        // solid with the exchange contract's relative tolerance instead of the
        // original face count or an absolute 1e-6 mm³ bound.
        assert!(restored.face_count() > 0);
        let expected = body.volume().unwrap();
        let actual = restored.volume().unwrap();
        assert!(
            (actual - expected).abs() <= expected.abs() * 1e-3,
            "restored volume {actual} vs {expected}"
        );
    }

    #[test]
    fn repair_drops_a_bad_preview_but_keeps_the_exact_body() {
        let body = fallback_body();
        let tree = Tree::single(Value::Brep(body.clone()));
        let (mut data, _) = encode_data(&tree).unwrap();
        let stored_step = data["branches"][0]["items"][0]["step"].clone();
        data["branches"][0]["items"][0]["recovered_preview"]["triangles"]
            .as_array_mut()
            .unwrap()
            .pop();

        let mut notices = Vec::new();
        repair_data(&mut data, &|| false, &mut notices).unwrap();
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("表示用プレビュー"), "{notices:?}");
        assert!(
            data["branches"][0]["items"][0]
                .get("recovered_preview")
                .is_none()
        );
        // The exact stored STEP text is preserved instead of re-exporting.
        assert_eq!(data["branches"][0]["items"][0]["step"], stored_step);

        let decoded = decode_tree(&data, &|| false).unwrap();
        let mut items = decoded.branches.values().flatten();
        let Some(Value::Brep(restored)) = items.next() else {
            panic!("expected brep");
        };
        assert!(items.next().is_none());
        assert!(restored.is_closed() && restored.native_is_closed());
        assert!(!restored.uses_recovered_preview());
        // See the exchange contract above: STEP re-import may split periodic
        // faces differently while preserving the solid within exchange tolerance.
        assert!(restored.face_count() > 0);
        let expected = body.volume().unwrap();
        let actual = restored.volume().unwrap();
        assert!(
            (actual - expected).abs() <= expected.abs() * 1e-3,
            "restored volume {actual} vs {expected}"
        );

        // A structurally broken preview is also display-only and is dropped.
        let (mut broken, _) = encode_data(&Tree::single(Value::Brep(body.clone()))).unwrap();
        broken["branches"][0]["items"][0]["recovered_preview"] = serde_json::json!("bad");
        let mut notices = Vec::new();
        repair_data(&mut broken, &|| false, &mut notices).unwrap();
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("表示用プレビュー"), "{notices:?}");
        assert!(
            broken["branches"][0]["items"][0]
                .get("recovered_preview")
                .is_none()
        );
        let decoded = decode_tree(&broken, &|| false).unwrap();
        let mut items = decoded.branches.values().flatten();
        let Some(Value::Brep(restored)) = items.next() else {
            panic!("expected brep");
        };
        assert!(!restored.uses_recovered_preview());
        assert!(restored.native_is_closed());
    }

    #[test]
    fn writer_never_stores_past_the_fixed_value_limit() {
        let mut writer = LimitedJson::default();
        writer.write_all(&vec![b'0'; MAX_BAKED_BYTES]).unwrap();
        assert!(writer.write_all(b"1").is_err());
        assert_eq!(writer.bytes.len(), MAX_BAKED_BYTES);
        assert_eq!(writer.attempted, MAX_BAKED_BYTES + 1);
    }

    #[test]
    fn repeated_mesh_values_are_bounded_and_small_mixed_tree_round_trips() {
        let mesh = Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2]],
        });
        let values = vec![
            Value::Mesh(mesh.clone()),
            Value::Number(1.25),
            Value::Point([2., 3., 4.]),
        ];
        let input = Tree {
            branches: BTreeMap::from([(vec![2, 3], values)]),
        };
        let (data, bytes) = encode_data(&input).unwrap();
        assert_eq!(stored_bytes(&data), bytes);
        assert_eq!(decode_tree(&data, &|| false).unwrap(), input);

        let large = Arc::new(Mesh {
            vertices: vec![[0.125, 0.25, 0.5]; 10_000],
            triangles: Vec::new(),
        });
        let input = Tree {
            branches: BTreeMap::from([(vec![0], vec![Value::Mesh(large); 10])]),
        };
        assert!(encode_data(&input).unwrap_err().contains("1 MB"));
    }
}
