//! Document-local object attributes, independent of geometry and persistence.
//!
//! The scene owner supplies stable object IDs and accepted evaluation revisions.
//! A data-tree slot is a location, not a persistent identity. No automatic
//! remapping by position, coordinate, node name or Arc address is performed.

use crate::engine::Evaluation;
use crate::model::Value;
use crate::multi_port::{PRIMARY_PORT, PortEvaluation, PortRef};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Unbounded};

pub const MAX_OBJECTS: usize = 32_768;
pub const MAX_ATTRIBUTES: usize = 128;
pub const MAX_TAGS: usize = 128;
pub const MAX_OBJECT_BYTES: usize = 16_384;
pub const MAX_TOTAL_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_BATCH: usize = 1024;
pub const MAX_PAGE: usize = 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MetadataError {
    InvalidKey,
    InvalidValue,
    InvalidTag,
    LimitExceeded,
    UnknownObject,
    DuplicateObject,
    OccupiedSlot,
    InvalidSource,
    StaleBinding,
    ConflictingPatch,
}

impl std::fmt::Display for MetadataError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for MetadataError {}

type Result<T> = std::result::Result<T, MetadataError>;

/// Namespaces are lowercase ASCII, including dot-separated application names.
/// Attribute names are exact Unicode strings; no silent trimming or case folding.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct AttributeKey {
    namespace: String,
    name: String,
}

fn valid_label(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.trim() == s && !s.chars().any(char::is_control)
}

impl AttributeKey {
    pub fn new(namespace: &str, name: &str) -> Result<Self> {
        if namespace.len() > 64
            || !namespace.split('.').all(|segment| {
                segment
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_lowercase)
                    && segment.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
                    })
            })
            || !valid_label(name, 128)
            || name.contains(':')
        {
            return Err(MetadataError::InvalidKey);
        }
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
}

/// Conventional keys. Material name is descriptive metadata, not a rendering material.
pub const DESIGN_NAMESPACE: &str = "design";
pub const PART_NUMBER: &str = "part_number";
pub const MATERIAL_NAME: &str = "material_name";
pub const MANUFACTURING_NAMESPACE: &str = "manufacturing";
pub const PROCESS: &str = "process";

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Metadata {
    attributes: BTreeMap<AttributeKey, String>,
    tags: BTreeSet<String>,
}

impl Metadata {
    pub fn get(&self, key: &AttributeKey) -> Option<&str> {
        self.attributes.get(key).map(String::as_str)
    }

    pub fn attributes(&self) -> &BTreeMap<AttributeKey, String> {
        &self.attributes
    }

    pub fn tags(&self) -> &BTreeSet<String> {
        &self.tags
    }

    fn bytes(&self) -> usize {
        self.attributes
            .iter()
            .map(|(k, v)| k.namespace.len() + k.name.len() + v.len())
            .sum::<usize>()
            + self.tags.iter().map(String::len).sum::<usize>()
    }

    fn check_limits(&self) -> Result<()> {
        if self.attributes.len() > MAX_ATTRIBUTES
            || self.tags.len() > MAX_TAGS
            || self.bytes() > MAX_OBJECT_BYTES
        {
            return Err(MetadataError::LimitExceeded);
        }
        Ok(())
    }
}

/// Set (including the empty string) or explicitly delete individual attributes.
/// Adding/removing tags is idempotent; conflicting tag instructions are rejected.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Patch {
    pub attributes: BTreeMap<AttributeKey, Option<String>>,
    pub add_tags: BTreeSet<String>,
    pub remove_tags: BTreeSet<String>,
}

impl Patch {
    fn validate(&self) -> Result<()> {
        if self.attributes.len() > MAX_ATTRIBUTES
            || self.add_tags.len() > MAX_TAGS
            || self.remove_tags.len() > MAX_TAGS
        {
            return Err(MetadataError::LimitExceeded);
        }
        for value in self.attributes.values().flatten() {
            // Allow line breaks and tabs in manufacturing notes, but not NUL or
            // other control characters. Values are otherwise preserved exactly.
            if value.len() > 4096
                || value
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            {
                return Err(MetadataError::InvalidValue);
            }
        }
        for tag in self.add_tags.iter().chain(&self.remove_tags) {
            if !valid_label(tag, 128) {
                return Err(MetadataError::InvalidTag);
            }
        }
        if !self.add_tags.is_disjoint(&self.remove_tags) {
            return Err(MetadataError::ConflictingPatch);
        }
        Ok(())
    }

    fn apply(&self, metadata: &Metadata) -> Result<Metadata> {
        let mut next = metadata.clone();
        for (key, value) in &self.attributes {
            if let Some(value) = value {
                next.attributes.insert(key.clone(), value.clone());
            } else {
                next.attributes.remove(key);
            }
        }
        for tag in &self.remove_tags {
            next.tags.remove(tag);
        }
        next.tags.extend(self.add_tags.iter().cloned());
        next.check_limits()?;
        Ok(next)
    }
}

/// One output item location in the existing primary or multi-port evaluator.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct OutputSlot {
    pub port: PortRef,
    pub path: Vec<u32>,
    pub index: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Binding {
    pub revision: u64,
    pub slot: OutputSlot,
}

/// A revision is supplied by the document owner, not derived from item order.
/// The caller must pass an accepted, complete snapshot from the same document.
#[derive(Clone, Copy)]
pub enum Snapshot<'a> {
    Primary {
        revision: u64,
        evaluation: &'a Evaluation,
    },
    Ports {
        revision: u64,
        evaluation: &'a PortEvaluation,
    },
}

impl Snapshot<'_> {
    fn bind(self, slot: &OutputSlot) -> Result<Binding> {
        if slot.path.len() > 32 {
            return Err(MetadataError::InvalidSource);
        }
        let (revision, tree) = match self {
            Self::Primary {
                revision,
                evaluation,
            } if !evaluation.cancelled && slot.port.port == PRIMARY_PORT => {
                (revision, evaluation.outputs.get(&slot.port.node))
            }
            Self::Ports {
                revision,
                evaluation,
            } if !evaluation.cancelled => (revision, evaluation.outputs.get(&slot.port)),
            _ => return Err(MetadataError::InvalidSource),
        };
        let value = tree
            .and_then(|r| r.as_ref().ok())
            .and_then(|t| t.branches.get(&slot.path))
            .and_then(|items| items.get(slot.index))
            .ok_or(MetadataError::InvalidSource)?;
        if !matches!(
            value,
            Value::Point(_)
                | Value::Curve(_)
                | Value::Mesh(_)
                | Value::Surface(_)
                | Value::Solid(_)
                | Value::Brep(_)
                | Value::Cage(_)
        ) {
            return Err(MetadataError::InvalidSource);
        }
        Ok(Binding {
            revision,
            slot: slot.clone(),
        })
    }
}

/// Detached objects keep their last source only as provenance, never a live link.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Origin {
    Generated(Binding),
    Direct { from: Option<Binding> },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Record {
    origin: Origin,
    metadata: Metadata,
}

impl Record {
    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    /// Direct objects do not depend on evaluation revisions.
    pub fn is_current(&self, revision: u64) -> bool {
        match &self.origin {
            Origin::Generated(b) => b.revision == revision,
            Origin::Direct { .. } => true,
        }
    }
}

/// The caller provides an explicit, unambiguous correspondence. Missing or
/// ambiguous topology references must not be passed as confirmed mappings.
pub struct Remap<K> {
    pub id: K,
    pub expected: Binding,
    pub destination: OutputSlot,
}

pub enum Predicate<'a> {
    Exists(&'a AttributeKey),
    Equals(&'a AttributeKey, &'a str),
    Contains(&'a AttributeKey, &'a str),
    Namespace(&'a str),
    Tag(&'a str),
    Current(u64),
    Direct,
}

impl Predicate<'_> {
    fn matches(&self, record: &Record) -> bool {
        let m = &record.metadata;
        match self {
            Self::Exists(key) => m.get(key).is_some(),
            Self::Equals(key, value) => m.get(key) == Some(*value),
            Self::Contains(key, value) => m.get(key).is_some_and(|s| s.contains(*value)),
            Self::Namespace(ns) => m.attributes.keys().any(|k| k.namespace() == *ns),
            Self::Tag(tag) => m.tags.contains(*tag),
            Self::Current(revision) => record.is_current(*revision),
            Self::Direct => matches!(record.origin(), Origin::Direct { .. }),
        }
    }
}

/// One store per document. K is the scene owner's stable object ID; the store
/// never allocates competing persistent IDs or changes shapes. Object IDs must
/// not be recycled while metadata for them exists.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Store<K> {
    records: BTreeMap<K, Record>,
    slots: BTreeMap<Binding, K>,
    bytes: usize,
}

impl<K> Default for Store<K> {
    fn default() -> Self {
        Self {
            records: BTreeMap::new(),
            slots: BTreeMap::new(),
            bytes: 0,
        }
    }
}

impl<K: Ord + Clone> Store<K> {
    pub fn get(&self, id: &K) -> Option<&Record> {
        self.records.get(id)
    }

    pub fn object_at(&self, binding: &Binding) -> Option<&K> {
        self.slots.get(binding)
    }

    fn insert(&mut self, id: K, record: Record) -> Result<()> {
        if self.records.contains_key(&id) {
            return Err(MetadataError::DuplicateObject);
        }
        let bytes = record.metadata.bytes();
        if self.records.len() >= MAX_OBJECTS || self.bytes + bytes > MAX_TOTAL_BYTES {
            return Err(MetadataError::LimitExceeded);
        }
        if let Origin::Generated(binding) = &record.origin {
            if self.slots.contains_key(binding) {
                return Err(MetadataError::OccupiedSlot);
            }
            self.slots.insert(binding.clone(), id.clone());
        }
        self.records.insert(id, record);
        self.bytes += bytes;
        Ok(())
    }

    pub fn register_direct(&mut self, id: K) -> Result<()> {
        self.insert(
            id,
            Record {
                origin: Origin::Direct { from: None },
                metadata: Metadata::default(),
            },
        )
    }

    pub fn register_generated(
        &mut self,
        id: K,
        slot: &OutputSlot,
        snapshot: Snapshot<'_>,
    ) -> Result<()> {
        self.insert(
            id,
            Record {
                origin: Origin::Generated(snapshot.bind(slot)?),
                metadata: Metadata::default(),
            },
        )
    }

    /// Explicit Bake/copy into a new independent object. Later changes to
    /// either record do not mutate the other. Geometry creation is caller-owned.
    pub fn copy_to_direct(&mut self, source: &K, target: K) -> Result<()> {
        let source = self.get(source).ok_or(MetadataError::UnknownObject)?;
        let from = match &source.origin {
            Origin::Generated(b) => Some(b.clone()),
            Origin::Direct { from } => from.clone(),
        };
        let record = Record {
            origin: Origin::Direct { from },
            metadata: source.metadata.clone(),
        };
        self.insert(target, record)
    }

    /// Preserve the existing object ID and all attributes while severing the
    /// generated link. A stale command cannot detach a newly remapped object.
    pub fn detach(&mut self, id: &K, expected: &Binding) -> Result<()> {
        let record = self
            .records
            .get_mut(id)
            .ok_or(MetadataError::UnknownObject)?;
        if record.origin != Origin::Generated(expected.clone()) {
            return Err(MetadataError::StaleBinding);
        }
        self.slots.remove(expected);
        record.origin = Origin::Direct {
            from: Some(expected.clone()),
        };
        Ok(())
    }

    /// Explicit one-to-one remapping to a later accepted snapshot. Validate the
    /// entire batch first, including destination collisions. Unmapped records
    /// remain available at their old revision, never silently follow slot reuse.
    pub fn remap(&mut self, mappings: &[Remap<K>], snapshot: Snapshot<'_>) -> Result<()> {
        if mappings.len() > MAX_BATCH {
            return Err(MetadataError::LimitExceeded);
        }
        let mut ids = BTreeSet::new();
        let mut destinations = BTreeSet::new();
        let mut staged = Vec::with_capacity(mappings.len());
        for m in mappings {
            if !ids.insert(&m.id) {
                return Err(MetadataError::DuplicateObject);
            }
            let record = self.get(&m.id).ok_or(MetadataError::UnknownObject)?;
            if record.origin != Origin::Generated(m.expected.clone()) {
                return Err(MetadataError::StaleBinding);
            }
            let next = snapshot.bind(&m.destination)?;
            if next.revision <= m.expected.revision {
                return Err(MetadataError::StaleBinding);
            }
            if self.slots.contains_key(&next) || !destinations.insert(next.clone()) {
                return Err(MetadataError::OccupiedSlot);
            }
            staged.push((m.id.clone(), m.expected.clone(), next));
        }
        for (id, old, next) in staged {
            self.slots.remove(&old);
            self.slots.insert(next.clone(), id.clone());
            // Every ID was preflighted; no insertion or removal of records above.
            if let Some(record) = self.records.get_mut(&id) {
                record.origin = Origin::Generated(next);
            }
        }
        Ok(())
    }

    /// Atomic all-or-nothing patch. Duplicate selection is deduplicated, and
    /// an unknown ID, invalid patch or resource limit leaves every record intact.
    pub fn apply(&mut self, ids: &[K], patch: &Patch) -> Result<()> {
        if ids.len() > MAX_BATCH {
            return Err(MetadataError::LimitExceeded);
        }
        patch.validate()?;
        let unique: BTreeSet<&K> = ids.iter().collect();
        let mut staged = Vec::with_capacity(unique.len());
        let mut bytes = self.bytes;
        for id in unique {
            let old = &self.get(id).ok_or(MetadataError::UnknownObject)?.metadata;
            let next = patch.apply(old)?;
            bytes = bytes - old.bytes() + next.bytes();
            staged.push((id, next));
        }
        if bytes > MAX_TOTAL_BYTES {
            return Err(MetadataError::LimitExceeded);
        }
        for (id, next) in staged {
            if let Some(record) = self.records.get_mut(id) {
                record.metadata = next;
            }
        }
        self.bytes = bytes;
        Ok(())
    }

    /// Explicit removal only, for deletion or deliberate orphan cleanup.
    pub fn remove(&mut self, id: &K) -> Option<Record> {
        let record = self.records.remove(id)?;
        if let Origin::Generated(binding) = &record.origin {
            self.slots.remove(binding);
        }
        self.bytes -= record.metadata.bytes();
        Some(record)
    }

    /// AND-combined predicates, exact case-sensitive matching, stable ID order.
    /// For pagination, pass the last returned ID as the exclusive cursor.
    /// A current-revision filter is optional so unresolved records can be found.
    pub fn search(
        &self,
        predicates: &[Predicate<'_>],
        after: Option<&K>,
        limit: usize,
    ) -> Result<Vec<&K>> {
        if predicates.len() > 16 || limit > MAX_PAGE {
            return Err(MetadataError::LimitExceeded);
        }
        let bounds = (after.map_or(Unbounded, Excluded), Unbounded);
        Ok(self
            .records
            .range::<K, _>(bounds)
            .filter(|(_, record)| predicates.iter().all(|p| p.matches(record)))
            .take(limit)
            .map(|(id, _)| id)
            .collect())
    }
}
