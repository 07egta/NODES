//! Explicit dynamic-output lifecycle, layered on the existing native graph.
//! The ordered Wire list remains the only live connection authority.
use super::{MAX_EXTRA_OUTPUTS, PortGraph, PortGraphError, PortGraphParts};
use crate::model::NodeId;
use crate::multi_port::{OutputPort, PortRef, Wire, declared_outputs};
use std::collections::{BTreeMap, BTreeSet};

/// A retired identity cannot be assigned to a new port on the same node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DynamicOutputStatus {
    Active,
    Retired,
}

pub type DynamicOutputs = BTreeMap<PortRef, DynamicOutputStatus>;

/// Diagnostic for one successful edit. Wires are the exact removed endpoints
/// in authored order; surviving wires are never rewritten or retargeted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DynamicOutputEdit {
    pub changed: bool,
    pub retired: Vec<PortRef>,
    pub disconnected: Vec<Wire>,
}

pub(super) fn validate_state(parts: &PortGraphParts) -> Result<(), PortGraphError> {
    if parts.dynamic_outputs.len() > MAX_EXTRA_OUTPUTS {
        return Err(PortGraphError::OutputLimit);
    }
    let extra_count = parts
        .extra_outputs
        .values()
        .fold(0usize, |count, ports| count.saturating_add(ports.len()));
    let retired_count = parts
        .dynamic_outputs
        .values()
        .filter(|&&status| status == DynamicOutputStatus::Retired)
        .count();
    if extra_count.saturating_add(retired_count) > MAX_EXTRA_OUTPUTS {
        return Err(PortGraphError::OutputLimit);
    }
    if parts.dynamic_outputs.is_empty() {
        return Ok(());
    }
    let nodes: BTreeMap<_, _> = parts.metadata.nodes.iter().map(|n| (n.id, n)).collect();
    let extras: BTreeSet<_> = parts
        .extra_outputs
        .iter()
        .flat_map(|(&node, ports)| ports.iter().map(move |port| endpoint(node, port.id)))
        .collect();
    for (&source, &status) in &parts.dynamic_outputs {
        let node = nodes
            .get(&source.node)
            .ok_or(PortGraphError::UnknownNode(source.node))?;
        if declared_outputs(node.kind)
            .iter()
            .any(|port| port.id == source.port)
        {
            return Err(PortGraphError::FixedOutput(source));
        }
        match (status, extras.contains(&source)) {
            (DynamicOutputStatus::Active, true) | (DynamicOutputStatus::Retired, false) => {}
            (DynamicOutputStatus::Active, false) => {
                return Err(PortGraphError::InvalidDynamicOutput(source));
            }
            (DynamicOutputStatus::Retired, true) => {
                return Err(PortGraphError::RetiredOutput(source));
            }
        }
    }
    for wire in &parts.wires {
        if parts.dynamic_outputs.get(&wire.from) == Some(&DynamicOutputStatus::Retired) {
            return Err(PortGraphError::RetiredOutput(wire.from));
        }
    }
    Ok(())
}

fn endpoint(node: NodeId, port: u32) -> PortRef {
    PortRef { node, port }
}

impl PortGraph {
    /// None denotes a non-dynamic identity or an undeclared endpoint.
    pub fn dynamic_output_status(&self, source: PortRef) -> Option<DynamicOutputStatus> {
        self.parts.dynamic_outputs.get(&source).copied()
    }

    /// Return the lowest unused non-primary identity without allocating by ID
    /// magnitude. This is a suggestion, not a reservation: the edit validates
    /// it again. Component owners may instead supply their own fresh IDs.
    pub fn next_dynamic_output_id(&self, node: NodeId) -> Result<u32, PortGraphError> {
        let declared = self.outputs(node)?;
        if self.remaining_output_slots() == 0 {
            return Err(PortGraphError::OutputLimit);
        }
        let mut reserved: BTreeSet<_> = declared.iter().map(|port| port.id).collect();
        reserved.extend(
            self.parts
                .dynamic_outputs
                .keys()
                .filter(|source| source.node == node)
                .map(|source| source.port),
        );
        let mut candidate = 1;
        for id in reserved {
            if id > candidate {
                break;
            }
            if id == candidate {
                candidate = candidate
                    .checked_add(1)
                    .ok_or(PortGraphError::OutputLimit)?;
            }
        }
        Ok(candidate)
    }

    pub(super) fn is_retired_output(&self, source: PortRef) -> bool {
        self.dynamic_output_status(source) == Some(DynamicOutputStatus::Retired)
    }

    pub(super) fn remaining_output_slots(&self) -> usize {
        let active: usize = self.extra_outputs().values().map(Vec::len).sum();
        let retired = self
            .parts
            .dynamic_outputs
            .values()
            .filter(|&&status| status == DynamicOutputStatus::Retired)
            .count();
        MAX_EXTRA_OUTPUTS - active - retired
    }

    pub(super) fn reject_retired_declarations(
        &self,
        node: NodeId,
        ports: &[OutputPort],
    ) -> Result<(), PortGraphError> {
        for port in ports {
            let source = endpoint(node, port.id);
            if self.is_retired_output(source) {
                return Err(PortGraphError::RetiredOutput(source));
            }
        }
        Ok(())
    }

    /// Edit one node's complete extra-output declaration sequence. Only
    /// identities introduced through this method are dynamic. Existing fixed
    /// extras must retain their descriptors; built-in IDs remain reserved.
    /// Removing a connected output requires its exact old outgoing Wire list
    /// in global authored order. A stale confirmation returns the current
    /// affected wires and does not mutate anything. Re-adding a logical slot
    /// requires a fresh ID; labels and display positions never identify wires.
    ///
    /// Active and retired identities share the existing graph-wide extra
    /// output budget. Removing an output does not free its lifetime ID budget.
    pub fn edit_dynamic_outputs(
        &mut self,
        node: NodeId,
        expected: &[OutputPort],
        next: &[OutputPort],
        expected_disconnections: &[Wire],
    ) -> Result<DynamicOutputEdit, PortGraphError> {
        let authored = self
            .metadata()
            .node(node)
            .ok_or(PortGraphError::UnknownNode(node))?;
        let old = self
            .extra_outputs()
            .get(&node)
            .map_or(&[][..], Vec::as_slice);
        if old != expected {
            return Err(PortGraphError::StaleOutputs);
        }
        if next.len() > self.remaining_output_slots() + old.len() {
            return Err(PortGraphError::OutputLimit);
        }
        let fixed: BTreeSet<_> = declared_outputs(authored.kind)
            .iter()
            .map(|port| port.id)
            .collect();
        let old_by_id: BTreeMap<_, _> = old.iter().map(|port| (port.id, port)).collect();
        let mut next_by_id = BTreeMap::new();
        let mut added = 0usize;
        for port in next {
            let source = endpoint(node, port.id);
            if fixed.contains(&port.id) {
                return Err(PortGraphError::FixedOutput(source));
            }
            if self.is_retired_output(source) {
                return Err(PortGraphError::RetiredOutput(source));
            }
            if next_by_id.insert(port.id, port).is_some() {
                return Err(PortGraphError::DuplicateOutput(source));
            }
            if let Some(previous) = old_by_id.get(&port.id) {
                if previous.kind != port.kind {
                    return Err(PortGraphError::OutputTypeChanged(source));
                }
                if self.dynamic_output_status(source).is_none() && *previous != port {
                    return Err(PortGraphError::FixedOutput(source));
                }
            } else {
                added += 1;
            }
        }
        if added > self.remaining_output_slots() {
            return Err(PortGraphError::OutputLimit);
        }
        let mut retired = Vec::new();
        for port in old {
            if !next_by_id.contains_key(&port.id) {
                let source = endpoint(node, port.id);
                if self.dynamic_output_status(source) != Some(DynamicOutputStatus::Active) {
                    return Err(PortGraphError::FixedOutput(source));
                }
                retired.push(source);
            }
        }
        let removed: BTreeSet<_> = retired.iter().copied().collect();
        let disconnected: Vec<_> = self
            .wires()
            .iter()
            .filter(|wire| removed.contains(&wire.from))
            .cloned()
            .collect();
        if disconnected != expected_disconnections {
            return Err(PortGraphError::StaleRemovedWires(disconnected));
        }
        if old == next {
            return Ok(DynamicOutputEdit::default());
        }

        let mut candidate = self.parts.clone();
        for source in &retired {
            candidate
                .dynamic_outputs
                .insert(*source, DynamicOutputStatus::Retired);
        }
        for port in next {
            if !old_by_id.contains_key(&port.id) {
                candidate
                    .dynamic_outputs
                    .insert(endpoint(node, port.id), DynamicOutputStatus::Active);
            }
        }
        if next.is_empty() {
            candidate.extra_outputs.remove(&node);
        } else {
            candidate.extra_outputs.insert(node, next.to_vec());
        }
        candidate.wires.retain(|wire| !removed.contains(&wire.from));
        *self = Self::from_parts(candidate)?;
        Ok(DynamicOutputEdit {
            changed: true,
            retired,
            disconnected,
        })
    }
}
