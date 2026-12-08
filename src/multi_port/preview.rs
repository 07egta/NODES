//! Session-local presentation contract for the existing tagged PortSession.
//! No renderer IDs, graph mutations, or persistent CAD objects are invented here.
use super::session::{PortEditLease, PortSession};
use super::{PRIMARY_PORT, PortEvaluation, PortRef, declared_outputs};
use crate::model::{MAX_TOTAL_WEIGHT, NodeKind, Tree, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PortStyle {
    /// None inherits the node flag. Some(true) cannot override a hidden node.
    pub visible: Option<bool>,
    pub color: Option<[u8; 4]>,
}

pub struct PreviewRequest {
    lease: PortEditLease,
    epoch: Arc<()>,
    ports: BTreeSet<PortRef>,
}

impl PreviewRequest {
    pub fn ports(&self) -> Vec<PortRef> {
        self.ports.iter().copied().collect()
    }
}

/// A renderer must retain this token with the exact primitive owner, never
/// reconstruct it from the ordinal of a row, output or wire.
#[derive(Clone)]
pub struct PickToken {
    endpoint: PortRef,
    frame: Arc<()>,
}

impl PickToken {
    pub fn endpoint(&self) -> PortRef {
        self.endpoint
    }
}

pub struct PreviewRow<'a> {
    pub token: PickToken,
    pub tree: &'a Tree,
    pub color: Option<[u8; 4]>,
    pub selected: bool,
    pub pinned: bool,
}

/// An explicit, borrowed geometry slot for a future CAD API adapter.
/// This does not create or refresh a CAD object.
pub struct BakeTarget<'a> {
    pub endpoint: PortRef,
    pub path: Vec<u32>,
    pub index: usize,
    pub value: &'a Value,
    pub color: Option<[u8; 4]>,
}

pub struct PortPreview {
    session: PortSession,
    request: Arc<()>,
    frame: Arc<()>,
    live: BTreeMap<PortRef, Arc<Tree>>,
    pins: BTreeMap<PortRef, Arc<Tree>>,
    styles: BTreeMap<PortRef, PortStyle>,
    selected: BTreeSet<PortRef>,
}

fn geometry(value: &Value) -> bool {
    !matches!(value, Value::Number(_) | Value::Gcode(_))
}

fn has_geometry(tree: &Tree) -> bool {
    tree.branches.values().flatten().any(geometry)
}

impl PortPreview {
    pub fn new(session: PortSession) -> Self {
        Self {
            session,
            request: Arc::new(()),
            frame: Arc::new(()),
            live: BTreeMap::new(),
            pins: BTreeMap::new(),
            styles: BTreeMap::new(),
            selected: BTreeSet::new(),
        }
    }

    pub fn session(&self) -> &PortSession {
        &self.session
    }

    pub fn reopen(&mut self, bytes: &[u8]) -> Result<(), String> {
        *self = Self::new(PortSession::open_tagged(bytes)?);
        Ok(())
    }

    fn declared(&self, endpoint: PortRef) -> bool {
        self.session
            .document()
            .project
            .graph
            .node(endpoint.node)
            .is_some_and(|node| {
                // Dispatch Result is a legacy side-selector alias, not a
                // third independent output. An already baked legacy Dispatch
                // has only its primary result available.
                if node.kind == NodeKind::SetDispatch {
                    if node.baked.is_some() {
                        return endpoint.port == PRIMARY_PORT;
                    }
                    if endpoint.port == PRIMARY_PORT {
                        return false;
                    }
                }
                declared_outputs(node.kind)
                    .iter()
                    .any(|port| port.id == endpoint.port)
            })
    }

    fn check(&self, endpoint: PortRef) -> Result<(), String> {
        if self.declared(endpoint) {
            Ok(())
        } else {
            Err("unknown or compatibility-only output".into())
        }
    }

    fn invalidate_frame(&mut self) {
        self.frame = Arc::new(());
    }

    fn invalidate_live(&mut self) {
        self.request = Arc::new(());
        self.live.clear();
        self.selected.clear();
        self.invalidate_frame();
    }

    /// Only wire edits are exposed; the existing session owns validation,
    /// history and exact compare-and-replace. No-op edits keep the frame.
    pub fn replace_wire(
        &mut self,
        expected: Option<PortRef>,
        next: Option<PortRef>,
        to: crate::model::NodeId,
        input: &str,
    ) -> Result<bool, String> {
        let lease = self.session.lease();
        let changed = self
            .session
            .replace_input_wire(&lease, expected, next, to, input)?;
        if changed {
            self.invalidate_live();
        }
        Ok(changed)
    }

    pub fn undo(&mut self) -> Result<bool, String> {
        let changed = self.session.undo()?;
        if changed {
            self.invalidate_live();
        }
        Ok(changed)
    }

    pub fn redo(&mut self) -> Result<bool, String> {
        let changed = self.session.redo()?;
        if changed {
            self.invalidate_live();
        }
        Ok(changed)
    }

    /// Explicit demands include unconnected outputs; output order is irrelevant.
    /// The caller evaluates this request against session().document().
    pub fn begin(&mut self, endpoints: &[PortRef]) -> Result<PreviewRequest, String> {
        for &endpoint in endpoints {
            self.check(endpoint)?;
        }
        self.invalidate_live();
        Ok(PreviewRequest {
            lease: self.session.lease(),
            epoch: self.request.clone(),
            ports: endpoints.iter().copied().collect(),
        })
    }

    /// Only the most recent non-cancelled request may publish. Extra evaluator
    /// outputs (upstream nodes, wired consumers, legacy aliases) are ignored.
    pub fn publish(
        &mut self,
        ticket: PreviewRequest,
        mut result: PortEvaluation,
    ) -> Result<(), String> {
        if result.cancelled
            || !Arc::ptr_eq(&self.request, &ticket.epoch)
            || !self.session.lease_is_current(&ticket.lease)
        {
            return Err("cancelled or stale preview request".into());
        }
        self.live = ticket
            .ports
            .into_iter()
            .filter_map(|endpoint| {
                let tree = result.outputs.remove(&endpoint)?.ok()?;
                Some((endpoint, Arc::new(tree)))
            })
            .collect();
        self.selected.clear();
        self.invalidate_frame();
        Ok(())
    }

    pub fn style(&self, endpoint: PortRef) -> PortStyle {
        self.styles.get(&endpoint).copied().unwrap_or_default()
    }

    pub fn set_style(&mut self, endpoint: PortRef, style: PortStyle) -> Result<(), String> {
        self.check(endpoint)?;
        if style == PortStyle::default() {
            self.styles.remove(&endpoint);
        } else {
            self.styles.insert(endpoint, style);
        }
        if self.display(endpoint).is_none() {
            self.selected.remove(&endpoint);
        }
        self.invalidate_frame();
        Ok(())
    }

    fn display(&self, endpoint: PortRef) -> Option<&Tree> {
        let node = self.session.document().project.graph.node(endpoint.node)?;
        if !self.declared(endpoint)
            || node.off
            || !node.preview
            || self.style(endpoint).visible == Some(false)
        {
            return None;
        }
        let tree = self
            .pins
            .get(&endpoint)
            .or_else(|| self.live.get(&endpoint))?;
        has_geometry(tree).then_some(tree.as_ref())
    }

    pub fn rows(&self) -> Vec<PreviewRow<'_>> {
        let endpoints: BTreeSet<_> = self.live.keys().chain(self.pins.keys()).copied().collect();
        endpoints
            .into_iter()
            .filter_map(|endpoint| {
                let tree = self.display(endpoint)?;
                Some(PreviewRow {
                    token: PickToken {
                        endpoint,
                        frame: self.frame.clone(),
                    },
                    tree,
                    color: self.style(endpoint).color,
                    selected: self.selected.contains(&endpoint),
                    pinned: self.pins.contains_key(&endpoint),
                })
            })
            .collect()
    }

    fn check_pick(&self, token: &PickToken) -> Result<(), String> {
        if !Arc::ptr_eq(&self.frame, &token.frame) || self.display(token.endpoint).is_none() {
            return Err("stale or invisible preview pick".into());
        }
        Ok(())
    }

    pub fn select(&mut self, token: &PickToken, selected: bool) -> Result<(), String> {
        self.check_pick(token)?;
        if selected {
            self.selected.insert(token.endpoint);
        } else {
            self.selected.remove(&token.endpoint);
        }
        Ok(())
    }

    /// Hold the last visible geometry for display, not for model evaluation.
    /// It cannot silently become an export or Bake target.
    pub fn pin(&mut self, token: &PickToken) -> Result<(), String> {
        self.check_pick(token)?;
        let endpoint = token.endpoint;
        if self.pins.contains_key(&endpoint) {
            return Ok(());
        }
        let tree = self.live.get(&endpoint).ok_or("missing live result")?;
        let weight = self.pins.values().fold(tree.weight(), |sum, value| {
            sum.saturating_add(value.weight())
        });
        if weight > MAX_TOTAL_WEIGHT {
            return Err("pinned preview budget exceeded".into());
        }
        self.pins.insert(endpoint, tree.clone());
        self.selected.remove(&endpoint);
        self.invalidate_frame();
        Ok(())
    }

    pub fn unpin(&mut self, endpoint: PortRef) -> Result<(), String> {
        self.check(endpoint)?;
        if self.pins.remove(&endpoint).is_some() {
            self.selected.remove(&endpoint);
            self.invalidate_frame();
        }
        Ok(())
    }

    fn live_target(&self, endpoint: PortRef) -> Result<&Tree, String> {
        if !self.selected.contains(&endpoint)
            || self.pins.contains_key(&endpoint)
            || self.display(endpoint).is_none()
        {
            return Err("select a visible, live output (unpin first)".into());
        }
        self.live
            .get(&endpoint)
            .map(Arc::as_ref)
            .ok_or_else(|| "missing live output".into())
    }

    /// Reject a missing slot, number or toolpath instead of substituting a
    /// neighboring item or the node's primary output.
    pub fn bake_target(
        &self,
        token: &PickToken,
        path: &[u32],
        index: usize,
    ) -> Result<BakeTarget<'_>, String> {
        self.check_pick(token)?;
        let endpoint = token.endpoint;
        let value = self
            .live_target(endpoint)?
            .branches
            .get(path)
            .and_then(|items| items.get(index))
            .filter(|value| geometry(value))
            .ok_or("missing or non-geometric Bake slot")?;
        Ok(BakeTarget {
            endpoint,
            path: path.to_vec(),
            index,
            value,
            color: self.style(endpoint).color,
        })
    }

    /// Collect explicitly selected live outputs. Mixed numeric/geometry trees
    /// are rejected atomically rather than silently dropping items.
    pub fn export_trees(&self) -> Result<Vec<Tree>, String> {
        if self.selected.is_empty() {
            return Err("select an output to export".into());
        }
        self.selected
            .iter()
            .map(|&endpoint| {
                let tree = self.live_target(endpoint)?;
                if !tree.branches.values().flatten().all(geometry) {
                    return Err("selected output contains non-geometric data".into());
                }
                Ok(tree.clone())
            })
            .collect()
    }
}
