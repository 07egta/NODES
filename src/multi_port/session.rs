//! Editing session for the experimental typed-port project. This is not
//! desktop Undo. Saved snapshots contain authored routes, never gesture leases.
use super::{MAX_PROJECT_BYTES, PortProject, PortRef, declared_outputs, resolve_output};
use crate::model::NodeId;
use std::{collections::VecDeque, sync::Arc};

pub mod wire_batch;

const HISTORY_SNAPSHOTS: usize = 8;
const HISTORY_BYTES: usize = 16 * 1024 * 1024;

struct Epoch;
#[derive(Clone)]
pub struct PortEditLease(Arc<Epoch>);

/// An authored source captured at pointer press, consumed once at release.
pub struct WireGesture {
    lease: PortEditLease,
    from: PortRef,
    origin: Option<(NodeId, String)>,
}

impl WireGesture {
    pub fn is_move(&self) -> bool {
        self.origin.is_some()
    }
}

#[derive(Default)]
struct Snapshots {
    bytes: usize,
    entries: VecDeque<Vec<u8>>,
}
impl Snapshots {
    fn push(&mut self, state: Vec<u8>) {
        self.bytes = self.bytes.saturating_add(state.len());
        self.entries.push_back(state);
        while self.entries.len() > HISTORY_SNAPSHOTS || self.bytes > HISTORY_BYTES {
            if let Some(evicted) = self.entries.pop_front() {
                self.bytes -= evicted.len();
            }
        }
    }
    fn pop(&mut self) -> Option<Vec<u8>> {
        let state = self.entries.pop_back()?;
        self.bytes -= state.len();
        Some(state)
    }
}

pub struct PortSession {
    document: PortProject,
    encoded: Vec<u8>,
    epoch: Arc<Epoch>,
    undo: Snapshots,
    redo: Snapshots,
}
impl PortSession {
    pub fn open(bytes: &[u8]) -> Result<Self, String> {
        Self::from_document(PortProject::decode(bytes)?)
    }

    /// The experimental editor opens only explicitly tagged port graphs.
    pub fn open_tagged(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_PROJECT_BYTES {
            return Err("port graph file exceeds the project byte limit".into());
        }
        let doc = serde_json::from_slice::<PortProject>(bytes).map_err(|e| e.to_string())?;
        Self::from_document(doc)
    }

    fn from_document(document: PortProject) -> Result<Self, String> {
        let encoded = document.encode()?;
        Ok(Self {
            document,
            encoded,
            epoch: Arc::new(Epoch),
            undo: Snapshots::default(),
            redo: Snapshots::default(),
        })
    }

    /// Even reopening byte-identical contents invalidates old gestures.
    pub fn reopen(&mut self, bytes: &[u8]) -> Result<(), String> {
        *self = Self::open(bytes)?;
        Ok(())
    }

    pub fn load_tagged(path: &std::path::Path) -> Result<Self, String> {
        Self::load_tagged_with_cancel(path, &|| false)
    }

    pub fn load_tagged_with_cancel(
        path: &std::path::Path,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        use std::io::{self, Write};
        const STOPPED: &str = "作品の読み込みを停止しました。";
        struct Output<'a> {
            bytes: super::BoundedBytes,
            cancel: &'a dyn Fn() -> bool,
            stopped: bool,
        }
        impl Write for Output<'_> {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                if self.stopped || (self.cancel)() {
                    self.stopped = true;
                    // Interrupted would be retried by write_all. This is a
                    // permanent error for this one unpublished snapshot.
                    return Err(io::Error::other(STOPPED));
                }
                self.bytes.write(data)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let document = PortProject::load_tagged_with_cancel(path, cancel)?;
        let mut output = Output {
            bytes: super::BoundedBytes(Vec::new()),
            cancel,
            stopped: false,
        };
        // Exact owned document was already validated by strict load above.
        // Re-running encode() would start another uncancellable validation.
        let encoded = serde_json::to_writer(&mut output, &document);
        if output.stopped || cancel() {
            return Err(STOPPED.into());
        }
        encoded.map_err(|error| error.to_string())?;
        Ok(Self {
            document,
            encoded: output.bytes.0,
            epoch: Arc::new(Epoch),
            undo: Snapshots::default(),
            redo: Snapshots::default(),
        })
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.entries.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.entries.is_empty()
    }

    pub fn reopen_tagged(&mut self, bytes: &[u8]) -> Result<(), String> {
        *self = Self::open_tagged(bytes)?;
        Ok(())
    }

    pub fn lease_is_current(&self, lease: &PortEditLease) -> bool {
        Arc::ptr_eq(&self.epoch, &lease.0)
    }

    pub fn begin_wire(&self, from: PortRef) -> Result<WireGesture, String> {
        let source = self
            .document
            .project
            .graph
            .node(from.node)
            .ok_or("unknown source node")?;
        resolve_output(declared_outputs(source.kind), from.port)?;
        // A frozen Dispatch stores only its legacy primary result. Keep its
        // declared A/B IDs, but never issue a gesture for unavailable lanes.
        if source.kind == crate::model::NodeKind::SetDispatch
            && source.baked.is_some()
            && from.port != super::PRIMARY_PORT
        {
            return Err("named Dispatch outputs cannot be recovered from one baked output; unbake the node first".into());
        }
        Ok(WireGesture {
            lease: self.lease(),
            from,
            origin: None,
        })
    }

    /// Capture the exact old input and generation before offering move targets.
    pub fn begin_input_wire_move(
        &self,
        to: NodeId,
        input: &str,
        from: PortRef,
    ) -> Result<WireGesture, String> {
        let (key, slot) = self.document.input_wire_slot(to, input)?;
        if slot.map(|i| self.document.wires[i].from) != Some(from) {
            return Err("input wire changed before the edit".into());
        }
        let mut gesture = self.begin_wire(from)?;
        gesture.origin = Some((to, key));
        Ok(gesture)
    }

    pub fn finish_wire(
        &mut self,
        gesture: WireGesture,
        to: NodeId,
        input_key: &str,
    ) -> Result<bool, String> {
        self.finish_wire_inner(&gesture, to, input_key)
    }

    /// Finish a wire and return an existing-wire move only when a failed
    /// destination left its issuing lease and exact original source current.
    /// Creating an ordinary wire still consumes the gesture on failure.
    pub fn finish_wire_with_retry(
        &mut self,
        gesture: WireGesture,
        to: NodeId,
        input_key: &str,
    ) -> (Result<bool, String>, Option<WireGesture>) {
        let result = self.finish_wire_inner(&gesture, to, input_key);
        let retry = result.is_err()
            && self.lease_is_current(&gesture.lease)
            && gesture.origin.as_ref().is_some_and(|(origin, key)| {
                self.document
                    .input_wire_slot(*origin, key)
                    .ok()
                    .and_then(|(_, slot)| slot)
                    .is_some_and(|i| self.document.wires[i].from == gesture.from)
            });
        (result, retry.then_some(gesture))
    }

    fn finish_wire_inner(
        &mut self,
        gesture: &WireGesture,
        to: NodeId,
        input_key: &str,
    ) -> Result<bool, String> {
        if !self.lease_is_current(&gesture.lease) {
            return Err("stale edit session".into());
        }
        if let Some((origin, ref key)) = gesture.origin {
            return self.move_input_wire(
                &gesture.lease,
                gesture.from,
                (origin, key),
                (to, input_key),
            );
        }
        let (key, index) = self.document.input_wire_slot(to, input_key)?;
        let expected = index.map(|i| self.document.wires[i].from);
        self.replace_input_wire(&gesture.lease, expected, Some(gesture.from), to, &key)
    }

    pub fn lease(&self) -> PortEditLease {
        PortEditLease(self.epoch.clone())
    }
    pub fn document(&self) -> &PortProject {
        &self.document
    }
    pub fn encoded(&self) -> &[u8] {
        &self.encoded
    }

    pub fn replace_input_wire(
        &mut self,
        lease: &PortEditLease,
        expected: Option<PortRef>,
        next: Option<PortRef>,
        to: NodeId,
        input: &str,
    ) -> Result<bool, String> {
        if !Arc::ptr_eq(&self.epoch, &lease.0) {
            return Err("stale edit session".into());
        }
        let mut candidate = self.document.clone();
        if !candidate.replace_input_wire(expected, next, to, input)? {
            return Ok(false);
        }
        self.commit_candidate(candidate)?;
        Ok(true)
    }

    /// Move an existing typed wire to an empty input in one Undo step.
    /// Keeps the complete source endpoint and its authored wire position.
    /// An occupied destination or stale origin must never lose a wire.
    pub fn move_input_wire(
        &mut self,
        lease: &PortEditLease,
        from: PortRef,
        origin: (NodeId, &str),
        destination: (NodeId, &str),
    ) -> Result<bool, String> {
        if !self.lease_is_current(lease) {
            return Err("stale edit session".into());
        }
        let (source_key, source_index) = self.document.input_wire_slot(origin.0, origin.1)?;
        let Some(source_index) = source_index.filter(|&i| self.document.wires[i].from == from)
        else {
            return Err("input wire changed before the edit".into());
        };
        let (dest_key, dest_index) = self
            .document
            .input_wire_slot(destination.0, destination.1)?;
        if origin.0 == destination.0 && source_key == dest_key {
            return Ok(false);
        }
        if dest_index.is_some() {
            return Err("cannot move a wire to an occupied input".into());
        }
        let mut candidate = self.document.clone();
        let wire = &mut candidate.wires[source_index];
        wire.to = destination.0;
        wire.input = dest_key;
        self.document.reject_new_node_cycle(&candidate)?;
        self.commit_candidate(candidate)?;
        Ok(true)
    }

    /// Disconnect every wire originating at exactly this authored endpoint.
    /// One validated edit means one Undo step, even for a large fan-out.
    pub fn disconnect_output(
        &mut self,
        lease: &PortEditLease,
        from: PortRef,
    ) -> Result<usize, String> {
        if !self.lease_is_current(lease) {
            return Err("stale edit session".into());
        }
        // Reuse the same declared-output check as an ordinary wire gesture.
        self.begin_wire(from)?;
        let removed = self
            .document
            .wires
            .iter()
            .filter(|wire| wire.from == from)
            .count();
        if removed == 0 {
            return Ok(0);
        }
        let mut candidate = self.document.clone();
        // The typed envelope owns these wires. Keep the order and identity of
        // every unrelated route; validate the whole candidate only once.
        candidate.wires.retain(|wire| wire.from != from);
        self.commit_candidate(candidate)?;
        Ok(removed)
    }

    fn commit_candidate(&mut self, candidate: PortProject) -> Result<(), String> {
        // The byte limit is enforced by encode, after topology validation.
        // Never publish an unsaveable candidate or discard Redo on failure.
        let bytes = candidate.encode()?;
        self.undo.push(std::mem::replace(&mut self.encoded, bytes));
        self.redo = Snapshots::default();
        self.document = candidate;
        self.epoch = Arc::new(Epoch);
        Ok(())
    }

    pub fn undo(&mut self) -> Result<bool, String> {
        Self::restore(
            &mut self.document,
            &mut self.encoded,
            &mut self.epoch,
            &mut self.undo,
            &mut self.redo,
        )
    }
    pub fn redo(&mut self) -> Result<bool, String> {
        Self::restore(
            &mut self.document,
            &mut self.encoded,
            &mut self.epoch,
            &mut self.redo,
            &mut self.undo,
        )
    }
    fn restore(
        document: &mut PortProject,
        encoded: &mut Vec<u8>,
        epoch: &mut Arc<Epoch>,
        from: &mut Snapshots,
        to: &mut Snapshots,
    ) -> Result<bool, String> {
        let Some(bytes) = from.entries.back() else {
            return Ok(false);
        };
        let next = PortProject::decode(bytes)?;
        let state = from.pop().ok_or("missing validated history state")?;
        to.push(std::mem::replace(encoded, state));
        *document = next;
        *epoch = Arc::new(Epoch);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Graph, NodeKind, Value};
    use crate::multi_port::{PortEvaluator, X_PORT, Z_PORT};
    use crate::persistence::Project;

    #[test]
    fn moving_named_dispatch_wire_is_atomic_and_survives_save_reopen() {
        use crate::model::Tree;
        use crate::multi_port::{DISPATCH_A_PORT, DISPATCH_B_PORT};
        use std::collections::BTreeMap;

        let mut graph = Graph::default();
        let list = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let pattern = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let dispatch = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let keep_a = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let old_b = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let new_b = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        for (id, values) in [(list, vec![10., 20., 30.]), (pattern, vec![1., 0., 1.])] {
            graph
                .bake_node(
                    id,
                    &Tree {
                        branches: BTreeMap::from([
                            (vec![2, 3], values.into_iter().map(Value::Number).collect()),
                            (vec![5], vec![]),
                        ]),
                    },
                )
                .unwrap();
        }
        let mut file = PortProject::from_legacy(Project::new("配線の移動", graph)).unwrap();
        let a = PortRef {
            node: dispatch,
            port: DISPATCH_A_PORT,
        };
        let b = PortRef {
            node: dispatch,
            port: DISPATCH_B_PORT,
        };
        file.connect(PortRef::primary(list), dispatch, "list")
            .unwrap();
        file.connect(PortRef::primary(pattern), dispatch, "pattern")
            .unwrap();
        file.connect(b, old_b, "value").unwrap();
        file.connect(a, keep_a, "value").unwrap();

        let mut session = PortSession::open_tagged(&file.encode().unwrap()).unwrap();
        let before = session.encoded().to_vec();
        let lease = session.lease();
        for (endpoint, destination) in [
            (b, (keep_a, "value")),
            (b, (dispatch, "pattern")),
            (b, (new_b, "invalid")),
            (a, (new_b, "value")),
        ] {
            assert!(
                session
                    .move_input_wire(&lease, endpoint, (old_b, "value"), destination)
                    .is_err()
            );
            assert_eq!(session.encoded(), before);
            assert!(session.lease_is_current(&lease));
            assert!(!session.can_undo());
        }
        assert!(
            !session
                .move_input_wire(&lease, b, (old_b, "value"), (old_b, "value"))
                .unwrap()
        );
        assert_eq!(session.encoded(), before);
        assert!(!session.can_undo());
        assert!(
            session
                .move_input_wire(&lease, b, (old_b, "value"), (new_b, "value"))
                .unwrap()
        );
        assert!(!session.lease_is_current(&lease));
        let after = session.encoded().to_vec();
        let routes = &session.document().wires;
        assert_eq!(routes.len(), file.wires.len());
        assert_eq!(&routes[..2], &file.wires[..2]);
        assert_eq!(routes[2].from, b);
        assert_eq!(routes[2].to, new_b);
        assert_eq!(routes[2].input, "value");
        assert_eq!(routes[3], file.wires[3]);
        assert_eq!(session.document().project, file.project);

        assert!(session.undo().unwrap());
        assert_eq!(session.encoded(), before);
        assert!(!session.can_undo());
        assert!(
            session
                .move_input_wire(&lease, b, (old_b, "value"), (new_b, "value"))
                .unwrap_err()
                .contains("stale")
        );
        assert!(session.redo().unwrap());
        assert_eq!(session.encoded(), after);

        let dir = std::env::temp_dir().join(format!(
            "nodes-port-move-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let cleanup = Cleanup(dir);
        let path = cleanup.0.join("配線の移動.morph");
        crate::persistence::ports::save_copy(&path, session.document()).unwrap();
        assert!(crate::persistence::ports::save_copy(&path, &file).is_err());
        let raw = std::fs::read(&path).unwrap();
        let reopened = PortSession::open_tagged(&raw).unwrap();
        assert_eq!(reopened.encoded(), after);
        let req = [PortRef::primary(keep_a), PortRef::primary(new_b)];
        let eval = PortEvaluator::default()
            .evaluate(reopened.document(), &req, &|| false)
            .unwrap();
        for (endpoint, values) in req.into_iter().zip([vec![10., 30.], vec![20.]]) {
            let tree = eval.outputs[&endpoint].as_ref().unwrap();
            assert_eq!(
                tree.branches[&vec![2, 3]],
                values.into_iter().map(Value::Number).collect::<Vec<_>>()
            );
            assert_eq!(tree.branches[&vec![5]], vec![]);
        }
    }

    #[test]
    fn moving_named_wire_into_own_empty_input_refuses_cycle_without_changes() {
        let mut graph = Graph::default();
        let dispatch = graph.add(NodeKind::SetDispatch, [0.; 2]).unwrap();
        let sink = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let endpoint = PortRef {
            node: dispatch,
            port: crate::multi_port::DISPATCH_B_PORT,
        };
        let mut doc = PortProject::from_legacy(Project::new("cycle-aware", graph)).unwrap();
        doc.connect(endpoint, sink, "value").unwrap();
        let before = doc.encode().unwrap();
        let mut session = PortSession::open_tagged(&before).unwrap();
        let lease = session.lease();
        assert!(
            session
                .move_input_wire(&lease, endpoint, (sink, "value"), (dispatch, "list"))
                .unwrap_err()
                .contains("cycle")
        );
        assert_eq!(session.encoded(), before);
        assert!(session.lease_is_current(&lease));
        assert!(!session.can_undo());
    }

    #[test]
    fn only_a_failed_move_with_a_current_origin_returns_a_retry_token() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let from = PortRef {
            node: point,
            port: X_PORT,
        };
        let old = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let new = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let mut doc = PortProject::from_legacy(Project::new("再試行", graph)).unwrap();
        doc.connect(from, old, "value").unwrap();
        let original = doc.encode().unwrap();
        let mut session = PortSession::open_tagged(&original).unwrap();

        let one = session.begin_wire(from).unwrap();
        let (bad, retry) = session.finish_wire_with_retry(one, new, "missing");
        assert!(
            bad.is_err() && retry.is_none(),
            "a failed new wire must be consumed"
        );

        let current = session.begin_input_wire_move(old, "value", from).unwrap();
        let (bad, retry) = session.finish_wire_with_retry(current, new, "missing");
        assert!(bad.is_err());
        assert_eq!(session.encoded(), original);
        assert!(!session.can_undo());

        let stale = session.begin_input_wire_move(old, "value", from).unwrap();
        let (done, leftover) =
            session.finish_wire_with_retry(retry.expect("current origin"), new, "value");
        assert!(done.unwrap() && leftover.is_none());
        let after = session.encoded().to_vec();
        let (rejected, leftover) = session.finish_wire_with_retry(stale, old, "value");
        assert!(
            rejected.is_err() && leftover.is_none(),
            "an edit invalidates old gestures"
        );
        assert_eq!(session.encoded(), after);
        assert!(session.undo().unwrap());
        assert_eq!(session.encoded(), original);
        assert!(!session.can_undo());

        let same = session.begin_input_wire_move(old, "value", from).unwrap();
        let (same, leftover) = session.finish_wire_with_retry(same, old, "value");
        assert!(!same.unwrap() && leftover.is_none());
        assert!(!session.can_undo());
    }

    #[test]
    fn output_disconnect_is_endpoint_scoped_atomic_and_lease_checked() {
        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let other = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let a = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let b = graph.add(NodeKind::Add, [0.; 2]).unwrap();
        let x = PortRef {
            node: point,
            port: X_PORT,
        };
        let z = PortRef {
            node: point,
            port: Z_PORT,
        };
        let other_z = PortRef {
            node: other,
            port: Z_PORT,
        };
        let empty = PortRef {
            node: point,
            port: crate::multi_port::Y_PORT,
        };
        let mut doc = PortProject::from_legacy(Project::new("fan-out", graph)).unwrap();
        doc.connect(z, a, "a").unwrap();
        doc.connect(x, a, "b").unwrap();
        doc.connect(z, b, "a").unwrap();
        doc.connect(other_z, b, "b").unwrap();
        let mut session = PortSession::open_tagged(&doc.encode().unwrap()).unwrap();
        let before = session.encoded().to_vec();
        let kept: Vec<_> = session
            .document()
            .wires
            .iter()
            .filter(|w| w.from != z)
            .cloned()
            .collect();

        let lease = session.lease();
        assert_eq!(session.disconnect_output(&lease, empty).unwrap(), 0);
        assert!(
            session
                .disconnect_output(
                    &lease,
                    PortRef {
                        node: point,
                        port: 99,
                    },
                )
                .is_err()
        );
        assert!(session.lease_is_current(&lease));
        assert_eq!(session.encoded(), before);
        assert!(!session.can_undo());

        assert_eq!(session.disconnect_output(&lease, z).unwrap(), 2);
        assert_eq!(session.document().wires, kept);
        assert_eq!(session.document().project, doc.project);
        let after = session.encoded().to_vec();
        assert!(session.undo().unwrap());
        assert_eq!(session.encoded(), before);
        assert!(!session.can_undo());
        assert!(session.can_redo());
        assert!(session.disconnect_output(&lease, z).is_err());
        let fresh = session.lease();
        assert_eq!(session.disconnect_output(&fresh, empty).unwrap(), 0);
        assert!(session.can_redo());
        assert!(session.redo().unwrap());
        assert_eq!(session.encoded(), after);
        let fresh = session.lease();
        assert_eq!(session.disconnect_output(&fresh, z).unwrap(), 0);
        assert!(session.undo().unwrap());
        assert_eq!(session.encoded(), before);
        assert!(!session.can_undo());
    }

    #[test]
    fn typed_z_gesture_survives_history_and_reopen_without_adapters() {
        let mut g = Graph::default();
        let p = g.add(NodeKind::Point, [0.; 2]).unwrap();
        let a1 = g.add(NodeKind::Add, [0.; 2]).unwrap();
        let a2 = g.add(NodeKind::Add, [0.; 2]).unwrap();
        for (axis, n) in [("x", 2.), ("y", 7.), ("z", 19.)] {
            g.node_mut(p).unwrap().params.insert(axis.into(), n);
        }
        for n in [a1, a2] {
            g.node_mut(n).unwrap().params.insert("b".into(), 100.);
        }
        let x = PortRef {
            node: p,
            port: X_PORT,
        };
        let z = PortRef {
            node: p,
            port: Z_PORT,
        };
        let mut d = PortProject::from_legacy(Project::new("wires", g)).unwrap();
        let legacy = serde_json::to_vec(&d.to_legacy().unwrap()).unwrap();
        assert!(PortSession::open_tagged(&legacy).is_err());
        d.connect(x, a1, "a").unwrap();
        let a = d.encode().unwrap();
        let mut app = PortSession::open_tagged(&a).unwrap();
        let delayed = app.begin_wire(z).unwrap();
        let begin = app.begin_wire(z).unwrap();
        let values = |state: &PortSession, expected: [f64; 2]| {
            let keys = [PortRef::primary(a1), PortRef::primary(a2)];
            let out = PortEvaluator::default()
                .evaluate(state.document(), &keys, &|| false)
                .unwrap();
            for (id, value) in keys.into_iter().zip(expected) {
                let t = out.outputs[&id].as_ref().unwrap();
                assert!(
                    matches!(t.branches.values().next().unwrap().as_slice(),[Value::Number(x)] if *x==value)
                );
            }
        };
        values(&app, [102., 100.]);
        assert!(app.finish_wire(begin, a2, "a").unwrap());
        assert_eq!(app.document().project.graph.nodes.len(), 3);
        assert!(
            app.document()
                .wires
                .iter()
                .any(|w| w.from == z && w.to == a2 && w.input == "a")
        );
        let b = app.encoded().to_vec();
        values(&app, [102., 119.]);
        assert!(app.undo().unwrap());
        assert_eq!(app.encoded(), a);
        values(&app, [102., 100.]);
        assert!(
            app.finish_wire(delayed, a2, "a")
                .unwrap_err()
                .contains("stale")
        );
        assert!(app.redo().unwrap());
        assert_eq!(app.encoded(), b);
        let same = app.begin_wire(z).unwrap();
        assert!(!app.finish_wire(same, a2, "a").unwrap());
        let cycle = app.begin_wire(z).unwrap();
        assert!(app.finish_wire(cycle, p, "x").is_err());
        assert!(app.begin_wire(PortRef { node: p, port: 99 }).is_err());
        assert_eq!(app.encoded(), b);
        let pending = app.begin_wire(z).unwrap();
        app.reopen_tagged(&b).unwrap();
        assert!(
            app.finish_wire(pending, a2, "a")
                .unwrap_err()
                .contains("stale")
        );
        assert!(!app.undo().unwrap());
        values(&app, [102., 119.]);
    }

    #[test]
    fn undo_and_reopen_do_not_revive_old_gestures_and_noop_keeps_redo() {
        let mut g = Graph::default();
        let p = g.add(NodeKind::Point, [0.; 2]).unwrap();
        let sink = g.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let other = g.add(NodeKind::Add, [0.; 2]).unwrap();
        for (axis, n) in [("x", 2.), ("y", 7.), ("z", 19.)] {
            g.node_mut(p).unwrap().params.insert(axis.into(), n);
        }
        g.node_mut(other).unwrap().params.insert("b".into(), 100.);
        let mut doc = PortProject::from_legacy(Project::new("session", g)).unwrap();
        let primary = PortRef::primary(p);
        let x = PortRef {
            node: p,
            port: X_PORT,
        };
        let z = PortRef {
            node: p,
            port: Z_PORT,
        };
        doc.connect(primary, sink, "value").unwrap();
        doc.connect(z, other, "a").unwrap();
        let a = doc.encode().unwrap();
        let mut app = PortSession::open(&a).unwrap();
        let stale = app.lease();
        assert!(
            app.replace_input_wire(&stale, Some(primary), Some(x), sink, "value")
                .unwrap()
        );
        let b = app.encoded().to_vec();
        assert!(app.undo().unwrap());
        assert_eq!(app.encoded(), a);
        // CAS alone would accept the restored endpoint; the old editor action
        // must not reapply after the user has undone that generation.
        let mut raw = PortProject::decode(&a).unwrap();
        assert!(
            raw.replace_input_wire(Some(primary), Some(z), sink, "value")
                .unwrap()
        );
        assert!(
            app.replace_input_wire(&stale, Some(primary), Some(z), sink, "value")
                .unwrap_err()
                .contains("stale")
        );
        assert_eq!(app.encoded(), a);
        let foreign = PortSession::open(&a).unwrap().lease();
        assert!(
            app.replace_input_wire(&foreign, Some(primary), Some(z), sink, "value")
                .unwrap_err()
                .contains("stale")
        );
        let fresh = app.lease();
        assert!(
            app.replace_input_wire(
                &fresh,
                Some(primary),
                Some(PortRef::primary(sink)),
                sink,
                "value"
            )
            .is_err()
        );
        assert_eq!(app.encoded(), a);
        assert!(!app.undo().unwrap());
        assert!(
            !app.replace_input_wire(&fresh, Some(primary), Some(primary), sink, "value")
                .unwrap()
        );
        assert!(
            !app.replace_input_wire(&fresh, Some(primary), Some(primary), sink, "value")
                .unwrap()
        );
        assert!(app.redo().unwrap());
        assert_eq!(app.encoded(), b);
        let old = app.lease();
        let out = PortEvaluator::default()
            .evaluate_safe(app.document(), &[], &|| false)
            .unwrap();
        for (node, v) in [(sink, 2.), (other, 119.)] {
            assert_eq!(
                out.outputs[&PortRef::primary(node)]
                    .as_ref()
                    .unwrap()
                    .branches[&vec![0]],
                vec![Value::Number(v)]
            );
        }
        app.reopen(&b).unwrap();
        assert!(!app.undo().unwrap());
        assert!(!app.redo().unwrap());
        assert!(
            app.replace_input_wire(&old, Some(x), Some(z), sink, "value")
                .is_err()
        );
        assert_eq!(app.encoded(), b);
        let new = app.lease();
        assert!(app.reopen(b"not a project").is_err());
        assert!(
            !app.replace_input_wire(&new, Some(x), Some(x), sink, "value")
                .unwrap()
        );
    }

    #[test]
    fn an_unsaveable_edit_does_not_consume_redo_or_the_current_lease() {
        use crate::annotations::{Group, Note};
        use crate::model::MAX_NODES;
        use crate::persistence::MAX_PROJECT_BYTES;
        let mut g = Graph::default();
        let p = g.add(NodeKind::Point, [0.; 2]).unwrap();
        let left = g.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let right = g.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let primary = PortRef::primary(p);
        // Group records deliberately allow references to already removed IDs.
        // Each later long decimal ID expands the exact JSON frame by 21 bytes.
        let groups = MAX_PROJECT_BYTES / (21 * MAX_NODES) - 1;
        for i in 0..groups {
            g.groups.push(Group {
                name: format!("group {i}"),
                color: [0; 3],
                nodes: vec![u64::MAX; MAX_NODES],
                description: String::new(),
                collapsed: false,
            });
        }
        g.notes.push(Note {
            text: String::new(),
            position: [0.; 2],
            title: String::new(),
        });
        let mut doc = PortProject::from_legacy(Project::new("size limit", g)).unwrap();
        doc.connect(primary, left, "value").unwrap();
        // One full group less leaves room to provision and fill the final
        // decimal-record groups without relying on a fixed MAX_NODES value.
        loop {
            doc.project.graph.groups.push(Group {
                name: "fill".into(),
                color: [0; 3],
                nodes: vec![u64::MAX],
                description: String::new(),
                collapsed: false,
            });
            let residue = MAX_PROJECT_BYTES - doc.encode().unwrap().len();
            let to_add = (residue / 21).min(MAX_NODES - 1);
            doc.project
                .graph
                .groups
                .last_mut()
                .unwrap()
                .nodes
                .extend(std::iter::repeat_n(u64::MAX, to_add));
            if to_add == residue / 21 {
                doc.project.graph.notes[0].text = "x".repeat(residue % 21);
                break;
            }
        }
        let bytes = doc.encode().unwrap();
        assert_eq!(bytes.len(), MAX_PROJECT_BYTES);
        let mut history = PortSession::open(&bytes).unwrap();
        assert!(
            history
                .replace_input_wire(&history.lease(), Some(primary), None, left, "value")
                .unwrap()
        );
        let after = history.encoded().to_vec();
        assert!(history.undo().unwrap());
        let lease = history.lease();
        let failure = history
            .replace_input_wire(&lease, None, Some(primary), right, "value")
            .unwrap_err();
        assert!(failure.contains("byte"), "{failure}");
        assert!(history.encoded() == bytes);
        assert!(
            !history
                .replace_input_wire(&lease, Some(primary), Some(primary), left, "value")
                .unwrap()
        );
        assert!(history.redo().unwrap());
        assert!(history.encoded() == after);
    }

    #[test]
    fn history_evicts_its_oldest_snapshots_as_bytes_and_count_fill() {
        let mut s = Snapshots::default();
        for i in 0..9 {
            s.push(vec![i; 100]);
        }
        assert_eq!(s.entries.len(), 8);
        assert_eq!(s.entries.front().unwrap()[0], 1);
        s.push(vec![9; HISTORY_BYTES / 2 + 1]);
        s.push(vec![10; HISTORY_BYTES / 2]);
        assert_eq!(s.entries.len(), 1);
        assert_eq!(s.pop().unwrap()[0], 10);
        assert_eq!(s.bytes, 0);
    }
}
