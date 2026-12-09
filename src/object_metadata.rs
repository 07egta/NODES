//! Runtime object-level metadata, independent of topology, appearance and project codecs.
//!
//! Object identities belong to the caller (scene or graph adapter). A tree path/item
//! identifies a value in one evaluation only; it is never a persistent object ID.
use crate::engine::Evaluation;
use crate::model::{NodeId, Tree, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_OBJECTS: usize = 16_384;
pub const MAX_FIELDS: usize = 128;
pub const MAX_TAGS: usize = 128;
pub const MAX_KEY_BYTES: usize = 128;
pub const MAX_VALUE_BYTES: usize = 4_096;
pub const MAX_OBJECT_BYTES: usize = 64 * 1024;
pub const MAX_STORE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_EDITS: usize = 256;
pub const MAX_PREDICATES: usize = 32;

fn validate_name(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > MAX_KEY_BYTES
        || value.trim() != value
        || value.chars().any(char::is_control)
        || value.contains(['/', ':'])
    {
        return Err("属性の名前・名前空間・タグが無効です。".into());
    }
    Ok(())
}

fn validate_value(value: &str) -> Result<(), String> {
    if value.len() > MAX_VALUE_BYTES
        || value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err("属性値が長すぎるか、無効な文字を含みます。".into());
    }
    Ok(())
}

/// A case-sensitive, qualified key. No implicit namespace or Unicode folding.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MetadataKey {
    namespace: String,
    name: String,
}

impl MetadataKey {
    pub fn new(namespace: &str, name: &str) -> Result<Self, String> {
        validate_name(namespace)?;
        validate_name(name)?;
        Ok(Self {
            namespace: namespace.into(),
            name: name.into(),
        })
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn part_number() -> Self {
        Self {
            namespace: "nodes".into(),
            name: "part_number".into(),
        }
    }

    /// A descriptive material name, not a rendering or physical material binding.
    pub fn material_name() -> Self {
        Self {
            namespace: "nodes".into(),
            name: "material_name".into(),
        }
    }

    /// e.g. process, revision, supplier, tolerance or a user-defined field.
    pub fn manufacturing(name: &str) -> Result<Self, String> {
        Self::new("nodes.manufacturing", name)
    }

    fn bytes(&self) -> usize {
        self.namespace.len() + self.name.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetadataEdit {
    Set(MetadataKey, String),
    Remove(MetadataKey),
    AddTag(String),
    RemoveTag(String),
}

/// Text values are stored losslessly, including empty strings, Japanese and newlines.
/// Tags are a deterministic set, not a comma-separated string.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObjectMetadata {
    fields: BTreeMap<MetadataKey, String>,
    tags: BTreeSet<String>,
}

impl ObjectMetadata {
    pub fn get(&self, key: &MetadataKey) -> Option<&str> {
        self.fields.get(key).map(String::as_str)
    }

    pub fn fields(&self) -> &BTreeMap<MetadataKey, String> {
        &self.fields
    }

    pub fn tags(&self) -> &BTreeSet<String> {
        &self.tags
    }

    /// Logical UTF-8 payload bytes; not an estimate of heap allocations.
    pub fn payload_bytes(&self) -> usize {
        self.fields
            .iter()
            .map(|(key, value)| key.bytes() + value.len())
            .sum::<usize>()
            + self.tags.iter().map(String::len).sum::<usize>()
    }

    fn check_limits(&self) -> Result<(), String> {
        if self.fields.len() > MAX_FIELDS
            || self.tags.len() > MAX_TAGS
            || self.payload_bytes() > MAX_OBJECT_BYTES
        {
            return Err("オブジェクト属性の容量上限を超えました。".into());
        }
        Ok(())
    }

    /// Apply an ordered patch atomically. Removing an absent field/tag is a no-op.
    pub fn edit(&mut self, edits: &[MetadataEdit]) -> Result<(), String> {
        let next = self.edited(edits)?;
        *self = next;
        Ok(())
    }

    fn edited(&self, edits: &[MetadataEdit]) -> Result<Self, String> {
        if edits.len() > MAX_EDITS {
            return Err("属性の編集件数が多すぎます。".into());
        }
        let mut next = self.clone();
        for edit in edits {
            match edit {
                MetadataEdit::Set(key, value) => {
                    validate_value(value)?;
                    next.fields.insert(key.clone(), value.clone());
                }
                MetadataEdit::Remove(key) => {
                    next.fields.remove(key);
                }
                MetadataEdit::AddTag(tag) => {
                    validate_name(tag)?;
                    next.tags.insert(tag.clone());
                }
                MetadataEdit::RemoveTag(tag) => {
                    validate_name(tag)?;
                    next.tags.remove(tag);
                }
            }
        }
        next.check_limits()?;
        Ok(next)
    }

    /// Lossless union of contributing sources; differing values of the same key
    /// are ambiguous and must be resolved explicitly by the caller.
    fn merge_from(&mut self, source: &Self) -> Result<(), String> {
        for (key, value) in &source.fields {
            if let Some(existing) = self.fields.get(key) {
                if existing != value {
                    return Err(format!(
                        "属性が競合しています: {}/{}",
                        key.namespace(),
                        key.name()
                    ));
                }
            } else {
                self.fields.insert(key.clone(), value.clone());
            }
        }
        self.tags.extend(source.tags.iter().cloned());
        self.check_limits()
    }
}

/// Search predicates use exact case-sensitive comparisons. All predicates are ANDed.
#[derive(Clone, Copy, Debug)]
pub enum Predicate<'a> {
    Exists(&'a MetadataKey),
    Equals(&'a MetadataKey, &'a str),
    Contains(&'a MetadataKey, &'a str),
    Namespace(&'a str),
    Tag(&'a str),
}

impl Predicate<'_> {
    fn validate(self) -> Result<(), String> {
        match self {
            Self::Exists(_) => Ok(()),
            Self::Equals(_, value) => validate_value(value),
            Self::Contains(_, value) => {
                if value.is_empty() {
                    return Err("空の部分一致検索はできません。".into());
                }
                validate_value(value)
            }
            Self::Namespace(value) | Self::Tag(value) => validate_name(value),
        }
    }

    fn matches(self, metadata: &ObjectMetadata) -> bool {
        match self {
            Self::Exists(key) => metadata.get(key).is_some(),
            Self::Equals(key, value) => metadata.get(key) == Some(value),
            Self::Contains(key, value) => metadata.get(key).is_some_and(|s| s.contains(value)),
            Self::Namespace(namespace) => metadata
                .fields
                .keys()
                .any(|key| key.namespace() == namespace),
            Self::Tag(tag) => metadata.tags.contains(tag),
        }
    }
}

/// One document/session's metadata. K is the owning scene's stable object ID
/// (or a graph adapter's explicitly mapped identity), not a geometry hash.
/// Geometry is not stored here, so recalculation or direct editing under the
/// same ID does not alter metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataStore<K: Ord> {
    objects: BTreeMap<K, ObjectMetadata>,
    bytes: usize,
}

impl<K: Ord> Default for MetadataStore<K> {
    fn default() -> Self {
        Self {
            objects: BTreeMap::new(),
            bytes: 0,
        }
    }
}

impl<K: Ord + Clone> MetadataStore<K> {
    pub fn len(&self) -> usize {
        self.objects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    pub fn payload_bytes(&self) -> usize {
        self.bytes
    }

    pub fn get(&self, id: &K) -> Option<&ObjectMetadata> {
        self.objects.get(id)
    }

    /// Register a new identity. Even empty metadata is an existing object.
    /// Duplicate IDs never overwrite existing attributes.
    pub fn register(&mut self, id: K, metadata: ObjectMetadata) -> Result<(), String> {
        if self.objects.contains_key(&id) {
            return Err("オブジェクト ID が重複しています。".into());
        }
        metadata.check_limits()?;
        let bytes = self.bytes + metadata.payload_bytes();
        if self.objects.len() >= MAX_OBJECTS || bytes > MAX_STORE_BYTES {
            return Err("属性管理の容量上限を超えました。".into());
        }
        self.objects.insert(id, metadata);
        self.bytes = bytes;
        Ok(())
    }

    /// Explicitly remove a deleted identity; return the complete metadata for
    /// the owner's undo/restore mechanism. Never prune on missing graph output.
    pub fn remove(&mut self, id: &K) -> Option<ObjectMetadata> {
        let removed = self.objects.remove(id)?;
        self.bytes -= removed.payload_bytes();
        Some(removed)
    }

    /// Transactional bulk update. Duplicate selection IDs are deduplicated.
    /// On any missing ID, invalid edit or capacity failure, nothing changes.
    /// Returns the number of distinct targets (including no-op targets).
    pub fn edit_many(&mut self, ids: &[K], edits: &[MetadataEdit]) -> Result<usize, String> {
        if ids.is_empty() || ids.len() > MAX_OBJECTS || edits.len() > MAX_EDITS {
            return Err("属性を編集する対象または件数が無効です。".into());
        }
        let targets: BTreeSet<K> = ids.iter().cloned().collect();
        let mut bytes = self.bytes;
        for id in &targets {
            let old = self
                .objects
                .get(id)
                .ok_or("属性編集の対象が見つかりません。")?;
            bytes -= old.payload_bytes();
        }

        let mut staged = Vec::with_capacity(targets.len());
        for id in targets {
            let old = self
                .objects
                .get(&id)
                .ok_or("属性編集の対象が見つかりません。")?;
            let next = old.edited(edits)?;
            bytes += next.payload_bytes();
            if bytes > MAX_STORE_BYTES {
                return Err("属性管理の容量上限を超えました。".into());
            }
            staged.push((id, next));
        }
        let count = staged.len();
        for (id, metadata) in staged {
            self.objects.insert(id, metadata);
        }
        self.bytes = bytes;
        Ok(count)
    }

    /// Copy (one source), or union (multiple sources) into a NEW identity.
    /// Sources are untouched, including after a conflict or missing source.
    /// No implicit overwrite, arbitrary winner or source deletion.
    pub fn inherit_new(&mut self, destination: K, sources: &[K]) -> Result<(), String> {
        if sources.is_empty() || sources.len() > MAX_OBJECTS {
            return Err("属性の継承元が無効です。".into());
        }
        if self.objects.contains_key(&destination) {
            return Err("属性の継承先は新しい ID にしてください。".into());
        }
        let sources: BTreeSet<&K> = sources.iter().collect();
        let mut combined = ObjectMetadata::default();
        for id in sources {
            let source = self
                .objects
                .get(id)
                .ok_or("属性の継承元が見つかりません。")?;
            combined.merge_from(source)?;
        }
        self.register(destination, combined)
    }

    /// Deterministic key order. Empty predicates explicitly select all identities.
    /// Scan at most MAX_OBJECTS records; no mutable secondary index to go stale.
    pub fn search(&self, predicates: &[Predicate<'_>]) -> Result<Vec<K>, String> {
        if predicates.len() > MAX_PREDICATES {
            return Err("属性の検索条件が多すぎます。".into());
        }
        for predicate in predicates {
            predicate.validate()?;
        }
        Ok(self
            .objects
            .iter()
            .filter(|(_, metadata)| predicates.iter().all(|p| p.matches(metadata)))
            .map(|(id, _)| id.clone())
            .collect())
    }

    /// Capture a caller-confirmed mapping from a current evaluation item to
    /// its stable object ID. Never remember the path/index or guess identity.
    pub fn snapshot(
        &self,
        id: &K,
        tree: &Tree,
        path: &[u32],
        item: usize,
    ) -> Result<ObjectSnapshot, String> {
        let metadata = self
            .objects
            .get(id)
            .ok_or("オブジェクト属性が見つかりません。")?;
        ObjectSnapshot::from_tree(tree, path, item, metadata.clone())
    }

    /// Use the current native evaluator result, rejecting cancelled, missing or
    /// failed outputs. The caller still owns the ID-to-output correspondence.
    pub fn snapshot_evaluation(
        &self,
        id: &K,
        evaluation: &Evaluation,
        node: NodeId,
        path: &[u32],
        item: usize,
    ) -> Result<ObjectSnapshot, String> {
        if evaluation.cancelled {
            return Err("停止された計算結果は使用できません。".into());
        }
        let tree = evaluation
            .outputs
            .get(&node)
            .ok_or("指定されたノード出力が見つかりません。")?
            .as_ref()
            .map_err(|error| format!("ノード出力の取得に失敗しました: {error}"))?;
        self.snapshot(id, tree, path, item)
    }
}

/// A detached transfer envelope for Bake, direct editing or graph re-entry.
/// It contains an existing native Value (Arc-backed where applicable) and a
/// copy of the metadata, never a second scene or a persistence format.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectSnapshot {
    value: Value,
    metadata: ObjectMetadata,
}

impl ObjectSnapshot {
    pub fn from_value(value: Value, metadata: ObjectMetadata) -> Result<Self, String> {
        check_geometry(&value)?;
        Ok(Self { value, metadata })
    }

    pub fn from_tree(
        tree: &Tree,
        path: &[u32],
        item: usize,
        metadata: ObjectMetadata,
    ) -> Result<Self, String> {
        let value = tree
            .branches
            .get(path)
            .and_then(|branch| branch.get(item))
            .ok_or("指定された出力形状が見つかりません。")?;
        Self::from_value(value.clone(), metadata)
    }

    pub fn value(&self) -> &Value {
        &self.value
    }

    pub fn metadata(&self) -> &ObjectMetadata {
        &self.metadata
    }

    /// Replace only geometry after a successful direct operation, or a caller-
    /// confirmed regeneration. Geometry validity is the existing kernel's
    /// responsibility; this boundary checks the supported value kind.
    pub fn replace_value(&mut self, value: Value) -> Result<(), String> {
        check_geometry(&value)?;
        self.value = value;
        Ok(())
    }

    pub fn edit_metadata(&mut self, edits: &[MetadataEdit]) -> Result<(), String> {
        self.metadata.edit(edits)
    }

    pub fn into_parts(self) -> (Value, ObjectMetadata) {
        (self.value, self.metadata)
    }
}

fn check_geometry(value: &Value) -> Result<(), String> {
    if matches!(
        value,
        Value::Point(_)
            | Value::Curve(_)
            | Value::Mesh(_)
            | Value::Surface(_)
            | Value::Solid(_)
            | Value::Brep(_)
            | Value::Cage(_)
    ) {
        Ok(())
    } else {
        Err("形状以外の値にはオブジェクト属性を設定できません。".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Evaluator;
    use crate::model::{Graph, Mesh, NodeKind};
    use std::sync::Arc;

    fn key(namespace: &str, name: &str) -> MetadataKey {
        MetadataKey::new(namespace, name).unwrap()
    }

    fn part(value: &str) -> ObjectMetadata {
        let mut metadata = ObjectMetadata::default();
        metadata
            .edit(&[MetadataEdit::Set(MetadataKey::part_number(), value.into())])
            .unwrap();
        metadata
    }

    #[test]
    fn qualified_fields_unicode_empty_values_and_tags() {
        let a = key("設計", "品番");
        let b = key("製造", "品番");
        let process = MetadataKey::manufacturing("process").unwrap();
        let mut metadata = part("0007-A");
        metadata
            .edit(&[
                MetadataEdit::Set(a.clone(), "試作品".into()),
                MetadataEdit::Set(b.clone(), String::new()),
                MetadataEdit::Set(process.clone(), "切削\n仕上げ".into()),
                MetadataEdit::Set(MetadataKey::material_name(), "A6061-T6".into()),
                MetadataEdit::AddTag("試作".into()),
                MetadataEdit::AddTag("試作".into()),
            ])
            .unwrap();
        assert_eq!(metadata.get(&a), Some("試作品"));
        assert_eq!(metadata.get(&b), Some(""));
        assert_eq!(metadata.get(&process), Some("切削\n仕上げ"));
        assert_eq!(metadata.get(&MetadataKey::part_number()), Some("0007-A"));
        assert_eq!(metadata.tags().len(), 1);
        metadata.edit(&[MetadataEdit::Remove(b.clone())]).unwrap();
        assert_eq!(metadata.get(&b), None);
        assert_eq!(metadata.get(&a), Some("試作品"));
    }

    #[test]
    fn invalid_input_does_not_partially_modify_metadata() {
        assert!(MetadataKey::new("", "part").is_err());
        assert!(MetadataKey::new("team/a", "part").is_err());
        assert!(MetadataKey::new("team", " part").is_err());
        assert!(MetadataKey::new("team", &"あ".repeat(MAX_KEY_BYTES)).is_err());
        let mut metadata = part("A");
        let old = metadata.clone();
        for invalid in ["a\0b".into(), "a".repeat(MAX_VALUE_BYTES + 1)] {
            assert!(
                metadata
                    .edit(&[
                        MetadataEdit::AddTag("new".into()),
                        MetadataEdit::Set(MetadataKey::material_name(), invalid),
                    ])
                    .is_err()
            );
            assert_eq!(metadata, old);
        }
        assert!(metadata.edit(&[MetadataEdit::AddTag(" ".into())]).is_err());
        assert_eq!(metadata, old);
    }

    #[test]
    fn bulk_edit_is_atomic_and_duplicate_targets_are_deduplicated() {
        let mut store = MetadataStore::default();
        store.register(1, part("A")).unwrap();
        let mut full = ObjectMetadata::default();
        let edits: Vec<_> = (0..MAX_FIELDS)
            .map(|i| MetadataEdit::Set(key("test", &i.to_string()), "x".into()))
            .collect();
        full.edit(&edits).unwrap();
        store.register(2, full).unwrap();
        let old = store.clone();
        let edit = [MetadataEdit::Set(
            MetadataKey::material_name(),
            "steel".into(),
        )];
        assert!(store.edit_many(&[1, 2], &edit).is_err());
        assert_eq!(store, old);
        assert!(store.edit_many(&[1, 99], &edit).is_err());
        assert_eq!(store, old);
        assert_eq!(store.edit_many(&[1, 1], &edit).unwrap(), 1);
        assert_eq!(
            store.get(&1).unwrap().get(&MetadataKey::material_name()),
            Some("steel")
        );
        assert_eq!(store.get(&2), old.get(&2));
        let tag = [MetadataEdit::AddTag("assembly".into())];
        assert_eq!(store.edit_many(&[2, 1, 2], &tag).unwrap(), 2);
        assert_eq!(
            store.search(&[Predicate::Tag("assembly")]).unwrap(),
            vec![1, 2]
        );
        store
            .edit_many(&[1], &[MetadataEdit::RemoveTag("assembly".into())])
            .unwrap();
        assert_eq!(
            store.search(&[Predicate::Tag("assembly")]).unwrap(),
            vec![2]
        );
    }

    #[test]
    fn deterministic_search_and_removal_do_not_leave_stale_matches() {
        let mut store = MetadataStore::default();
        for (id, number) in [(3, "A-003"), (1, "A-001"), (2, "a-002")] {
            store.register(id, part(number)).unwrap();
        }
        let number = MetadataKey::part_number();
        store
            .edit_many(&[1, 3], &[MetadataEdit::AddTag("製造".into())])
            .unwrap();
        assert_eq!(
            store
                .search(&[
                    Predicate::Contains(&number, "A-"),
                    Predicate::Namespace("nodes"),
                    Predicate::Tag("製造"),
                ])
                .unwrap(),
            vec![1, 3]
        );
        assert_eq!(
            store
                .search(&[Predicate::Equals(&number, "a-002")])
                .unwrap(),
            vec![2]
        );
        assert!(store.search(&[Predicate::Contains(&number, "")]).is_err());
        let before = store.payload_bytes();
        let removed = store.remove(&1).unwrap();
        assert_eq!(store.payload_bytes(), before - removed.payload_bytes());
        assert_eq!(
            store.search(&[Predicate::Exists(&number)]).unwrap(),
            vec![2, 3]
        );
        store.register(1, removed).unwrap();
        assert_eq!(store.payload_bytes(), before);
        assert_eq!(store.search(&[]).unwrap(), vec![1, 2, 3]);
    }

    #[test]
    fn inheritance_unions_distinct_keys_but_never_overwrites_conflicts() {
        let mut store = MetadataStore::default();
        store.register(1, part("P-01")).unwrap();
        let mut b = part("P-01");
        b.edit(&[
            MetadataEdit::Set(MetadataKey::material_name(), "PLA".into()),
            MetadataEdit::AddTag("printed".into()),
        ])
        .unwrap();
        store.register(2, b).unwrap();
        store.register(3, part("P-02")).unwrap();
        let old = store.clone();
        assert!(store.inherit_new(4, &[1, 3]).is_err());
        assert!(store.inherit_new(4, &[1, 99]).is_err());
        assert!(store.inherit_new(2, &[1]).is_err());
        assert_eq!(store, old);
        store.inherit_new(4, &[2, 1, 1]).unwrap();
        let merged = store.get(&4).unwrap();
        assert_eq!(merged.get(&MetadataKey::part_number()), Some("P-01"));
        assert_eq!(merged.get(&MetadataKey::material_name()), Some("PLA"));
        assert!(merged.tags().contains("printed"));
        store.inherit_new(5, &[4]).unwrap();
        store
            .edit_many(&[5], &[MetadataEdit::Remove(MetadataKey::part_number())])
            .unwrap();
        assert_eq!(
            store.get(&4).unwrap().get(&MetadataKey::part_number()),
            Some("P-01")
        );
        assert_eq!(store.get(&1), old.get(&1));
        assert_eq!(store.get(&2), old.get(&2));
    }

    #[test]
    fn logical_store_budget_rejects_bulk_expansion_without_mutation() {
        let mut store = MetadataStore::default();
        let keys: Vec<_> = (0..15).map(|i| key("test", &i.to_string())).collect();
        let edits: Vec<_> = keys
            .iter()
            .map(|k| MetadataEdit::Set(k.clone(), "x".repeat(MAX_VALUE_BYTES)))
            .collect();
        let mut metadata = ObjectMetadata::default();
        metadata.edit(&edits).unwrap();
        let count = MAX_STORE_BYTES / metadata.payload_bytes();
        for id in 0..count {
            store.register(id, metadata.clone()).unwrap();
        }
        store.register(count, ObjectMetadata::default()).unwrap();
        let bytes = store.payload_bytes();
        let extra = [MetadataEdit::Set(key("extra", "long"), "y".repeat(2_000))];
        let ids: Vec<_> = (0..count).collect();
        assert!(store.edit_many(&ids, &extra).is_err());
        assert_eq!(store.payload_bytes(), bytes);
        assert!(store.get(&count).unwrap().fields().is_empty());
        assert!(ids.iter().all(|id| store.get(id) == Some(&metadata)));
    }

    #[test]
    fn identical_geometry_is_not_an_identity_and_missing_outputs_do_not_prune() {
        let tree = Tree::single(Value::Point([1., 2., 3.]));
        let empty = Tree::default();
        let mut store = MetadataStore::default();
        store.register(1, part("A")).unwrap();
        store.register(2, part("B")).unwrap();
        let a = store.snapshot(&1, &tree, &[0], 0).unwrap();
        let b = store.snapshot(&2, &tree, &[0], 0).unwrap();
        assert_eq!(a.value(), b.value());
        assert_ne!(a.metadata(), b.metadata());
        assert!(store.snapshot(&1, &empty, &[0], 0).is_err());
        assert_eq!(store.snapshot(&1, &tree, &[0], 0).unwrap(), a);
        assert!(store.register(1, part("wrong")).is_err());
        assert_eq!(store.get(&1), Some(a.metadata()));
    }

    #[test]
    fn capture_native_mesh_shares_payload_and_rejects_invalid_output() {
        let mesh = Arc::new(Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2]],
        });
        let tree = Tree {
            branches: BTreeMap::from([
                (vec![0, 7], vec![Value::Mesh(mesh.clone())]),
                (vec![1], vec![Value::Number(7.)]),
            ]),
        };
        let mut store = MetadataStore::default();
        store.register("mesh", part("M-07")).unwrap();
        let mut snapshot = store.snapshot(&"mesh", &tree, &[0, 7], 0).unwrap();
        assert!(matches!(snapshot.value(), Value::Mesh(m) if Arc::ptr_eq(m, &mesh)));
        let before = snapshot.clone();
        assert!(snapshot.replace_value(Value::Number(9.)).is_err());
        assert_eq!(snapshot, before);
        assert!(store.snapshot(&"mesh", &tree, &[0, 7], 1).is_err());
        assert!(store.snapshot(&"mesh", &tree, &[1], 0).is_err());
        assert_eq!(store.get(&"mesh"), Some(before.metadata()));
    }

    #[test]
    fn evaluated_bake_and_direct_edit_handoff_keep_independent_attributes() {
        let mut graph = Graph::default();
        let node = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let mut evaluator = Evaluator::default();
        let mut store = MetadataStore::default();
        // Distinct caller-owned identity domains (not array indices).
        let generated = (false, node);
        let direct = (true, node);
        store.register(generated, part("P-42")).unwrap();

        let evaluation = evaluator.evaluate(&graph, &|| false);
        let output = evaluation.outputs[&node].as_ref().unwrap();
        let (path, _) = output.branches.first_key_value().unwrap();
        let mut snapshot = store
            .snapshot_evaluation(&generated, &evaluation, node, path, 0)
            .unwrap();
        assert_eq!(snapshot.value(), &Value::Point([0., 0., 0.]));
        graph.bake_node(node, output).unwrap();
        let baked = evaluator.evaluate(&graph, &|| false);
        let baked_output = baked.outputs[&node].as_ref().unwrap();
        assert_eq!(output, baked_output);
        assert_eq!(
            store
                .snapshot_evaluation(&generated, &baked, node, path, 0)
                .unwrap(),
            snapshot
        );

        snapshot.replace_value(Value::Point([5., 6., 7.])).unwrap();
        snapshot
            .edit_metadata(&[MetadataEdit::Set(
                MetadataKey::material_name(),
                "PLA".into(),
            )])
            .unwrap();
        let (edited, attrs) = snapshot.into_parts();
        store.register(direct, attrs).unwrap();
        assert_eq!(edited, Value::Point([5., 6., 7.]));
        assert_eq!(
            store
                .get(&generated)
                .unwrap()
                .get(&MetadataKey::material_name()),
            None
        );
        assert_eq!(
            store.get(&direct).unwrap().get(&MetadataKey::part_number()),
            Some("P-42")
        );

        // Unbake and regenerate. Only caller-confirmed correspondence is used.
        graph.unbake_node(node).unwrap();
        graph.node_mut(node).unwrap().params.insert("x".into(), 12.);
        let regenerated = evaluator.evaluate(&graph, &|| false);
        let new = store
            .snapshot_evaluation(&generated, &regenerated, node, path, 0)
            .unwrap();
        assert_eq!(new.value(), &Value::Point([12., 0., 0.]));
        let stopped = evaluator.evaluate(&graph, &|| true);
        assert!(stopped.cancelled);
        assert!(
            store
                .snapshot_evaluation(&generated, &stopped, node, path, 0)
                .is_err()
        );
        assert!(
            store
                .snapshot_evaluation(&generated, &regenerated, node + 1, path, 0)
                .is_err()
        );
        assert_eq!(
            new.metadata().get(&MetadataKey::part_number()),
            Some("P-42")
        );
        assert_eq!(
            store
                .get(&direct)
                .unwrap()
                .get(&MetadataKey::material_name()),
            Some("PLA")
        );
    }
}
