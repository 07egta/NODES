//! 「値として固定」（Bake / Internalise 相当、Issue #76）。
//!
//! 固定したノードは、その時点の出力を作品の中に JSON で保持し、上流との接続を切り離す。
//! 切り離した接続は `Baked::inputs` に残し、「固定を解除」で戻す。固定中は再計算せず、
//! 保持した値を返す（評価側は `decode_tree` を通す。結果はキャッシュされる）。
//!
//! 保存形式は `.morph` のノードの任意フィールド `baked`（末尾追加・既定では書かない）。
//! 対応する値は数値・点・メッシュ・パス・Null。曲線・曲面・ソリッド・SubD・Gコードは、厳密な形状を
//! 戻せないため固定を拒否する。
use crate::model::{Baked, Graph, Mesh, NodeId, Tree, Value};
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
}

// Keep the same JSON tags as ItemJson, without copying shared mesh arrays.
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
        other => Err(format!(
            "「{}」は値として固定できません。固定できるのは数値・点・メッシュ・パス・Nullです。",
            other.kind().label()
        )),
    }
}

fn size_error(bytes: usize) -> String {
    format!(
        "固定できる大きさは 1 MB までです（この値は約 {:.1} MB 以上）。分割数を減らすか、小さい部分を選んでください。",
        bytes as f64 / 1_048_576.0
    )
}

/// Encodes a tree as the stored JSON. Returns the JSON and its serialized size in bytes.
fn encode_data(tree: &Tree) -> Result<(serde_json::Value, usize), String> {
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
    let json = <TreeJson<ItemJson> as Deserialize>::deserialize(data)
        .map_err(|_| "固定された値を読み込めません。ファイルが壊れている可能性があります。")?;
    let mut branches = BTreeMap::new();
    for branch in json.branches {
        if branch.path.len() > MAX_PATH_LEN {
            return Err("固定された値の枝が深すぎます。".into());
        }
        let items = branch
            .items
            .into_iter()
            .map(|item| -> Result<Value, String> {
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
                })
            })
            .collect::<Result<Vec<Value>, String>>()?;
        if branches.insert(branch.path, items).is_some() {
            return Err("固定された値の枝が重複しています。".into());
        }
    }
    crate::engine::checked_tree(Tree { branches }, cancel)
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
        node.baked = Some(Baked { inputs, data });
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
pub(crate) fn validate(graph: &Graph) -> Result<(), String> {
    let mut total = 0usize;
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
        let bytes = stored_bytes(&baked.data);
        if bytes > MAX_BAKED_BYTES {
            return Err(size_error(bytes));
        }
        total = total.saturating_add(bytes);
        decode_tree(&baked.data, &|| false)?;
    }
    if total > MAX_BAKED_TOTAL_BYTES {
        return Err("固定した値の合計が上限を超えています。".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
