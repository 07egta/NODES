//! Session-local CAD block definitions and placements.
//!
//! Definitions own local-space geometry once, using the existing Arc-backed Value
//! variants. Instances hold only an ID and an affine placement. Expansion returns
//! exact local geometry with composed transforms, not tessellated or baked copies.
//! The document/scene adapter owns object IDs, persistence, undo and rendering.

use crate::model::{Tree, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_DEFINITIONS: usize = 16_384;
pub const MAX_INSTANCES: usize = 262_144;
pub const MAX_DEFINITION_MEMBERS: usize = 16_384;
pub const MAX_TOTAL_MEMBERS: usize = 262_144;
pub const MAX_EXPANDED_GEOMETRY: usize = 100_000;
const MAX_EXPANSION_STEPS: usize = 1_000_000;
const MAX_EXPANSION_DEPTH: usize = 256;
const MAX_NAME_BYTES: usize = 256;

/// A session-scoped definition handle. The local sequence is not persistent
/// and handles from different BlockStore values are intentionally distinct.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DefinitionId {
    store_id: u64,
    local_id: u64,
}

impl DefinitionId {
    /// Returns the per-store sequence number (not a globally unique or persistent ID).
    pub fn get(self) -> u64 {
        self.local_id
    }
}

/// A session-scoped placement handle, valid only in its originating BlockStore.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InstanceId {
    store_id: u64,
    local_id: u64,
}

impl InstanceId {
    /// Returns the per-store sequence number (not a globally unique or persistent ID).
    pub fn get(self) -> u64 {
        self.local_id
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockError {
    InvalidName,
    DuplicateName,
    MissingDefinition(DefinitionId),
    MissingInstance(InstanceId),
    DefinitionInUse(DefinitionId),
    Cycle(DefinitionId),
    EmptyDefinition,
    UnsupportedGeometry,
    NonFinitePoint,
    NonFiniteTransform,
    Capacity(&'static str),
    ExpansionLimit,
    Cancelled,
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => write!(f, "ブロック名が無効です。"),
            Self::DuplicateName => write!(f, "同名のブロック定義があります。"),
            Self::MissingDefinition(id) => write!(f, "ブロック定義 {} がありません。", id.get()),
            Self::MissingInstance(id) => write!(f, "インスタンス {} がありません。", id.get()),
            Self::DefinitionInUse(id) => write!(f, "ブロック定義 {} は使用中です。", id.get()),
            Self::Cycle(id) => write!(f, "ブロック定義 {} に循環参照があります。", id.get()),
            Self::EmptyDefinition => write!(f, "ブロック定義に形状または子ブロックが必要です。"),
            Self::UnsupportedGeometry => write!(f, "ブロックに格納できない値です。"),
            Self::NonFinitePoint => write!(f, "点の座標が有限ではありません。"),
            Self::NonFiniteTransform => write!(f, "ブロックの変換が有限ではありません。"),
            Self::Capacity(kind) => write!(f, "ブロック管理の上限を超えました: {kind}"),
            Self::ExpansionLimit => write!(f, "ブロック展開の上限を超えました。"),
            Self::Cancelled => write!(f, "ブロック操作を停止しました。"),
        }
    }
}

impl std::error::Error for BlockError {}

type Result<T> = std::result::Result<T, BlockError>;

/// Row-major 3x4 affine matrix, acting on column-vector points.
/// The implicit last row is [0, 0, 0, 1]. Finite affine placements,
/// including reflections and non-uniform scales, are stored without baking.
/// Singular finite placements are represented too; a materializer may reject them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockTransform([[f64; 4]; 3]);

impl Default for BlockTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl BlockTransform {
    pub const IDENTITY: Self = Self([[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]]);

    pub fn new(rows: [[f64; 4]; 3]) -> Result<Self> {
        if rows.iter().flatten().all(|v| v.is_finite()) {
            Ok(Self(rows))
        } else {
            Err(BlockError::NonFiniteTransform)
        }
    }

    pub fn translation(offset: [f64; 3]) -> Result<Self> {
        Self::new([
            [1., 0., 0., offset[0]],
            [0., 1., 0., offset[1]],
            [0., 0., 1., offset[2]],
        ])
    }

    pub fn rows(self) -> [[f64; 4]; 3] {
        self.0
    }

    /// Parent * child: apply the child's local placement first.
    /// Intermediate overflow is reported, never silently stored.
    pub fn compose(self, child: Self) -> Result<Self> {
        Self::new(std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                self.0[i][0] * child.0[0][j]
                    + self.0[i][1] * child.0[1][j]
                    + self.0[i][2] * child.0[2][j]
                    + if j == 3 { self.0[i][3] } else { 0. }
            })
        }))
    }

    pub fn apply_point(self, point: [f64; 3]) -> Result<[f64; 3]> {
        if !point.iter().all(|v| v.is_finite()) {
            return Err(BlockError::NonFinitePoint);
        }
        let result = self
            .0
            .map(|row| row[0] * point[0] + row[1] * point[1] + row[2] * point[2] + row[3]);
        if result.iter().all(|v| v.is_finite()) {
            Ok(result)
        } else {
            Err(BlockError::NonFiniteTransform)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlockMember {
    Geometry {
        value: Value,
        transform: BlockTransform,
    },
    Instance {
        definition: DefinitionId,
        transform: BlockTransform,
    },
}

impl BlockMember {
    pub fn geometry(value: Value) -> Self {
        Self::Geometry {
            value,
            transform: BlockTransform::IDENTITY,
        }
    }
}

#[derive(Debug)]
pub struct BlockDefinition {
    name: String,
    members: Vec<BlockMember>,
}

impl BlockDefinition {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn members(&self) -> &[BlockMember] {
        &self.members
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockInstance {
    pub definition: DefinitionId,
    pub transform: BlockTransform,
}

/// Independent placement descriptor after recursive explosion. Value clones
/// share their underlying geometry. A scene can assign fresh object IDs and
/// perform copy-on-write editing or invoke its existing exact transform commands.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedGeometry {
    pub value: Value,
    pub transform: BlockTransform,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NestedUse {
    pub parent: DefinitionId,
    pub member_index: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct BlockUsage {
    pub direct_instances: Vec<InstanceId>,
    /// Every direct occurrence, even if a parent references the target twice.
    pub nested_uses: Vec<NestedUse>,
    /// All top-level placements affected by changing the definition (including direct).
    pub affected_instances: Vec<InstanceId>,
}

/// An independent store per scene/session. IDs are not recycled within this store.
/// The private namespace rejects handles accidentally passed from another store.
/// No implicit references to live graph nodes, no serialization, no GPU allocation.
static NEXT_BLOCK_STORE_ID: AtomicU64 = AtomicU64::new(1);

fn allocate_block_store_id() -> u64 {
    let mut current = NEXT_BLOCK_STORE_ID.load(Ordering::Relaxed);
    loop {
        let next = current
            .checked_add(1)
            .expect("BlockStore session namespace exhausted");
        match NEXT_BLOCK_STORE_ID.compare_exchange_weak(
            current,
            next,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return current,
            Err(actual) => current = actual,
        }
    }
}

#[derive(Debug)]
pub struct BlockStore {
    store_id: u64,
    definitions: BTreeMap<DefinitionId, BlockDefinition>,
    names: BTreeMap<String, DefinitionId>,
    instances: BTreeMap<InstanceId, BlockInstance>,
    next_definition: u64,
    next_instance: u64,
    total_members: usize,
}

impl Default for BlockStore {
    fn default() -> Self {
        Self {
            store_id: allocate_block_store_id(),
            definitions: BTreeMap::new(),
            names: BTreeMap::new(),
            instances: BTreeMap::new(),
            next_definition: 0,
            next_instance: 0,
            total_members: 0,
        }
    }
}

fn check_cancel(cancel: &dyn Fn() -> bool) -> Result<()> {
    if cancel() {
        Err(BlockError::Cancelled)
    } else {
        Ok(())
    }
}

fn name_key(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.len() > MAX_NAME_BYTES || name.chars().any(char::is_control) {
        return Err(BlockError::InvalidName);
    }
    // Unicode lowercase, not locale-sensitive or Unicode normalization.
    Ok(name.to_lowercase())
}

impl BlockStore {
    pub fn definition(&self, id: DefinitionId) -> Option<&BlockDefinition> {
        self.definitions.get(&id)
    }

    pub fn find_definition(&self, name: &str) -> Option<DefinitionId> {
        self.names.get(&name_key(name).ok()?).copied()
    }

    pub fn definitions(&self) -> impl Iterator<Item = (DefinitionId, &BlockDefinition)> {
        self.definitions
            .iter()
            .map(|(&id, definition)| (id, definition))
    }

    pub fn instance(&self, id: InstanceId) -> Option<BlockInstance> {
        self.instances.get(&id).copied()
    }

    pub fn instances(&self) -> impl Iterator<Item = (InstanceId, BlockInstance)> + '_ {
        self.instances.iter().map(|(&id, &instance)| (id, instance))
    }

    pub fn total_members(&self) -> usize {
        self.total_members
    }

    fn require_definition(&self, id: DefinitionId) -> Result<&BlockDefinition> {
        self.definition(id).ok_or(BlockError::MissingDefinition(id))
    }

    fn require_instance(&self, id: InstanceId) -> Result<BlockInstance> {
        self.instance(id).ok_or(BlockError::MissingInstance(id))
    }

    /// Validate only new edges: the existing store is a DAG by construction,
    /// so any new cycle must reach the edited definition. Iterative traversal
    /// visits each reachable definition once, even with shared descendants.
    fn validate_members(
        &self,
        id: DefinitionId,
        members: &[BlockMember],
        old_len: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        check_cancel(cancel)?;
        if members.is_empty() {
            return Err(BlockError::EmptyDefinition);
        }
        if members.len() > MAX_DEFINITION_MEMBERS
            || self.total_members - old_len + members.len() > MAX_TOTAL_MEMBERS
        {
            return Err(BlockError::Capacity("members"));
        }
        let mut seen = BTreeSet::new();
        let mut pending = Vec::new();
        for member in members {
            check_cancel(cancel)?;
            match member {
                BlockMember::Geometry { value, .. } => match value {
                    Value::Number(_) | Value::Gcode(_) => {
                        return Err(BlockError::UnsupportedGeometry);
                    }
                    Value::Point(p) if !p.iter().all(|v| v.is_finite()) => {
                        return Err(BlockError::NonFinitePoint);
                    }
                    _ => {}
                },
                BlockMember::Instance { definition, .. } => {
                    if seen.insert(*definition) {
                        pending.push(*definition);
                    }
                }
            }
        }
        while let Some(current) = pending.pop() {
            check_cancel(cancel)?;
            if current == id {
                return Err(BlockError::Cycle(id));
            }
            for member in self.require_definition(current)?.members() {
                check_cancel(cancel)?;
                if let BlockMember::Instance { definition, .. } = member
                    && seen.insert(*definition)
                {
                    pending.push(*definition);
                }
            }
        }
        check_cancel(cancel)
    }

    pub fn define(
        &mut self,
        name: &str,
        members: Vec<BlockMember>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<DefinitionId> {
        let key = name_key(name)?;
        if self.names.contains_key(&key) {
            return Err(BlockError::DuplicateName);
        }
        if self.definitions.len() >= MAX_DEFINITIONS {
            return Err(BlockError::Capacity("definitions"));
        }
        let id = DefinitionId {
            store_id: self.store_id,
            local_id: self.next_definition,
        };
        let next = self
            .next_definition
            .checked_add(1)
            .ok_or(BlockError::Capacity("definition IDs"))?;
        self.validate_members(id, &members, 0, cancel)?;
        self.total_members += members.len();
        self.definitions.insert(
            id,
            BlockDefinition {
                name: name.trim().to_owned(),
                members,
            },
        );
        self.names.insert(key, id);
        self.next_definition = next;
        Ok(id)
    }

    /// Explicitly snapshot graph output in deterministic branch/item order.
    /// Paths are not object IDs and are intentionally not stored. Arc-backed
    /// geometry is shared with the source; no live graph reference is retained.
    pub fn define_from_tree(
        &mut self,
        name: &str,
        tree: &Tree,
        cancel: &dyn Fn() -> bool,
    ) -> Result<DefinitionId> {
        let mut members = Vec::new();
        for value in tree.branches.values().flatten() {
            check_cancel(cancel)?;
            if members.len() >= MAX_DEFINITION_MEMBERS {
                return Err(BlockError::Capacity("members"));
            }
            members.push(BlockMember::geometry(value.clone()));
        }
        self.define(name, members, cancel)
    }

    /// Every existing placement sees the new members via the same definition ID.
    /// Rejection leaves the original definition and all placements untouched.
    pub fn replace_members(
        &mut self,
        id: DefinitionId,
        members: Vec<BlockMember>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        let old_len = self.require_definition(id)?.members.len();
        self.validate_members(id, &members, old_len, cancel)?;
        let definition = self
            .definitions
            .get_mut(&id)
            .ok_or(BlockError::MissingDefinition(id))?;
        self.total_members = self.total_members - old_len + members.len();
        definition.members = members;
        Ok(())
    }

    pub fn rename(&mut self, id: DefinitionId, name: &str) -> Result<()> {
        let key = name_key(name)?;
        let old_key = name_key(self.require_definition(id)?.name())?;
        if self.names.get(&key).is_some_and(|&other| other != id) {
            return Err(BlockError::DuplicateName);
        }
        let definition = self
            .definitions
            .get_mut(&id)
            .ok_or(BlockError::MissingDefinition(id))?;
        definition.name = name.trim().to_owned();
        self.names.remove(&old_key);
        self.names.insert(key, id);
        Ok(())
    }

    pub fn insert_instance(
        &mut self,
        definition: DefinitionId,
        transform: BlockTransform,
    ) -> Result<InstanceId> {
        self.require_definition(definition)?;
        if self.instances.len() >= MAX_INSTANCES {
            return Err(BlockError::Capacity("instances"));
        }
        let id = InstanceId {
            store_id: self.store_id,
            local_id: self.next_instance,
        };
        let next = self
            .next_instance
            .checked_add(1)
            .ok_or(BlockError::Capacity("instance IDs"))?;
        self.instances.insert(
            id,
            BlockInstance {
                definition,
                transform,
            },
        );
        self.next_instance = next;
        Ok(id)
    }

    /// Duplicate the placement only. Both IDs share the same definition and
    /// geometry, but their transforms and future retargets are independent.
    pub fn duplicate_instance(&mut self, id: InstanceId) -> Result<InstanceId> {
        let instance = self.require_instance(id)?;
        self.insert_instance(instance.definition, instance.transform)
    }

    pub fn set_transform(&mut self, id: InstanceId, transform: BlockTransform) -> Result<()> {
        self.instances
            .get_mut(&id)
            .ok_or(BlockError::MissingInstance(id))?
            .transform = transform;
        Ok(())
    }

    pub fn retarget(&mut self, id: InstanceId, definition: DefinitionId) -> Result<()> {
        self.require_definition(definition)?;
        self.instances
            .get_mut(&id)
            .ok_or(BlockError::MissingInstance(id))?
            .definition = definition;
        Ok(())
    }

    pub fn remove_instance(&mut self, id: InstanceId) -> Result<BlockInstance> {
        self.instances
            .remove(&id)
            .ok_or(BlockError::MissingInstance(id))
    }

    /// Build the reverse dependency index once per query. No expansion of
    /// repeated geometry is necessary; results are deterministic by ID/order.
    pub fn usage(&self, id: DefinitionId, cancel: &dyn Fn() -> bool) -> Result<BlockUsage> {
        self.require_definition(id)?;
        check_cancel(cancel)?;
        let mut result = BlockUsage::default();
        let mut parents: BTreeMap<DefinitionId, BTreeSet<DefinitionId>> = BTreeMap::new();
        for (&owner, definition) in &self.definitions {
            for (member_index, member) in definition.members.iter().enumerate() {
                check_cancel(cancel)?;
                if let BlockMember::Instance { definition, .. } = member {
                    parents.entry(*definition).or_default().insert(owner);
                    if *definition == id {
                        result.nested_uses.push(NestedUse {
                            parent: owner,
                            member_index,
                        });
                    }
                }
            }
        }
        let mut ancestors = BTreeSet::from([id]);
        let mut pending = vec![id];
        while let Some(current) = pending.pop() {
            check_cancel(cancel)?;
            if let Some(users) = parents.get(&current) {
                for &owner in users {
                    check_cancel(cancel)?;
                    if ancestors.insert(owner) {
                        pending.push(owner);
                    }
                }
            }
        }
        for (&instance_id, instance) in &self.instances {
            check_cancel(cancel)?;
            if instance.definition == id {
                result.direct_instances.push(instance_id);
            }
            if ancestors.contains(&instance.definition) {
                result.affected_instances.push(instance_id);
            }
        }
        check_cancel(cancel)?;
        Ok(result)
    }

    /// A referenced definition cannot be deleted, even if its parent has no placements.
    pub fn remove_definition(&mut self, id: DefinitionId, cancel: &dyn Fn() -> bool) -> Result<()> {
        let usage = self.usage(id, cancel)?;
        if !usage.direct_instances.is_empty() || !usage.nested_uses.is_empty() {
            return Err(BlockError::DefinitionInUse(id));
        }
        let key = name_key(self.require_definition(id)?.name())?;
        check_cancel(cancel)?;
        let old = self
            .definitions
            .remove(&id)
            .ok_or(BlockError::MissingDefinition(id))?;
        self.names.remove(&key);
        self.total_members -= old.members.len();
        Ok(())
    }

    /// One-level explosion: child blocks stay as references, while every
    /// returned member's transform is now in the instance's parent/world space.
    /// The input is unchanged so a scene can commit the replacement atomically.
    pub fn explode_one(
        &self,
        id: InstanceId,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<BlockMember>> {
        let instance = self.require_instance(id)?;
        let definition = self.require_definition(instance.definition)?;
        let mut result = Vec::with_capacity(definition.members.len());
        for member in &definition.members {
            check_cancel(cancel)?;
            result.push(match member {
                BlockMember::Geometry { value, transform } => BlockMember::Geometry {
                    value: value.clone(),
                    transform: instance.transform.compose(*transform)?,
                },
                BlockMember::Instance {
                    definition,
                    transform,
                } => BlockMember::Instance {
                    definition: *definition,
                    transform: instance.transform.compose(*transform)?,
                },
            });
        }
        check_cancel(cancel)?;
        Ok(result)
    }

    /// Recursive explosion with independent local geometry/placement descriptors.
    /// Order is depth-first/member order. Bounds apply to both output count and
    /// traversal (a shared DAG can otherwise grow exponentially when expanded).
    /// No partial results or mutations on cancellation, overflow or limit failure.
    pub fn explode(
        &self,
        id: InstanceId,
        max_leaves: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<PlacedGeometry>> {
        check_cancel(cancel)?;
        let instance = self.require_instance(id)?;
        let definition = self.require_definition(instance.definition)?;
        let limit = max_leaves.min(MAX_EXPANDED_GEOMETRY);
        let mut result = Vec::new();
        let mut stack = vec![(definition.members.iter(), instance.transform)];
        let mut steps = 0;
        while let Some((members, parent)) = stack.last_mut() {
            check_cancel(cancel)?;
            let Some(member) = members.next() else {
                stack.pop();
                continue;
            };
            steps += 1;
            if steps > MAX_EXPANSION_STEPS {
                return Err(BlockError::ExpansionLimit);
            }
            match member {
                BlockMember::Geometry { value, transform } => {
                    if result.len() >= limit {
                        return Err(BlockError::ExpansionLimit);
                    }
                    let transform = parent.compose(*transform)?;
                    result.push(PlacedGeometry {
                        value: value.clone(),
                        transform,
                    });
                }
                BlockMember::Instance {
                    definition,
                    transform,
                } => {
                    let transform = parent.compose(*transform)?;
                    if stack.len() >= MAX_EXPANSION_DEPTH {
                        return Err(BlockError::ExpansionLimit);
                    }
                    let child = self.require_definition(*definition)?;
                    stack.push((child.members.iter(), transform));
                }
            }
        }
        check_cancel(cancel)?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
