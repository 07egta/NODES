//! Read-only interpretation of a native evaluation snapshot. No second
//! runtime value type or persisted state is introduced.
use super::{Plan, PortEvaluation};
use crate::multi_port::PortRef;
use std::collections::BTreeSet;

/// State visible to a snapshot consumer; error text remains a diagnostic,
/// never a successful value. Null is not representable by the current Tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortObservation<'a> {
    /// Endpoint is not declared by the supplied plan.
    Undeclared,
    /// Successful evaluation did not demand this endpoint, even if cached.
    NotDemanded,
    /// No result was published. On cancellation, dependency membership is
    /// unknown; only explicit root membership is reported.
    Unpublished { explicitly_requested: bool },
    /// A visited, disabled node produced its deliberate empty output.
    Disabled,
    /// Independent output error (including invalid runtime data).
    Error(&'a str),
    /// A successful Tree with no paths.
    EmptyTree,
    /// A successful Tree with one or more paths but no items.
    EmptyBranches { branches: usize },
    /// A successful Tree, possibly with explicit empty sibling branches.
    Data {
        branches: usize,
        empty_branches: usize,
        items: usize,
    },
}

impl PortEvaluation {
    /// Observe an endpoint using the exact immutable plan and root set supplied
    /// to this evaluation. Never use a later edited plan with an old result.
    /// Build the root set once for bulk queries. A cancelled transaction has
    /// no published values, including values from a prior successful cache.
    pub fn observe(
        &self,
        plan: &Plan,
        roots: &BTreeSet<PortRef>,
        endpoint: PortRef,
    ) -> PortObservation<'_> {
        let Some(node) = plan.get(&endpoint.node) else {
            return PortObservation::Undeclared;
        };
        if !node.outputs.contains_key(&endpoint.port) {
            return PortObservation::Undeclared;
        }
        let explicitly_requested = roots.contains(&endpoint);
        if self.cancelled {
            return PortObservation::Unpublished {
                explicitly_requested,
            };
        }
        let Some(result) = self.outputs.get(&endpoint) else {
            return if explicitly_requested {
                PortObservation::Unpublished {
                    explicitly_requested,
                }
            } else {
                PortObservation::NotDemanded
            };
        };
        match result {
            Err(error) => PortObservation::Error(error.as_str()),
            Ok(_) if node.disabled => PortObservation::Disabled,
            Ok(tree) if tree.branches.is_empty() => PortObservation::EmptyTree,
            Ok(tree) => {
                let branches = tree.branches.len();
                let items = tree.item_count();
                if items == 0 {
                    PortObservation::EmptyBranches { branches }
                } else {
                    let empty_branches = tree.branches.values().filter(|v| v.is_empty()).count();
                    PortObservation::Data {
                        branches,
                        empty_branches,
                        items,
                    }
                }
            }
        }
    }
}
