//! Offline, detached three-way merge for the native project representation.
//! No evaluation, history mutation or file writes during review.

use crate::persistence::{self, Project};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

const MAX_CHANGES: usize = 32_768;
const MAX_PATH: usize = 1_024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revisions {
    pub base: String,
    pub ours: String,
    pub theirs: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Ours,
    Theirs,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub path: String,
    pub take: Side,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resolutions {
    pub revisions: Revisions,
    pub decisions: Vec<Decision>,
}

#[derive(Debug, Serialize)]
pub struct Change {
    pub path: String,
    pub side: Side,
    pub operation: &'static str,
    // Only numeric parameters and connection IDs are reported, never script
    // bodies, geometry, free text or arbitrary user attributes.
    pub before: Option<Value>,
    pub after: Option<Value>,
}

#[derive(Debug, Serialize)]
pub struct Conflict {
    pub path: String,
    pub reason: &'static str,
    pub base_present: bool,
    pub ours_present: bool,
    pub theirs_present: bool,
    pub resolved: Option<Side>,
    pub requires_source_edit: bool,
}

#[derive(Debug, Serialize)]
pub struct Review {
    pub version: u32,
    pub revisions: Revisions,
    pub changes: Vec<Change>,
    pub conflicts: Vec<Conflict>,
    pub validation_error: Option<String>,
    pub applicable: bool,
    pub evaluation_performed: bool,
}

/// Private candidate and exact baseline bytes. A review cannot be applied
/// after its local document has changed, even if its short revision tag matches.
pub struct Prepared {
    pub review: Review,
    expected_ours: Vec<u8>,
    candidate: Option<Project>,
}

impl Prepared {
    pub fn candidate(&self) -> Option<&Project> {
        self.candidate.as_ref()
    }

    pub fn apply_to(self, current: &mut Project) -> Result<(), String> {
        if persistence::encode_normal_copy(current)? != self.expected_ours {
            return Err("レビュー後に作品が変更されました。再レビューしてください。".into());
        }
        let candidate = self
            .candidate
            .ok_or("未解決の競合または検証エラーがあります。")?;
        *current = candidate;
        Ok(())
    }
}

// A portable revision label, not a signature or authentication token.
// In-memory application additionally compares the complete canonical bytes.
fn revision(bytes: &[u8]) -> String {
    let mut hash = 0xcbf29ce484222325_u64;
    for &byte in bytes {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    format!("v1-{}-{hash:016x}", bytes.len())
}

// serde_json's floating point equality alone folds signed zero. Preserve
// numerical bits, including in baked snapshots and nested definitions.
fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) if x.is_f64() || y.is_f64() => {
            x.is_f64() && y.is_f64() && x.as_f64().map(f64::to_bits) == y.as_f64().map(f64::to_bits)
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| equal(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(key, value)| y.get(key).is_some_and(|v| equal(value, v)))
        }
        _ => a == b,
    }
}

fn same(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => equal(a, b),
        (None, None) => true,
        _ => false,
    }
}

fn path(parent: &str, key: &str) -> String {
    format!("{parent}/{}", key.replace('~', "~0").replace('/', "~1"))
}

#[derive(Clone, Copy)]
enum Scope {
    Project,
    Graph,
    Node,
    Map,
    Scene,
}

struct Merge<'a> {
    choices: BTreeMap<&'a str, Side>,
    used: BTreeSet<String>,
    changes: Vec<Change>,
    conflicts: Vec<Conflict>,
    cancel: &'a dyn Fn() -> bool,
}

impl Merge<'_> {
    fn check(&self, path: &str) -> Result<(), String> {
        if (self.cancel)() {
            return Err("共同設計レビューを取り消しました。".into());
        }
        if path.len() > MAX_PATH || self.changes.len() >= MAX_CHANGES {
            return Err("変更セットが上限を超えています。".into());
        }
        Ok(())
    }

    fn record(
        &mut self,
        path: &str,
        base: Option<&Value>,
        value: Option<&Value>,
        side: Side,
    ) -> Result<(), String> {
        self.check(path)?;
        if same(base, value) {
            return Ok(());
        }
        let visible = |value: Option<&Value>| {
            if path.starts_with("/graph/nodes/")
                && (path.contains("/params/") || path.contains("/inputs/"))
            {
                value.filter(|v| v.is_number()).cloned()
            } else {
                None
            }
        };
        self.changes.push(Change {
            path: path.into(),
            side,
            operation: match (base, value) {
                (None, Some(_)) => "add",
                (Some(_), None) => "remove",
                _ => "change",
            },
            before: visible(base),
            after: visible(value),
        });
        Ok(())
    }

    fn conflict(
        &mut self,
        path: &str,
        base: Option<&Value>,
        ours: Option<&Value>,
        theirs: Option<&Value>,
        reason: &'static str,
    ) -> Option<Side> {
        // Selecting one colliding identity could silently retarget the other
        // branch's dependent wires. Repair the source IDs, then review again.
        let requires_source_edit = reason == "id_collision";
        let resolved = if requires_source_edit {
            None
        } else {
            self.choices.get(path).copied()
        };
        if resolved.is_some() {
            self.used.insert(path.into());
        }
        self.conflicts.push(Conflict {
            path: path.into(),
            reason,
            base_present: base.is_some(),
            ours_present: ours.is_some(),
            theirs_present: theirs.is_some(),
            resolved,
            requires_source_edit,
        });
        resolved
    }

    fn leaf(
        &mut self,
        path: &str,
        base: Option<&Value>,
        ours: Option<&Value>,
        theirs: Option<&Value>,
        force_conflict: Option<&'static str>,
    ) -> Result<Option<Value>, String> {
        self.record(path, base, ours, Side::Ours)?;
        self.record(path, base, theirs, Side::Theirs)?;
        let result = if force_conflict.is_none() && same(ours, theirs) {
            ours
        } else if force_conflict.is_none() && same(base, ours) {
            theirs
        } else if force_conflict.is_none() && same(base, theirs) {
            ours
        } else {
            let reason = force_conflict.unwrap_or(if ours.is_none() || theirs.is_none() {
                "delete_vs_update"
            } else {
                "concurrent_edit"
            });
            // An unresolved placeholder is used only to collect more review
            // rows. No candidate is returned while any conflict is unresolved.
            match self.conflict(path, base, ours, theirs, reason) {
                Some(Side::Theirs) => theirs,
                _ => ours,
            }
        };
        Ok(result.cloned())
    }

    fn high_water(
        &mut self,
        path: &str,
        base: Option<&Value>,
        ours: Option<&Value>,
        theirs: Option<&Value>,
    ) -> Result<Option<Value>, String> {
        self.record(path, base, ours, Side::Ours)?;
        self.record(path, base, theirs, Side::Theirs)?;
        let maximum = [base, ours, theirs]
            .into_iter()
            .map(|v| v.and_then(Value::as_u64).ok_or("無効な ID 割当情報です。"))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .max()
            .ok_or("ID 割当情報がありません。")?;
        Ok(Some(json!(maximum)))
    }

    fn object(
        &mut self,
        parent: &str,
        base: &Value,
        ours: &Value,
        theirs: &Value,
        scope: Scope,
    ) -> Result<Value, String> {
        let (Some(base), Some(ours), Some(theirs)) =
            (base.as_object(), ours.as_object(), theirs.as_object())
        else {
            return Err("共同設計のレコード構造が無効です。".into());
        };
        let keys: BTreeSet<_> = base
            .keys()
            .chain(ours.keys())
            .chain(theirs.keys())
            .collect();
        let mut result = Map::new();
        for key in keys {
            let p = path(parent, key);
            self.check(&p)?;
            let (b, o, t) = (base.get(key), ours.get(key), theirs.get(key));
            let value = match (scope, key.as_str(), b, o, t) {
                (Scope::Project, "graph", Some(b), Some(o), Some(t)) => {
                    Some(self.object(&p, b, o, t, Scope::Graph)?)
                }
                (Scope::Project, "cad_scene", _, _, _) => {
                    // On main this field does not exist. This adapter follows
                    // the serialized scene contract in #1134 when integrated.
                    let empty = json!({"next_id": 0, "objects": [], "references": []});
                    let scene = self.object(
                        &p,
                        b.unwrap_or(&empty),
                        o.unwrap_or(&empty),
                        t.unwrap_or(&empty),
                        Scope::Scene,
                    )?;
                    (!equal(&scene, &empty)).then_some(scene)
                }
                (Scope::Graph, "nodes", Some(b), Some(o), Some(t)) => {
                    Some(self.records(&p, b, o, t, true)?)
                }
                (Scope::Scene, "objects", Some(b), Some(o), Some(t)) => {
                    Some(self.records(&p, b, o, t, false)?)
                }
                (Scope::Graph | Scope::Scene, "next_id", _, _, _) => {
                    self.high_water(&p, b, o, t)?
                }
                (Scope::Node, "params" | "inputs", Some(b), Some(o), Some(t)) => {
                    Some(self.object(&p, b, o, t, Scope::Map)?)
                }
                _ => self.leaf(&p, b, o, t, None)?,
            };
            if let Some(value) = value {
                result.insert(key.clone(), value);
            }
        }
        Ok(Value::Object(result))
    }

    fn records(
        &mut self,
        parent: &str,
        base: &Value,
        ours: &Value,
        theirs: &Value,
        nodes: bool,
    ) -> Result<Value, String> {
        let b = indexed(base)?;
        let o = indexed(ours)?;
        let t = indexed(theirs)?;
        let ids: BTreeSet<_> = b.keys().chain(o.keys()).chain(t.keys()).copied().collect();
        let mut merged = BTreeMap::new();
        for id in ids {
            let p = path(parent, &id.to_string());
            self.check(&p)?;
            let (b, o, t) = (
                b.get(&id).copied(),
                o.get(&id).copied(),
                t.get(&id).copied(),
            );
            let value = match (b, o, t) {
                // Sequential allocators can assign one ID to unrelated objects.
                // Even identical concurrent additions require explicit selection.
                (None, Some(_), Some(_)) => self.leaf(&p, b, o, t, Some("id_collision"))?,
                (Some(b), Some(o), Some(t)) if nodes => {
                    let divergent = !equal(b, o) && !equal(b, t) && !equal(o, t);
                    let structural = ["kind", "cluster", "baked"].iter().any(|key| {
                        !same(b.get(*key), o.get(*key)) || !same(b.get(*key), t.get(*key))
                    });
                    if divergent && structural {
                        self.leaf(&p, Some(b), Some(o), Some(t), Some("node_structure"))?
                    } else {
                        Some(self.object(&p, b, o, t, Scope::Node)?)
                    }
                }
                // CAD records are atomic: geometry, transform, provenance,
                // metadata and revision cannot be independently spliced.
                _ => self.leaf(&p, b, o, t, None)?,
            };
            if let Some(value) = value {
                merged.insert(id, value);
            }
        }
        let bo = order(base, &merged)?;
        let oo = order(ours, &merged)?;
        let to = order(theirs, &merged)?;
        let p = path(parent, "@order");
        let (bv, ov, tv) = (json!(bo), json!(oo), json!(to));
        self.record(&p, Some(&bv), Some(&ov), Side::Ours)?;
        self.record(&p, Some(&bv), Some(&tv), Side::Theirs)?;
        // The CAD scene stores its records in ascending ID order. Graph node
        // order is presentation state, and is merged separately.
        let mut ids = if !nodes {
            merged.keys().copied().collect()
        } else if unchanged_order(&bo, &oo) {
            to
        } else if unchanged_order(&bo, &to) {
            oo
        } else if let Some(order) = combined_order(&oo, &to, &merged) {
            order
        } else {
            match self.conflict(&p, Some(&bv), Some(&ov), Some(&tv), "node_order") {
                Some(Side::Theirs) => to,
                _ => oo,
            }
        };
        let mut seen: BTreeSet<_> = ids.iter().copied().collect();
        ids.extend(merged.keys().copied().filter(|id| seen.insert(*id)));
        Ok(Value::Array(
            ids.into_iter()
                .filter_map(|id| merged.remove(&id))
                .collect(),
        ))
    }
}

fn indexed(value: &Value) -> Result<BTreeMap<u64, &Value>, String> {
    let mut result = BTreeMap::new();
    for record in value.as_array().ok_or("レコード配列が無効です。")? {
        let id = record
            .get("id")
            .and_then(Value::as_u64)
            .ok_or("ID が無効です。")?;
        if result.insert(id, record).is_some() {
            return Err("レコード ID が重複しています。".into());
        }
    }
    Ok(result)
}

fn order(value: &Value, merged: &BTreeMap<u64, Value>) -> Result<Vec<u64>, String> {
    let mut ids = Vec::new();
    for record in value.as_array().ok_or("レコード配列が無効です。")? {
        let id = record
            .get("id")
            .and_then(Value::as_u64)
            .ok_or("ID が無効です。")?;
        if merged.contains_key(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

fn unchanged_order(base: &[u64], side: &[u64]) -> bool {
    let present: BTreeSet<_> = side.iter().copied().collect();
    base.iter()
        .copied()
        .filter(|id| present.contains(id))
        .eq(side.iter().copied())
}

// Merge the two ordering constraints without allocating by raw ID. A cycle
// means the orders cannot both be honored, so it requires an explicit choice.
fn combined_order(a: &[u64], b: &[u64], records: &BTreeMap<u64, Value>) -> Option<Vec<u64>> {
    let mut incoming: BTreeMap<_, usize> = records.keys().map(|&id| (id, 0)).collect();
    let mut edges = BTreeMap::<u64, BTreeSet<u64>>::new();
    for side in [a, b] {
        for pair in side.windows(2) {
            if edges.entry(pair[0]).or_default().insert(pair[1]) {
                *incoming.get_mut(&pair[1])? += 1;
            }
        }
    }
    let mut ready: BTreeSet<_> = incoming
        .iter()
        .filter_map(|(&id, &n)| (n == 0).then_some(id))
        .collect();
    let mut result = Vec::new();
    while let Some(id) = ready.pop_first() {
        result.push(id);
        if let Some(children) = edges.get(&id) {
            for child in children {
                let n = incoming.get_mut(child)?;
                *n -= 1;
                if *n == 0 {
                    ready.insert(*child);
                }
            }
        }
    }
    (result.len() == records.len()).then_some(result)
}

/// Review detached, validated snapshots. Choices are revision-bound and must
/// refer to actual conflicts. Nothing is applied when the combined graph is
/// invalid (including cycles, dangling links and incompatible types).
pub fn prepare(
    base: &Project,
    ours: &Project,
    theirs: &Project,
    resolutions: Option<&Resolutions>,
    cancel: &dyn Fn() -> bool,
) -> Result<Prepared, String> {
    if cancel() {
        return Err("共同設計レビューを取り消しました。".into());
    }
    let base_bytes = persistence::encode_normal_copy(base)?;
    let ours_bytes = persistence::encode_normal_copy(ours)?;
    let theirs_bytes = persistence::encode_normal_copy(theirs)?;
    let revisions = Revisions {
        base: revision(&base_bytes),
        ours: revision(&ours_bytes),
        theirs: revision(&theirs_bytes),
    };
    let mut choices = BTreeMap::new();
    if let Some(resolutions) = resolutions {
        if resolutions.revisions != revisions {
            return Err("基準または編集版の revision が一致しません。".into());
        }
        if resolutions.decisions.len() > MAX_CHANGES {
            return Err("解決指定が多すぎます。".into());
        }
        for decision in &resolutions.decisions {
            if decision.path.len() > MAX_PATH
                || choices
                    .insert(decision.path.as_str(), decision.take)
                    .is_some()
            {
                return Err("解決指定のパスが長すぎるか、重複しています。".into());
            }
        }
    }
    let mut merge = Merge {
        choices,
        used: BTreeSet::new(),
        changes: Vec::new(),
        conflicts: Vec::new(),
        cancel,
    };
    let parse = |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).map_err(|e| e.to_string());
    let (b, o, t) = (
        parse(&base_bytes)?,
        parse(&ours_bytes)?,
        parse(&theirs_bytes)?,
    );
    let result = merge.object("", &b, &o, &t, Scope::Project)?;
    if merge.used.len() != merge.choices.len() {
        return Err("実際の競合に対応しない解決指定があります。".into());
    }
    if cancel() {
        return Err("共同設計レビューを取り消しました。".into());
    }
    let mut validation_error = None;
    let mut candidate = None;
    if merge
        .conflicts
        .iter()
        .all(|conflict| conflict.resolved.is_some())
    {
        let checked = serde_json::from_value::<Project>(result)
            .map_err(|e| e.to_string())
            .and_then(|project| {
                project.validate_with_cancel(cancel)?;
                persistence::encode_normal_copy(&project)?;
                Ok(project)
            });
        match checked {
            Ok(project) => candidate = Some(project),
            Err(message) => validation_error = Some(message),
        }
    }
    if cancel() {
        return Err("共同設計レビューを取り消しました。".into());
    }
    Ok(Prepared {
        review: Review {
            version: 1,
            revisions,
            changes: merge.changes,
            conflicts: merge.conflicts,
            validation_error,
            applicable: candidate.is_some(),
            evaluation_performed: false,
        },
        expected_ours: ours_bytes,
        candidate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_records_are_atomic_and_independent_ids_combine() -> Result<(), String> {
        // Synthetic serialization-contract fixture, not a native CAD codec test.
        let base = json!({"next_id": 3, "objects": [
            {"id": 1, "metadata": {"name": "A"}, "revision": 1},
            {"id": 2, "metadata": {"name": "B"}, "revision": 1}
        ], "references": []});
        let mut ours = base.clone();
        ours["objects"][0]["revision"] = json!(2);
        ours["objects"][0]["metadata"]["name"] = json!("A2");
        let mut theirs = base.clone();
        theirs["objects"][1]["revision"] = json!(2);
        let mut merger = Merge {
            choices: BTreeMap::new(),
            used: BTreeSet::new(),
            changes: Vec::new(),
            conflicts: Vec::new(),
            cancel: &|| false,
        };
        let merged = merger.object("/cad_scene", &base, &ours, &theirs, Scope::Scene)?;
        assert!(merger.conflicts.is_empty());
        assert_eq!(merged["objects"][0], ours["objects"][0]);
        assert_eq!(merged["objects"][1], theirs["objects"][1]);
        theirs["objects"][0]["revision"] = json!(3);
        merger.object("/cad_scene", &base, &ours, &theirs, Scope::Scene)?;
        assert_eq!(merger.conflicts[0].path, "/cad_scene/objects/1");
        Ok(())
    }
}
