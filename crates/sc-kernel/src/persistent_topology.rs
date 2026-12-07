//! Document-scoped, revisioned names for native B-rep selections.
//!
//! Local indices are addresses, not identities. Carry a name through the exact
//! operation history; never choose a nearest face, edge or vertex. Object IDs
//! and revisions are allocated by the document owner and must not be reused
//! (including after undo, deletion or branching). No runtime Truck ID is saved.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use truck_modeling as mt;

use crate::history::{Change, EdgeOrigin, FaceOrigin, History};
use crate::{Body, FaceSource, KernelError, Result, decode_native_body, encode_native_body, guard};

pub const MAX_ENTITIES: usize = 100_000;
pub const MAX_REFERENCES: usize = 100_000;
const MAX_LINKS: usize = 500_000;
const MAX_NATIVE_BYTES: usize = 16 * 1024 * 1024;
const MAX_SAVE_BYTES: usize = 128 * 1024 * 1024;
const VERSION: u32 = 2;

fn invalid(message: &str) -> KernelError {
    KernelError::Invalid(format!("persistent topology: {message}"))
}

fn budget(message: &str) -> KernelError {
    KernelError::TooLarge(format!("persistent topology: {message}"))
}

/// A document-assigned object identity and monotonic, non-reused revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotId {
    pub object: u64,
    pub revision: u64,
}

impl SnapshotId {
    fn validate(self) -> Result<()> {
        if self.object == 0 || self.revision == 0 {
            return Err(invalid("zero object or revision"));
        }
        Ok(())
    }
}

/// An address in one native snapshot, using the same orders as the kernel's
/// face/edge history and nodes_topology::vertices. Not a mesh triangle ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Entity {
    Object,
    Face(usize),
    Edge(usize),
    Vertex(usize),
}

impl Entity {
    fn same_kind(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }

    fn within_budget(self) -> bool {
        match self {
            Self::Object => true,
            Self::Face(i) | Self::Edge(i) | Self::Vertex(i) => i < MAX_ENTITIES,
        }
    }
}

/// Stable name assigned once, not renumbered after editing. The birth index is
/// never used as an implicit current index. Names are scoped to one document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub birth: SnapshotId,
    pub entity: Entity,
}

/// Only Resolved authorizes an operation. A split or merge requires a new
/// explicit pick, even if a later edit leaves just one candidate. Unverified
/// never falls back to a positional match.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Resolution {
    Resolved(Entity),
    /// A unique successor exists, but the selected region was merged with
    /// another predecessor. Do not treat the larger region as the old pick.
    Merged(Entity),
    Ambiguous(Vec<Entity>),
    Deleted,
    Unverified,
}

impl Resolution {
    pub fn require_unique(&self) -> Result<Entity> {
        match self {
            Self::Resolved(entity) => Ok(*entity),
            Self::Merged(_) => Err(invalid("merged reference; select the successor explicitly")),
            Self::Ambiguous(_) => Err(invalid("ambiguous reference; select a successor explicitly")),
            Self::Deleted => Err(invalid("reference was deleted")),
            Self::Unverified => Err(invalid("no verified reference lineage")),
        }
    }
}

/// A witness for local index order across native save/reload. Coordinates are
/// exact bit patterns for integrity checking, never geometric search keys.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    vertices: Vec<[u64; 3]>,
    edges: Vec<[usize; 2]>,
    faces: Vec<Vec<usize>>,
}

impl Layout {
    fn contains(&self, entity: Entity) -> bool {
        match entity {
            Entity::Object => true,
            Entity::Face(i) => i < self.faces.len(),
            Entity::Edge(i) => i < self.edges.len(),
            Entity::Vertex(i) => i < self.vertices.len(),
        }
    }
}

struct NativeTopology {
    layout: Layout,
    vertices: Vec<mt::VertexID>,
}

fn native_topology(body: &Body) -> Result<NativeTopology> {
    body.require_brep("persistent topology")?;
    guard("persistent topology layout", || {
        // Bound the walk before allocating edge/face incidence tables.
        if body.solid.face_iter().take(MAX_ENTITIES + 1).count() > MAX_ENTITIES
            || body.solid.edge_iter().take(MAX_LINKS + 1).count() > MAX_LINKS
            || body.solid.vertex_iter().take(2 * MAX_LINKS + 1).count() > 2 * MAX_LINKS
        {
            return Err(budget("native topology traversal"));
        }

        let mut vertices = Vec::new();
        let mut points = Vec::new();
        let mut vertex_index = HashMap::new();
        for vertex in body.solid.vertex_iter() {
            let id = vertex.id();
            if let std::collections::hash_map::Entry::Vacant(entry) = vertex_index.entry(id) {
                if vertices.len() >= MAX_ENTITIES {
                    return Err(budget("native vertex count"));
                }
                let p = vertex.point();
                if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
                    return Err(invalid("non-finite vertex"));
                }
                entry.insert(vertices.len());
                vertices.push(id);
                points.push([p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]);
            }
        }

        let native_edges = Body::unique_edges(&body.solid);
        if native_edges.len() > MAX_ENTITIES {
            return Err(budget("native edge count"));
        }
        let mut edge_index = HashMap::new();
        let mut edges = Vec::with_capacity(native_edges.len());
        for (i, edge) in native_edges.iter().enumerate() {
            edge_index.insert(edge.id(), i);
            let a = vertex_index.get(&edge.front().id()).copied().ok_or_else(|| invalid("missing edge endpoint"))?;
            let b = vertex_index.get(&edge.back().id()).copied().ok_or_else(|| invalid("missing edge endpoint"))?;
            let mut ends = [a, b];
            ends.sort_unstable();
            edges.push(ends);
        }
        let mut faces = Vec::new();
        for face in body.solid.face_iter() {
            let uses = face
                .edge_iter()
                .map(|edge| edge_index.get(&edge.id()).copied().ok_or_else(|| invalid("missing face edge")))
                .collect::<Result<Vec<_>>>()?;
            faces.push(uses);
        }
        Ok(NativeTopology { layout: Layout { vertices: points, edges, faces }, vertices })
    })
}

/// Reverse lineage, with independent coverage for faces and edges. The kernel
/// does not yet report general vertex lineage; an unchanged native vertex
/// allocation is a positive witness, but its absence is not proof of deletion.
#[derive(Default)]
struct Successors {
    links: BTreeMap<Entity, Vec<Entity>>,
    merged: BTreeSet<Entity>,
    faces_known: bool,
    edges_known: bool,
    count: usize,
}

impl Successors {
    fn add(&mut self, from: Entity, to: Entity) -> Result<()> {
        self.count += 1;
        if self.count > MAX_LINKS {
            return Err(budget("lineage link count"));
        }
        self.links.entry(from).or_default().push(to);
        Ok(())
    }

    fn canonicalize(&mut self) {
        for targets in self.links.values_mut() {
            targets.sort_unstable();
            targets.dedup();
        }
    }

    fn resolve(&self, from: Entity) -> Resolution {
        if from == Entity::Object {
            return Resolution::Resolved(Entity::Object);
        }
        match self.links.get(&from).map(Vec::as_slice) {
            Some([one]) if self.merged.contains(one) => Resolution::Merged(*one),
            Some([one]) => Resolution::Resolved(*one),
            Some(many) if !many.is_empty() => Resolution::Ambiguous(many.to_vec()),
            _ if matches!(from, Entity::Face(_)) && self.faces_known => Resolution::Deleted,
            _ if matches!(from, Entity::Edge(_)) && self.edges_known => Resolution::Deleted,
            _ => Resolution::Unverified,
        }
    }

    fn carry(&self, previous: &Resolution) -> Resolution {
        match previous {
            Resolution::Resolved(entity) => self.resolve(*entity),
            Resolution::Merged(entity) => match self.resolve(*entity) {
                Resolution::Resolved(to) => Resolution::Merged(to),
                other => other,
            },
            Resolution::Deleted => Resolution::Deleted,
            Resolution::Unverified => Resolution::Unverified,
            Resolution::Ambiguous(entities) => {
                let mut candidates = BTreeSet::new();
                for entity in entities {
                    match self.resolve(*entity) {
                        Resolution::Resolved(to) | Resolution::Merged(to) => {
                            candidates.insert(to);
                        }
                        Resolution::Ambiguous(to) => candidates.extend(to),
                        Resolution::Deleted => {}
                        Resolution::Unverified => return Resolution::Unverified,
                    }
                }
                if candidates.is_empty() {
                    Resolution::Deleted
                } else {
                    // Do not silently resolve a previously ambiguous pick.
                    Resolution::Ambiguous(candidates.into_iter().collect())
                }
            }
        }
    }
}

/// Map only same-kind predecessors of the primary operand. A generated blend
/// face is not its originating edge; a generated intersection edge is not
/// either of its originating faces. Merged regions require explicit selection.
fn history_links(history: &History) -> Result<Successors> {
    let mut out = Successors {
        faces_known: history.faces.iter().all(|f| f.change == Change::Generated || !f.origins.is_empty()),
        edges_known: true,
        ..Successors::default()
    };
    let mut inspected = 0usize;
    for (index, face) in history.faces.iter().enumerate() {
        if face.change == Change::Merged {
            out.merged.insert(Entity::Face(index));
        }
        for origin in &face.origins {
            inspected += 1;
            if inspected > MAX_LINKS {
                return Err(budget("history origin count"));
            }
            if face.change != Change::Generated
                && let FaceOrigin::Face { operand: 0, face } = *origin
            {
                out.add(Entity::Face(face), Entity::Face(index))?;
            }
        }
    }
    for (index, edge) in history.edges.iter().enumerate() {
        let mut predecessor = None;
        for origin in &edge.origins {
            inspected += 1;
            if inspected > MAX_LINKS {
                return Err(budget("history origin count"));
            }
            if let EdgeOrigin::Edge { operand, edge } = *origin {
                if predecessor.is_some_and(|first| first != (operand, edge)) {
                    out.merged.insert(Entity::Edge(index));
                }
                predecessor = Some((operand, edge));
                if operand == 0 {
                    out.add(Entity::Edge(edge), Entity::Edge(index))?;
                }
            }
        }
    }
    out.canonicalize();
    Ok(out)
}

fn identity_links(layout: &Layout) -> Result<Successors> {
    let mut out = Successors { faces_known: true, edges_known: true, ..Successors::default() };
    for i in 0..layout.faces.len() {
        out.add(Entity::Face(i), Entity::Face(i))?;
    }
    for i in 0..layout.edges.len() {
        out.add(Entity::Edge(i), Entity::Edge(i))?;
    }
    for i in 0..layout.vertices.len() {
        out.add(Entity::Vertex(i), Entity::Vertex(i))?;
    }
    Ok(out)
}

/// For a freshly rebuilt box, the six certified source roles, their pairwise
/// edge intersections and triple vertex intersections are semantic names.
/// Reject every non-box, missing certificate, duplicate role or wrong
/// incidence rather than comparing dimensions or assuming construction order.
fn box_roles(body: &Body, layout: &Layout) -> Result<(u64, BTreeMap<(u8, u8), Entity>)> {
    if (layout.faces.len(), layout.edges.len(), layout.vertices.len()) != (6, 12, 8) {
        return Err(invalid("not a complete box topology"));
    }
    let sources = body.face_sources().ok_or_else(|| invalid("box source certificate absent"))?;
    if sources.len() != 6 {
        return Err(invalid("box source count"));
    }
    let mut producer = None;
    let mut roles = BTreeMap::new();
    let mut edge_roles = [0u8; 12];
    let mut vertex_roles = [0u8; 8];
    for (i, source) in sources.iter().enumerate() {
        let Some(FaceSource::Box { producer: Some(owner), axis, high, .. }) = source else {
            return Err(invalid("not a certified box face"));
        };
        if *owner == 0 || *axis >= 3 || producer.is_some_and(|p| p != *owner) {
            return Err(invalid("inconsistent box producer or axis"));
        }
        producer = Some(*owner);
        let mask = 1u8 << (2 * *axis + u8::from(*high));
        if roles.insert((0, mask), Entity::Face(i)).is_some() {
            return Err(invalid("duplicate box face role"));
        }
        for &edge in &layout.faces[i] {
            edge_roles[edge] |= mask;
            for &vertex in &layout.edges[edge] {
                vertex_roles[vertex] |= mask;
            }
        }
    }
    let valid_mask = |mask: u8, count: u32| mask.count_ones() == count && [0b11, 0b1100, 0b110000].into_iter().all(|pair| mask & pair != pair);
    for (i, mask) in edge_roles.into_iter().enumerate() {
        if !valid_mask(mask, 2) || roles.insert((1, mask), Entity::Edge(i)).is_some() {
            return Err(invalid("ambiguous box edge role"));
        }
    }
    for (i, mask) in vertex_roles.into_iter().enumerate() {
        if !valid_mask(mask, 3) || roles.insert((2, mask), Entity::Vertex(i)).is_some() {
            return Err(invalid("ambiguous box vertex role"));
        }
    }
    let producer = producer.ok_or_else(|| invalid("box producer absent"))?;
    Ok((producer, roles))
}

fn box_links(before: &Body, old: &Layout, after: &Body, new: &Layout) -> Result<Successors> {
    let (old_owner, old_roles) = box_roles(before, old)?;
    let (new_owner, new_roles) = box_roles(after, new)?;
    if old_owner != new_owner || old_roles.keys().ne(new_roles.keys()) {
        return Err(invalid("box producer or role mismatch"));
    }
    let mut out = Successors { faces_known: true, edges_known: true, ..Successors::default() };
    for (role, from) in old_roles {
        let to = new_roles.get(&role).copied().ok_or_else(|| invalid("missing box role"))?;
        out.add(from, to)?;
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    name: Reference,
    resolution: Resolution,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u32,
    snapshot: SnapshotId,
    native_body: Vec<u8>,
    layout: Layout,
    records: Vec<Record>,
}

/// Immutable geometry plus document-owned reference aliases. Clone is cheap
/// for geometry but copies the bounded reference table. Edits return a new
/// instance; on error the previous object and all its references survive.
#[derive(Clone, Debug)]
pub struct TrackedBody {
    snapshot: SnapshotId,
    body: Body,
    layout: Layout,
    records: BTreeMap<Reference, Resolution>,
    canonical: BTreeMap<Entity, Reference>,
}

impl TrackedBody {
    pub fn new(snapshot: SnapshotId, body: Body) -> Result<Self> {
        snapshot.validate()?;
        let layout = native_topology(&body)?.layout;
        let mut tracked = Self { snapshot, body, layout, records: BTreeMap::new(), canonical: BTreeMap::new() };
        tracked.capture(snapshot, Entity::Object)?;
        Ok(tracked)
    }

    pub fn snapshot(&self) -> SnapshotId {
        self.snapshot
    }

    pub fn body(&self) -> &Body {
        &self.body
    }

    /// Pick in the exact displayed revision. Only resolved names are reused.
    /// A merged or ambiguous name stays non-actionable after a fresh pick.
    pub fn capture(&mut self, displayed: SnapshotId, entity: Entity) -> Result<Reference> {
        if displayed != self.snapshot || !self.layout.contains(entity) {
            return Err(invalid("stale or invalid selection"));
        }
        if let Some(name) = self.canonical.get(&entity) {
            return Ok(*name);
        }
        if self.records.len() >= MAX_REFERENCES {
            return Err(budget("reference count"));
        }
        let name = Reference { birth: self.snapshot, entity };
        if self.records.contains_key(&name) {
            return Err(invalid("reference name already assigned"));
        }
        self.records.insert(name, Resolution::Resolved(entity));
        self.canonical.insert(entity, name);
        Ok(name)
    }

    /// A legacy local index can migrate only against its actual immutable body
    /// and revision. Matching counts, coordinates or a newly generated body
    /// are not adequate evidence. Unversioned legacy picks must be reselected.
    pub fn migrate_legacy(&mut self, displayed: SnapshotId, original: &Body, entity: Entity) -> Result<Reference> {
        if !self.body.same_shape(original) {
            return Err(invalid("legacy selection snapshot mismatch"));
        }
        self.capture(displayed, entity)
    }

    pub fn resolve(&self, name: Reference) -> Resolution {
        self.records.get(&name).cloned().unwrap_or(Resolution::Unverified)
    }

    /// Command-side lookup for the exact revision the caller will edit.
    /// Reject stale views, split/merged regions, deletions and missing lineage.
    pub fn resolve_for_edit(&self, displayed: SnapshotId, name: Reference) -> Result<Entity> {
        if displayed != self.snapshot {
            return Err(invalid("stale reference revision"));
        }
        self.resolve(name).require_unique()
    }

    fn next_snapshot(&self, revision: u64) -> Result<SnapshotId> {
        if revision <= self.snapshot.revision {
            return Err(invalid("revision must strictly increase"));
        }
        Ok(SnapshotId { object: self.snapshot.object, revision })
    }

    fn carried(&self, snapshot: SnapshotId, body: Body, layout: Layout, links: &Successors) -> Result<Self> {
        let mut records = BTreeMap::new();
        let mut canonical = BTreeMap::new();
        let mut candidates = 0usize;
        for (&name, previous) in &self.records {
            let resolution = links.carry(previous);
            match &resolution {
                Resolution::Resolved(entity) => {
                    canonical.entry(*entity).or_insert(name);
                }
                Resolution::Ambiguous(entities) => {
                    candidates = candidates.saturating_add(entities.len());
                    if candidates > MAX_LINKS {
                        return Err(budget("reference candidate count"));
                    }
                }
                _ => {}
            }
            records.insert(name, resolution);
        }
        Ok(Self { snapshot, body, layout, records, canonical })
    }

    /// Run an existing exact kernel operation, with this object as operand 0.
    /// The caller supplies the other operands in the kernel's documented order.
    /// The operation must return the history for those very operands, not
    /// transplant history from a different invocation. Counts are checked but
    /// are not a substitute for that trusted operation boundary.
    ///
    /// Other objects' references are not silently reassigned to this object.
    /// A scene owner decides whether to retain or retire each tool object.
    pub fn edit(&self, revision: u64, other_operands: &[&Body], operation: impl FnOnce(&Body, &[&Body]) -> Result<Body>) -> Result<Self> {
        let snapshot = self.next_snapshot(revision)?;
        if other_operands.len() > 31 {
            return Err(budget("operand count"));
        }
        for operand in other_operands {
            operand.require_brep("persistent topology operand")?;
        }
        let body = operation(&self.body, other_operands)?;
        let new = native_topology(&body)?;
        if self.body.same_shape(&body) {
            let links = identity_links(&self.layout)?;
            return self.carried(snapshot, body, new.layout, &links);
        }

        let mut operands = Vec::with_capacity(other_operands.len() + 1);
        operands.push(&self.body);
        operands.extend_from_slice(other_operands);
        // A result that simply returns an operand may carry that operand's
        // older history. It describes a different operation even if counts fit.
        let fresh_history =
            body.history().filter(|h| !operands.iter().filter_map(|b| b.history()).any(|old| std::ptr::eq(old, *h)));
        let mut links = if let Some(history) = fresh_history {
            history.check(&body, &operands)?;
            history_links(history)?
        } else {
            Successors::default()
        };

        let old = native_topology(&self.body)?;
        let current: HashMap<_, _> = new.vertices.iter().copied().enumerate().map(|(i, id)| (id, i)).collect();
        for (i, id) in old.vertices.iter().enumerate() {
            if let Some(&j) = current.get(id) {
                // Both immutable bodies are still alive: no address reuse.
                links.add(Entity::Vertex(i), Entity::Vertex(j))?;
            }
        }
        links.canonicalize();
        self.carried(snapshot, body, new.layout, &links)
    }

    /// Regenerate a certified box with changed dimensions. Face roles and
    /// exact incidence, not index order or proximity, establish correspondence.
    pub fn regenerate_box(&self, revision: u64, body: Body) -> Result<Self> {
        let snapshot = self.next_snapshot(revision)?;
        let layout = native_topology(&body)?.layout;
        let links = box_links(&self.body, &self.layout, &body, &layout)?;
        self.carried(snapshot, body, layout, &links)
    }

    /// Explicit replacement when an operation has no verified history.
    /// Object identity remains, but subentity references are not guessed.
    pub fn replace_unverified(&self, revision: u64, body: Body) -> Result<Self> {
        let snapshot = self.next_snapshot(revision)?;
        let layout = native_topology(&body)?.layout;
        let links = if self.body.same_shape(&body) { identity_links(&self.layout)? } else { Successors::default() };
        self.carried(snapshot, body, layout, &links)
    }

    /// A scene can keep this tombstone when deleting the whole object. It
    /// intentionally cannot restore or redirect the deleted object's names.
    pub fn retire(self, revision: u64) -> Result<RetiredObject> {
        let snapshot = self.next_snapshot(revision)?;
        Ok(RetiredObject { snapshot, names: self.records.into_keys().collect() })
    }

    /// Save geometry and its reference table together, using the existing
    /// native codec. This is an opt-in object payload for the document codec,
    /// not a new .morph project format or a substitute for object allocation.
    pub fn save(&self) -> Result<Vec<u8>> {
        let native_body = encode_native_body(&self.body)?;
        if native_body.len() > MAX_NATIVE_BYTES {
            return Err(budget("native saved body"));
        }
        // Do not publish a payload that the same native codec cannot restore
        // with identical local addressing. In particular, do not overwrite a
        // previously valid document on a lossy codec round trip.
        let decoded = decode_native_body(&native_body)?;
        if native_topology(&decoded)?.layout != self.layout || encode_native_body(&decoded)? != native_body {
            return Err(invalid("native body or local index order changed on save"));
        }
        let saved = Saved {
            version: VERSION,
            snapshot: self.snapshot,
            native_body,
            layout: self.layout.clone(),
            records: self.records.iter().map(|(&name, resolution)| Record { name, resolution: resolution.clone() }).collect(),
        };
        let bytes = serde_json::to_vec(&saved).map_err(|_| invalid("cannot encode reference payload"))?;
        if bytes.len() > MAX_SAVE_BYTES {
            return Err(budget("saved reference payload"));
        }
        Ok(bytes)
    }

    /// Restore the saved body and names together. Reject changed native bytes
    /// or local traversal order; never apply old indices to a re-evaluated body.
    pub fn load(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_SAVE_BYTES {
            return Err(budget("saved reference payload"));
        }
        let saved: Saved = serde_json::from_slice(bytes).map_err(|_| invalid("invalid reference payload"))?;
        saved.snapshot.validate()?;
        if saved.version != VERSION || saved.native_body.len() > MAX_NATIVE_BYTES || saved.records.len() > MAX_REFERENCES {
            return Err(invalid("reference payload version or size"));
        }
        let body = decode_native_body(&saved.native_body)?;
        let layout = native_topology(&body)?.layout;
        if layout != saved.layout || encode_native_body(&body)? != saved.native_body {
            return Err(invalid("native body or local index order changed on reload"));
        }
        let mut records = BTreeMap::new();
        let mut canonical = BTreeMap::new();
        let mut previous = None;
        let mut candidates = 0usize;
        for Record { name, resolution } in saved.records {
            if name.birth.object != saved.snapshot.object
                || name.birth.revision == 0
                || name.birth.revision > saved.snapshot.revision
                || !name.entity.within_budget()
                || previous.is_some_and(|p| p >= name)
            {
                return Err(invalid("reference birth or order"));
            }
            if name.birth == saved.snapshot && resolution != Resolution::Resolved(name.entity) {
                return Err(invalid("current revision name does not match its birth address"));
            }
            if name.entity == Entity::Object && resolution != Resolution::Resolved(Entity::Object) {
                return Err(invalid("live object identity is not resolved"));
            }
            let valid = |entity: Entity| name.entity.same_kind(entity) && layout.contains(entity);
            match &resolution {
                Resolution::Resolved(entity) if valid(*entity) => {
                    canonical.entry(*entity).or_insert(name);
                }
                Resolution::Merged(entity) if valid(*entity) => {}
                Resolution::Ambiguous(entities)
                    if !entities.is_empty() && entities.windows(2).all(|pair| pair[0] < pair[1]) && entities.iter().copied().all(valid) =>
                {
                    candidates = candidates.saturating_add(entities.len());
                    if candidates > MAX_LINKS {
                        return Err(budget("saved candidate count"));
                    }
                }
                Resolution::Deleted | Resolution::Unverified => {}
                _ => return Err(invalid("invalid reference target")),
            }
            previous = Some(name);
            records.insert(name, resolution);
        }
        if !canonical.contains_key(&Entity::Object) {
            return Err(invalid("missing object identity"));
        }
        Ok(Self { snapshot: saved.snapshot, body, layout, records, canonical })
    }
}

/// Explicit tombstone for a deleted object. Document owners must persist their
/// object ID allocator and tombstones and never re-use an object ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetiredObject {
    snapshot: SnapshotId,
    names: Vec<Reference>,
}

impl RetiredObject {
    pub fn snapshot(&self) -> SnapshotId {
        self.snapshot
    }

    pub fn resolve(&self, name: Reference) -> Resolution {
        if name.birth.object == self.snapshot.object && self.names.binary_search(&name).is_ok() {
            Resolution::Deleted
        } else {
            Resolution::Unverified
        }
    }
}

#[cfg(test)]
#[path = "persistent_topology_tests.rs"]
mod tests;
