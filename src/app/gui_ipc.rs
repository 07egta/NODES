//! Opt-in, per-window local IPC. Transport I/O, parsing and Graph API validation
//! run off the GUI thread. Only the owner of the live document may commit.
#[cfg(not(any(unix, windows)))]
compile_error!("GUI IPC requires a supported desktop platform");

#[cfg(unix)]
#[path = "gui_ipc/unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "gui_ipc/windows.rs"]
mod platform;

use nodes::{
    graph_api::{self, Request as GraphRequest},
    model::{Graph, NodeId},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    io::{self, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const MAX_FRAME: usize = 1024 * 1024;
const MAX_NODES: usize = 512;
const MAX_EDITS: usize = 128;
const DEADLINE: Duration = Duration::from_secs(5);
// Reserve part of the existing I/O budget for the response and ACK.
const RESPONSE_BUDGET: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(10);

#[derive(Serialize)]
pub(super) struct Descriptor {
    protocol: u32,
    endpoint: String,
    token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: u32,
    token: String,
    command: Command,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Inspect,
    Select {
        expected_revision: u64,
        nodes: Vec<NodeId>,
    },
    Edit {
        expected_revision: u64,
        request: GraphRequest,
    },
}

type Reply<T> = Result<T, &'static str>;

/// Observed evaluator state, never a fabricated percentage or old geometry.
#[derive(Clone, Default, Serialize)]
pub(super) struct DocumentState {
    pub(super) name: String,
    pub(super) dirty: bool,
    pub(super) evaluation_revision: u64,
    pub(super) result_revision: Option<u64>,
    pub(super) in_flight_revision: Option<u64>,
    pub(super) queued: bool,
    pub(super) worker_failed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Change {
    None,
    Graph,
    Selection,
}

struct Snapshot {
    revision: u64,
    evaluation_pending: bool,
    graph: Graph,
    selected_nodes: BTreeSet<NodeId>,
    document: DocumentState,
}

// The cancellation/claim race has exactly one winner. If a client disappears
// before claim, the GUI must never apply its queued transaction. Once claimed,
// the commit is authoritative even if delivery of its acknowledgement fails.
#[derive(Clone)]
struct Ticket(Arc<AtomicU8>, Instant);

impl Default for Ticket {
    fn default() -> Self {
        Self::new(Instant::now() + DEADLINE)
    }
}

impl Ticket {
    fn new(deadline: Instant) -> Self {
        Self(Arc::new(AtomicU8::new(0)), deadline)
    }

    fn claim(&self) -> bool {
        if Instant::now() >= self.1 {
            self.cancel();
            return false;
        }
        if self
            .0
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        // A suspended GUI thread can resume after the pre-CAS deadline check.
        // No graph mutation has happened yet, so fail closed in that case.
        if Instant::now() >= self.1 {
            self.0.store(2, Ordering::Release);
            return false;
        }
        true
    }

    fn cancel(&self) -> bool {
        matches!(
            self.0
                .compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire),
            Ok(_) | Err(2)
        )
    }

    fn cancel_or_unknown(&self, code: &'static str) -> &'static str {
        if self.cancel() {
            code
        } else {
            "outcome_unknown"
        }
    }
}

enum UiCommand {
    Snapshot {
        ticket: Ticket,
        reply: SyncSender<Reply<Snapshot>>,
    },
    Commit {
        ticket: Ticket,
        expected: u64,
        candidate: Graph,
        reply: SyncSender<Reply<u64>>,
    },
    Select {
        ticket: Ticket,
        expected: u64,
        nodes: BTreeSet<NodeId>,
        reply: SyncSender<Reply<u64>>,
    },
}

/// This bound runs before cloning on the GUI thread. Baked data and executable
/// graphs are deliberately excluded; Graph API retains the final policy check.
fn bounded(graph: &Graph) -> bool {
    graph.nodes.len() <= MAX_NODES
        && graph.clusters.is_empty()
        && graph.groups.len() <= 64
        && graph.notes.len() <= 64
        && graph
            .groups
            .iter()
            .all(|g| g.nodes.len() <= MAX_NODES && g.name.len() <= 256)
        && graph.notes.iter().all(|n| n.text.len() <= 4096)
        && graph.nodes.iter().all(|n| {
            n.baked.is_none()
                && n.cluster.is_none()
                && n.script.is_empty()
                && n.name.len() <= 1024
                && n.params.len() <= 128
                && n.inputs.len() <= 128
                && n.params
                    .keys()
                    .chain(n.inputs.keys())
                    .all(|k| k.len() <= 128)
        })
        && graph
            .nodes
            .iter()
            .map(|n| n.params.len() + n.inputs.len())
            .sum::<usize>()
            <= 8192
}

pub(super) struct Session {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    startup: Receiver<io::Result<Descriptor>>,
    descriptor: Option<Descriptor>,
    commands: Receiver<UiCommand>,
    revision: u64,
    last_selection: Option<BTreeSet<NodeId>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        // Do not join or wait on the UI thread. The worker sees this flag in
        // every I/O poll and its command channel is dropped with the session.
        self.stop.store(true, Ordering::Release);
    }
}

impl Session {
    pub(super) fn start(ctx: eframe::egui::Context) -> io::Result<Self> {
        let (ready, startup) = mpsc::sync_channel(1);
        let (send, commands) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("nodes-gui-ipc".into())
            .spawn(move || {
                worker(ready, send, &worker_stop, &ctx);
                ctx.request_repaint();
            })?;
        Ok(Self {
            stop,
            thread,
            startup,
            descriptor: None,
            commands,
            revision: 0,
            last_selection: None,
        })
    }

    pub(super) fn connection_json(&self) -> Option<String> {
        self.descriptor
            .as_ref()
            .and_then(|descriptor| serde_json::to_string(descriptor).ok())
    }

    /// Call once at the end of the frame, after human changes have been
    /// accounted for. No network/pipe I/O, blocking receive or evaluation.
    /// A successful commit replaces only the graph, not the document identity,
    /// file path, camera, controls, or history.
    pub(super) fn tick_live(
        &mut self,
        graph: &mut Graph,
        selected: &mut BTreeSet<NodeId>,
        human_changed: bool,
        busy: bool,
        evaluation_pending: bool,
        document: DocumentState,
    ) -> Result<Change, String> {
        if self.descriptor.is_none() {
            match self.startup.try_recv() {
                Ok(Ok(descriptor)) => self.descriptor = Some(descriptor),
                Ok(Err(error)) => return Err(format!("IPC 開始失敗: {error}")),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => return Err("IPC が停止しました。".into()),
            }
        }
        if self.thread.is_finished() {
            return Err("IPC が停止しました。".into());
        }
        let selection_changed = self
            .last_selection
            .as_ref()
            .is_some_and(|old| old != &*selected);
        if human_changed || selection_changed {
            self.revision = self
                .revision
                .checked_add(1)
                .ok_or("IPC revision exhausted")?;
        }
        if self.last_selection.as_ref() != Some(&*selected) {
            self.last_selection = Some(selected.clone());
        }
        let command = match self.commands.try_recv() {
            Ok(command) => command,
            Err(TryRecvError::Empty) => return Ok(Change::None),
            Err(TryRecvError::Disconnected) => return Err("IPC が停止しました。".into()),
        };
        let change = service_live(
            command,
            graph,
            &mut self.revision,
            selected,
            busy,
            evaluation_pending,
            document,
        );
        if change != Change::None {
            self.last_selection = Some(selected.clone());
        }
        Ok(change)
    }

    #[cfg(test)]
    fn tick(
        &mut self,
        graph: &mut Graph,
        human_changed: bool,
        busy: bool,
        evaluation_pending: bool,
    ) -> Result<bool, String> {
        self.tick_live(
            graph,
            &mut BTreeSet::new(),
            human_changed,
            busy,
            evaluation_pending,
            DocumentState::default(),
        )
        .map(|change| change == Change::Graph)
    }
}

#[cfg(test)]
fn service(
    command: UiCommand,
    graph: &mut Graph,
    revision: &mut u64,
    busy: bool,
    evaluation_pending: bool,
) -> bool {
    service_live(
        command,
        graph,
        revision,
        &mut BTreeSet::new(),
        busy,
        evaluation_pending,
        DocumentState::default(),
    ) == Change::Graph
}

fn service_live(
    command: UiCommand,
    graph: &mut Graph,
    revision: &mut u64,
    selected: &mut BTreeSet<NodeId>,
    busy: bool,
    evaluation_pending: bool,
    document: DocumentState,
) -> Change {
    match command {
        UiCommand::Snapshot { ticket, reply } => {
            if !ticket.claim() {
                return Change::None;
            }
            let result = if busy {
                Err("busy")
            } else if !bounded(graph) {
                Err("unsupported_or_large_graph")
            } else {
                Ok(Snapshot {
                    revision: *revision,
                    evaluation_pending,
                    graph: graph.clone(),
                    selected_nodes: selected
                        .iter()
                        .copied()
                        .filter(|id| graph.node(*id).is_some())
                        .collect(),
                    document,
                })
            };
            let _ = reply.try_send(result);
            Change::None
        }
        UiCommand::Commit {
            ticket,
            expected,
            candidate,
            reply,
        } => {
            let result = if expected != *revision {
                Err("revision_conflict")
            } else if busy {
                Err("busy")
            } else if !bounded(graph) || !bounded(&candidate) {
                Err("unsupported_or_large_graph")
            } else {
                revision.checked_add(1).ok_or("revision_exhausted")
            };
            if !ticket.claim() {
                return Change::None;
            }
            let changed = if let Ok(next) = result {
                *graph = candidate;
                selected.retain(|id| graph.node(*id).is_some());
                *revision = next;
                Change::Graph
            } else {
                Change::None
            };
            let _ = reply.try_send(result);
            changed
        }
        UiCommand::Select {
            ticket,
            expected,
            nodes,
            reply,
        } => {
            let result = if expected != *revision {
                Err("revision_conflict")
            } else if busy {
                Err("busy")
            } else if !bounded(graph) {
                Err("unsupported_or_large_graph")
            } else if nodes.len() > MAX_NODES || nodes.iter().any(|id| graph.node(*id).is_none()) {
                Err("invalid_selection")
            } else if nodes == *selected {
                Ok(*revision)
            } else {
                revision.checked_add(1).ok_or("revision_exhausted")
            };
            if !ticket.claim() {
                return Change::None;
            }
            let changed = if let Ok(next) = result
                && next != *revision
            {
                *selected = nodes;
                *revision = next;
                Change::Selection
            } else {
                Change::None
            };
            let _ = reply.try_send(result);
            changed
        }
    }
}

fn random_hex() -> io::Result<String> {
    use std::fmt::Write as _;
    let mut bytes = [0_u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|_| io::Error::other("OS entropy unavailable"))?;
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(hex, "{byte:02x}").map_err(io::Error::other)?;
    }
    Ok(hex)
}

fn token_matches(expected: &str, provided: &str) -> bool {
    if expected.len() != provided.len() {
        return false;
    }
    expected
        .bytes()
        .zip(provided.bytes())
        .fold(0_u8, |diff, (a, b)| diff | (a ^ b))
        == 0
}

fn worker(
    ready: SyncSender<io::Result<Descriptor>>,
    commands: SyncSender<UiCommand>,
    stop: &AtomicBool,
    ctx: &eframe::egui::Context,
) {
    let initialized = (|| -> io::Result<_> {
        let (listener, endpoint) = platform::Listener::bind(&random_hex()?)?;
        let token = random_hex()?;
        Ok((listener, endpoint, token))
    })();
    let (mut listener, endpoint, token) = match initialized {
        Ok(value) => value,
        Err(error) => {
            let _ = ready.try_send(Err(error));
            return;
        }
    };
    if ready
        .try_send(Ok(Descriptor {
            protocol: 1,
            endpoint,
            token: token.clone(),
        }))
        .is_err()
    {
        return;
    }
    ctx.request_repaint();
    while !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok(Some(mut stream)) => {
                // One request per connection; untrusted clients cannot create
                // unlimited worker threads or backlog. Each request expires.
                let deadline = Instant::now() + DEADLINE;
                if let Ok(payload) = read_frame(&mut stream, stop, deadline) {
                    let reply = process(
                        &mut stream,
                        &payload,
                        &token,
                        &commands,
                        stop,
                        deadline - RESPONSE_BUDGET,
                        ctx,
                    );
                    if write_frame(&mut stream, &reply, stop, deadline).is_ok() {
                        // Windows DisconnectNamedPipe discards unread bytes.
                        // Wait for the client's one-byte ACK or disconnect.
                        let _ = read_exact_until(&mut stream, &mut [0_u8; 1], stop, deadline);
                    }
                }
            }
            Ok(None) => thread::sleep(POLL),
            Err(_) => break,
        }
    }
}

fn error(code: &str) -> Value {
    json!({"ok": false, "error": code})
}

fn process(
    stream: &mut impl Read,
    payload: &[u8],
    token: &str,
    commands: &SyncSender<UiCommand>,
    stop: &AtomicBool,
    deadline: Instant,
    ctx: &eframe::egui::Context,
) -> Value {
    let Ok(request) = serde_json::from_slice::<Request>(payload) else {
        return error("invalid_request");
    };
    if request.protocol != 1 || !token_matches(token, &request.token) {
        return error("authentication_failed");
    }
    if let Command::Edit { request, .. } = &request.command
        && request.edits.len() > MAX_EDITS
    {
        return error("too_many_edits");
    }
    let snapshot = match dispatch(stream, commands, stop, deadline, ctx, |ticket, reply| {
        UiCommand::Snapshot { ticket, reply }
    }) {
        Ok(snapshot) => snapshot,
        Err(code) => return error(code),
    };
    let Snapshot {
        revision,
        evaluation_pending,
        mut graph,
        selected_nodes,
        document,
    } = snapshot;
    match request.command {
        Command::Inspect => {
            if graph_api::validate_safe(&graph).is_err() {
                return error("unsupported_or_unsafe_graph");
            }
            json!({"ok": true, "revision": revision,
                "evaluation_pending": evaluation_pending, "graph": graph,
                "selected_nodes": selected_nodes, "document": document})
        }
        Command::Select {
            expected_revision,
            nodes,
        } => {
            if expected_revision != revision {
                return error("revision_conflict");
            }
            if graph_api::validate_safe(&graph).is_err() {
                return error("unsupported_or_unsafe_graph");
            }
            let count = nodes.len();
            let nodes: BTreeSet<_> = nodes.into_iter().collect();
            if count > MAX_NODES || count != nodes.len() {
                return error("invalid_selection");
            }
            let selected_nodes = nodes.clone();
            match dispatch(stream, commands, stop, deadline, ctx, |ticket, reply| {
                UiCommand::Select {
                    ticket,
                    expected: revision,
                    nodes,
                    reply,
                }
            }) {
                Ok(revision) => json!({"ok": true, "revision": revision,
                    "selected_nodes": selected_nodes}),
                Err(code) => error(code),
            }
        }
        Command::Edit {
            expected_revision,
            request,
        } => {
            if expected_revision != revision {
                return error("revision_conflict");
            }
            let Ok(aliases) = graph_api::apply(&mut graph, &request) else {
                return error("graph_edit_rejected");
            };
            if !bounded(&graph) {
                return error("unsupported_or_large_graph");
            }
            // Validation happened on the worker's snapshot. The GUI compares
            // the revision again immediately before applying that candidate.
            match dispatch(stream, commands, stop, deadline, ctx, |ticket, reply| {
                UiCommand::Commit {
                    ticket,
                    expected: revision,
                    candidate: graph,
                    reply,
                }
            }) {
                Ok(revision) => json!({"ok": true, "revision": revision,
                    "evaluation_pending": true, "aliases": aliases}),
                Err(code) => error(code),
            }
        }
    }
}

fn dispatch<T>(
    stream: &mut impl Read,
    commands: &SyncSender<UiCommand>,
    stop: &AtomicBool,
    deadline: Instant,
    ctx: &eframe::egui::Context,
    build: impl FnOnce(Ticket, SyncSender<Reply<T>>) -> UiCommand,
) -> Reply<T> {
    let ticket = Ticket::new(deadline);
    let (reply, receive) = mpsc::sync_channel(1);
    if Instant::now() >= deadline {
        return Err("gui_timeout");
    }
    if stop.load(Ordering::Acquire) || !peer_waiting(stream) {
        return Err("disconnected_or_timeout");
    }
    commands
        .try_send(build(ticket.clone(), reply))
        .map_err(|_| "busy_or_disconnected")?;
    ctx.request_repaint();
    loop {
        match receive.try_recv() {
            Ok(result) => return result,
            Err(TryRecvError::Disconnected) => {
                let code = if Instant::now() >= deadline {
                    "gui_timeout"
                } else {
                    "disconnected"
                };
                return Err(ticket.cancel_or_unknown(code));
            }
            Err(TryRecvError::Empty) => {}
        }
        if stop.load(Ordering::Acquire) || !peer_waiting(stream) {
            return Err(ticket.cancel_or_unknown("disconnected_or_timeout"));
        }
        if Instant::now() >= deadline {
            return Err(ticket.cancel_or_unknown("gui_timeout"));
        }
        thread::sleep(POLL);
    }
}

fn peer_waiting(stream: &mut impl Read) -> bool {
    // No extra input is legal before the response. A nonblocking read detects
    // EOF, protocol violations and broken pipes without consuming a valid ACK.
    matches!(
        stream.read(&mut [0_u8; 1]),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock
            || error.kind() == io::ErrorKind::Interrupted
    )
}

fn live(stop: &AtomicBool, deadline: Instant) -> bool {
    !stop.load(Ordering::Acquire) && Instant::now() < deadline
}

fn read_exact_until(
    stream: &mut impl Read,
    mut output: &mut [u8],
    stop: &AtomicBool,
    deadline: Instant,
) -> io::Result<()> {
    while !output.is_empty() {
        if !live(stop, deadline) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match stream.read(output) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => output = &mut output[n..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL),
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn read_frame(stream: &mut impl Read, stop: &AtomicBool, deadline: Instant) -> io::Result<Vec<u8>> {
    let mut header = [0_u8; 4];
    read_exact_until(stream, &mut header, stop, deadline)?;
    let length = u32::from_be_bytes(header) as usize;
    if length == 0 || length > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut payload = vec![0; length];
    read_exact_until(stream, &mut payload, stop, deadline)?;
    Ok(payload)
}

fn write_frame(
    stream: &mut impl Write,
    reply: &Value,
    stop: &AtomicBool,
    deadline: Instant,
) -> io::Result<()> {
    let mut data = serde_json::to_vec(reply).map_err(io::Error::other)?;
    if data.len() > MAX_FRAME {
        data = br#"{"ok":false,"error":"response_too_large"}"#.to_vec();
    }
    let header = (data.len() as u32).to_be_bytes();
    for mut bytes in [&header[..], &data[..]] {
        while !bytes.is_empty() {
            if !live(stop, deadline) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            match stream.write(bytes) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => bytes = &bytes[n..],
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL),
                Err(error) => return Err(error),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::NodeKind;

    fn candidate() -> Graph {
        let mut graph = Graph::default();
        graph.add(NodeKind::Number, [0., 0.]).unwrap();
        graph
    }

    fn commit(expected: u64, ticket: Ticket) -> (UiCommand, Receiver<Reply<u64>>) {
        let (reply, receive) = mpsc::sync_channel(1);
        (
            UiCommand::Commit {
                ticket,
                expected,
                candidate: candidate(),
                reply,
            },
            receive,
        )
    }

    #[test]
    fn only_one_writer_can_commit_same_revision() {
        let mut graph = Graph::default();
        let mut revision = 7;
        let (first, first_reply) = commit(7, Ticket::default());
        let (second, second_reply) = commit(7, Ticket::default());
        assert!(service(first, &mut graph, &mut revision, false, false));
        assert_eq!(first_reply.recv().unwrap(), Ok(8));
        assert!(!service(second, &mut graph, &mut revision, false, false));
        assert_eq!(second_reply.recv().unwrap(), Err("revision_conflict"));
        assert_eq!(graph.nodes.len(), 1);
    }

    #[test]
    fn human_edit_and_busy_gesture_are_never_overwritten() {
        let mut graph = candidate();
        let id = graph.nodes[0].id;
        graph.node_mut(id).unwrap().position = [10., 20.];
        let original = graph.clone();
        let mut revision = 5;
        let (old, reply) = commit(4, Ticket::default());
        assert!(!service(old, &mut graph, &mut revision, false, false));
        assert_eq!(reply.recv().unwrap(), Err("revision_conflict"));
        let (busy, reply) = commit(5, Ticket::default());
        assert!(!service(busy, &mut graph, &mut revision, true, false));
        assert_eq!(reply.recv().unwrap(), Err("busy"));
        assert_eq!(graph, original);
    }

    #[test]
    fn disconnected_before_claim_never_changes_graph() {
        let mut graph = Graph::default();
        let mut revision = 1;
        let ticket = Ticket::default();
        let (command, reply) = commit(1, ticket.clone());
        ticket.cancel();
        assert!(!service(command, &mut graph, &mut revision, false, false));
        assert!(reply.recv().is_err());
        assert_eq!(revision, 1);
        assert!(graph.nodes.is_empty());
    }

    #[test]
    fn token_and_framing_fail_closed() {
        assert!(token_matches("1234", "1234"));
        assert!(!token_matches("1234", "1235"));
        assert!(!token_matches("1234", "123"));
        let stop = AtomicBool::new(false);
        let oversized = ((MAX_FRAME + 1) as u32).to_be_bytes();
        assert!(read_frame(&mut &oversized[..], &stop, Instant::now() + DEADLINE).is_err());
        let mut short = &[0, 0, 0, 3, 1][..];
        assert!(read_frame(&mut short, &stop, Instant::now() + DEADLINE).is_err());
    }

    #[cfg(unix)]
    fn connect(endpoint: &str) -> impl Read + Write {
        let stream = std::os::unix::net::UnixStream::connect(endpoint).unwrap();
        stream.set_read_timeout(Some(DEADLINE)).unwrap();
        stream.set_write_timeout(Some(DEADLINE)).unwrap();
        stream
    }

    #[cfg(windows)]
    fn connect(endpoint: &str) -> impl Read + Write {
        // This is a local test peer, not the GUI worker. Retry only the
        // brief disconnect/accept transition of the single named pipe.
        let until = Instant::now() + DEADLINE;
        loop {
            match std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(endpoint)
            {
                Ok(file) => return file,
                Err(error) => {
                    assert!(Instant::now() < until, "{error}");
                    thread::sleep(POLL);
                }
            }
        }
    }

    fn ready(session: &mut Session, graph: &mut Graph) -> Value {
        let until = Instant::now() + DEADLINE;
        loop {
            session.tick(graph, false, false, false).unwrap();
            if let Some(descriptor) = session.connection_json() {
                return serde_json::from_str(&descriptor).unwrap();
            }
            assert!(Instant::now() < until, "IPC startup timed out");
            thread::sleep(POLL);
        }
    }

    fn spawn_request(descriptor: &Value, command: Value) -> (JoinHandle<()>, Receiver<Value>) {
        let endpoint = descriptor["endpoint"].as_str().unwrap().to_owned();
        let payload = serde_json::to_vec(&json!({
            "protocol": 1,
            "token": descriptor["token"],
            "command": command,
        }))
        .unwrap();
        let (send, receive) = mpsc::sync_channel(1);
        let client = thread::spawn(move || {
            let mut stream = connect(&endpoint);
            stream
                .write_all(&(payload.len() as u32).to_be_bytes())
                .unwrap();
            stream.write_all(&payload).unwrap();
            let mut header = [0; 4];
            stream.read_exact(&mut header).unwrap();
            let length = u32::from_be_bytes(header) as usize;
            assert!((1..=MAX_FRAME).contains(&length));
            let mut response = vec![0; length];
            stream.read_exact(&mut response).unwrap();
            stream.write_all(&[0]).unwrap();
            send.send(serde_json::from_slice::<Value>(&response).unwrap())
                .unwrap();
        });
        (client, receive)
    }

    fn request(
        session: &mut Session,
        graph: &mut Graph,
        descriptor: &Value,
        command: Value,
    ) -> Value {
        let (client, receive) = spawn_request(descriptor, command);
        let until = Instant::now() + DEADLINE + Duration::from_secs(1);
        loop {
            session.tick(graph, false, false, false).unwrap();
            match receive.try_recv() {
                Ok(response) => {
                    client.join().unwrap();
                    return response;
                }
                Err(TryRecvError::Disconnected) => panic!("client failed"),
                Err(TryRecvError::Empty) => {}
            }
            assert!(Instant::now() < until, "IPC request timed out");
            thread::sleep(POLL);
        }
    }

    #[test]
    fn live_ipc_rejects_human_edit_between_snapshot_and_commit() {
        let mut session = Session::start(eframe::egui::Context::default()).unwrap();
        let mut graph = candidate();
        let id = graph.nodes[0].id;
        let descriptor = ready(&mut session, &mut graph);
        let (client, response) = spawn_request(
            &descriptor,
            json!({
                "op": "edit",
                "expected_revision": 0,
                "request": {"api_version": 1, "edits": [{
                    "op": "add", "alias": "remote", "kind": NodeKind::Number, "position": [0, 0]
                }]}
            }),
        );

        // Drive the real worker through snapshot and candidate validation, then
        // deterministically insert a human edit before the queued commit.
        let snapshot = session.commands.recv_timeout(DEADLINE).unwrap();
        assert!(matches!(&snapshot, UiCommand::Snapshot { .. }));
        assert!(!service(
            snapshot,
            &mut graph,
            &mut session.revision,
            false,
            false,
        ));
        let commit = session.commands.recv_timeout(DEADLINE).unwrap();
        assert!(matches!(&commit, UiCommand::Commit { .. }));
        graph.node_mut(id).unwrap().position = [42., 7.];
        assert!(!session.tick(&mut graph, true, false, false).unwrap());
        assert!(!service(
            commit,
            &mut graph,
            &mut session.revision,
            false,
            false,
        ));
        let response = response.recv_timeout(DEADLINE).unwrap();
        client.join().unwrap();
        assert_eq!(response["error"], "revision_conflict");
        assert_eq!(session.revision, 1);
        assert_eq!(graph.nodes.len(), 1);
        assert_eq!(graph.nodes[0].position, [42., 7.]);
    }

    #[test]
    fn actual_ipc_authentication_edit_conflict_and_window_isolation() {
        let ctx = eframe::egui::Context::default();
        let mut first = Session::start(ctx.clone()).unwrap();
        let mut second = Session::start(ctx).unwrap();
        let mut a = Graph::default();
        let mut b = Graph::default();
        let first_connection = ready(&mut first, &mut a);
        let second_connection = ready(&mut second, &mut b);
        assert_ne!(first_connection["endpoint"], second_connection["endpoint"]);
        assert_ne!(first_connection["token"], second_connection["token"]);

        let mut wrong = first_connection.clone();
        wrong["token"] = second_connection["token"].clone();
        let denied = request(&mut first, &mut a, &wrong, json!({"op":"inspect"}));
        assert_eq!(denied["error"], "authentication_failed");

        let inspection = request(
            &mut first,
            &mut a,
            &first_connection,
            json!({"op":"inspect"}),
        );
        assert_eq!(inspection["revision"], 0);
        let edit = json!({
            "op": "edit",
            "expected_revision": 0,
            "request": {
                "api_version": 1,
                "edits": [{"op":"add","alias":"number","kind":"Number","position":[0,0]}]
            }
        });
        // Serialize the actual NodeKind representation rather than assume it.
        let mut edit = edit;
        edit["request"]["edits"][0]["kind"] = serde_json::to_value(NodeKind::Number).unwrap();
        let applied = request(&mut first, &mut a, &first_connection, edit.clone());
        assert_eq!(applied["ok"], true, "{applied}");
        assert_eq!(applied["revision"], 1);
        assert_eq!(a.nodes.len(), 1);
        assert!(b.nodes.is_empty());

        let id = a.nodes[0].id;
        a.node_mut(id).unwrap().position = [42., 7.];
        first.tick(&mut a, true, false, false).unwrap();
        edit["expected_revision"] = json!(1);
        let conflict = request(&mut first, &mut a, &first_connection, edit);
        assert_eq!(conflict["error"], "revision_conflict");
        assert_eq!(a.nodes[0].position, [42., 7.]);

        let inspected = request(
            &mut second,
            &mut b,
            &second_connection,
            json!({"op":"inspect"}),
        );
        assert_eq!(inspected["revision"], 0);
        assert_eq!(inspected["graph"]["nodes"], json!([]));
        drop(first);

        // A new document/connection does not inherit an old session token.
        let mut replacement = Session::start(eframe::egui::Context::default()).unwrap();
        let replacement_connection = ready(&mut replacement, &mut a);
        let mut stale = replacement_connection;
        stale["token"] = first_connection["token"].clone();
        assert_eq!(
            request(&mut replacement, &mut a, &stale, json!({"op":"inspect"}))["error"],
            "authentication_failed"
        );
    }

    #[test]
    fn gui_frame_records_remote_edit_and_revokes_session_on_open() {
        use super::super::NodesApp;
        use eframe::egui;
        use nodes::persistence::{self, Project};
        use std::path::PathBuf;

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let scratch = Scratch(
            std::env::temp_dir().join(format!("nodes-ipc-gui-test-{}", random_hex().unwrap())),
        );
        std::fs::create_dir(&scratch.0).unwrap();
        let first = scratch.0.join("first.morph");
        let second = scratch.0.join("second.morph");
        persistence::save(&first, &Project::new("first", Graph::default())).unwrap();
        persistence::save(&second, &Project::new("second", Graph::default())).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new(&cc, Some(first), Some(scratch.0.join("unused.png")));
        assert!(app.gui_ipc.is_none());
        let mut viewport = eframe::Frame::_new_kittest();
        let mut frame = |app: &mut NodesApp, events, dropped_files| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1800., 900.),
                    )),
                    events,
                    dropped_files,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, &mut viewport),
            );
        };
        frame(&mut app, vec![], vec![]);
        // Headless fixture enters the same state as explicit menu opt-in.
        app.gui_ipc = Some(Session::start(ctx.clone()).unwrap());
        let until = Instant::now() + DEADLINE;
        let descriptor: Value = loop {
            frame(&mut app, vec![], vec![]);
            if let Some(value) = app.gui_ipc.as_ref().unwrap().connection_json() {
                break serde_json::from_str(&value).unwrap();
            }
            assert!(Instant::now() < until, "GUI IPC startup timed out");
            thread::sleep(POLL);
        };
        let endpoint = descriptor["endpoint"].as_str().unwrap().to_owned();
        let payload = serde_json::to_vec(&json!({
            "protocol": 1,
            "token": descriptor["token"],
            "command": {
                "op":"edit",
                "expected_revision": 0,
                "request": {"api_version": 1, "edits": [{
                    "op": "add", "alias": "a", "kind": NodeKind::Number, "position": [0,0]
                }]}
            }
        }))
        .unwrap();
        let (send, receive) = mpsc::sync_channel(1);
        let client = thread::spawn(move || {
            let mut stream = connect(&endpoint);
            stream
                .write_all(&(payload.len() as u32).to_be_bytes())
                .unwrap();
            stream.write_all(&payload).unwrap();
            let mut header = [0; 4];
            stream.read_exact(&mut header).unwrap();
            let size = u32::from_be_bytes(header) as usize;
            assert!((1..=MAX_FRAME).contains(&size));
            let mut response = vec![0; size];
            stream.read_exact(&mut response).unwrap();
            stream.write_all(&[0]).unwrap();
            send.send(serde_json::from_slice::<Value>(&response).unwrap())
                .unwrap();
        });
        let until = Instant::now() + DEADLINE + Duration::from_secs(1);
        let result = loop {
            frame(&mut app, vec![], vec![]);
            match receive.try_recv() {
                Ok(response) => break response,
                Err(TryRecvError::Disconnected) => panic!("GUI IPC client failed"),
                Err(TryRecvError::Empty) => {}
            }
            assert!(Instant::now() < until, "GUI IPC edit timed out");
            thread::sleep(POLL);
        };
        client.join().unwrap();
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(app.project.graph.nodes.len(), 1);
        assert!(app.dirty);
        assert!(app.history.can_undo());
        let id = app.project.graph.nodes[0].id;
        let (client, receive) = spawn_request(
            &descriptor,
            json!({"op": "select", "expected_revision": result["revision"], "nodes": [id]}),
        );
        let until = Instant::now() + DEADLINE;
        let selection = loop {
            frame(&mut app, vec![], vec![]);
            match receive.try_recv() {
                Ok(response) => break response,
                Err(TryRecvError::Disconnected) => panic!("GUI IPC selection failed"),
                Err(TryRecvError::Empty) => {}
            }
            assert!(Instant::now() < until, "GUI IPC selection timed out");
            thread::sleep(POLL);
        };
        client.join().unwrap();
        assert_eq!(selection["ok"], true, "{selection}");
        assert_eq!(app.canvas.selected, BTreeSet::from([id]));

        let key = |key| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers: egui::Modifiers::COMMAND,
            pressed: true,
            repeat: false,
        };
        frame(&mut app, vec![key(egui::Key::Z)], vec![]);
        assert!(
            app.project.graph.nodes.is_empty(),
            "remote edit must be undoable"
        );
        frame(&mut app, vec![], vec![]);
        // Save the undo result so the next actual file-drop can open directly.
        frame(&mut app, vec![key(egui::Key::S)], vec![]);
        assert!(!app.dirty);
        frame(
            &mut app,
            vec![],
            vec![egui::DroppedFile {
                path: Some(second),
                ..Default::default()
            }],
        );
        assert_eq!(app.project.name, "second");
        assert!(
            app.gui_ipc.is_none(),
            "old document session must be revoked"
        );
    }

    #[test]
    fn gui_ipc_returning_to_saved_baseline_clears_dirty_and_preserves_history() {
        use eframe::egui;
        use nodes::persistence::{self, Project};
        use std::path::PathBuf;

        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        fn gui_frame(
            ctx: &eframe::egui::Context,
            app: &mut super::super::NodesApp,
            viewport: &mut eframe::Frame,
            events: Vec<eframe::egui::Event>,
            dropped_files: Vec<eframe::egui::DroppedFile>,
        ) {
            let _ = ctx.run(
                eframe::egui::RawInput {
                    screen_rect: Some(eframe::egui::Rect::from_min_size(
                        eframe::egui::Pos2::ZERO,
                        eframe::egui::vec2(1800., 900.),
                    )),
                    events,
                    dropped_files,
                    ..Default::default()
                },
                |ctx| eframe::App::update(app, ctx, viewport),
            );
        }

        fn ipc_request(
            ctx: &eframe::egui::Context,
            app: &mut super::super::NodesApp,
            viewport: &mut eframe::Frame,
            descriptor: &Value,
            command: Value,
        ) -> Value {
            let (client, receive) = spawn_request(descriptor, command);
            let until = Instant::now() + DEADLINE + Duration::from_secs(1);
            loop {
                gui_frame(ctx, app, viewport, vec![], vec![]);
                match receive.try_recv() {
                    Ok(response) => {
                        client.join().unwrap();
                        return response;
                    }
                    Err(TryRecvError::Disconnected) => panic!("GUI IPC client failed"),
                    Err(TryRecvError::Empty) => {}
                }
                assert!(Instant::now() < until, "GUI IPC request timed out");
                thread::sleep(POLL);
            }
        }

        let scratch = Scratch(std::env::temp_dir().join(format!(
            "nodes-ipc-saved-baseline-{}",
            random_hex().unwrap()
        )));
        std::fs::create_dir(&scratch.0).unwrap();
        let source = scratch.0.join("baseline.morph");
        let mut baseline = Graph::default();
        let id = baseline.add(NodeKind::Number, [0., 0.]).unwrap();
        persistence::save(&source, &Project::new("baseline", baseline.clone())).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app =
            super::super::NodesApp::new(&cc, Some(source), Some(scratch.0.join("unused.png")));
        assert!(!app.dirty);
        assert_eq!(app.project.graph, baseline);
        let mut viewport = eframe::Frame::_new_kittest();
        gui_frame(&ctx, &mut app, &mut viewport, vec![], vec![]);

        app.gui_ipc = Some(Session::start(ctx.clone()).unwrap());
        let until = Instant::now() + DEADLINE;
        let descriptor: Value = loop {
            gui_frame(&ctx, &mut app, &mut viewport, vec![], vec![]);
            if let Some(value) = app.gui_ipc.as_ref().unwrap().connection_json() {
                break serde_json::from_str(&value).unwrap();
            }
            assert!(Instant::now() < until, "GUI IPC startup timed out");
            thread::sleep(POLL);
        };

        let moved = ipc_request(
            &ctx,
            &mut app,
            &mut viewport,
            &descriptor,
            json!({
                "op": "edit",
                "expected_revision": 0,
                "request": {"api_version": 1, "edits": [{
                    "op": "move", "node": id.to_string(), "position": [10., 0.]
                }]}
            }),
        );
        assert_eq!(moved["ok"], true, "{moved}");
        assert_eq!(moved["revision"], 1, "{moved}");
        assert_eq!(app.project.graph.node(id).unwrap().position, [10., 0.]);
        assert!(app.dirty);
        assert!(app.history.can_undo());

        // The second edit produces a candidate equal to the saved baseline:
        // dirty must follow saved_document instead of staying latched by OR.
        let restored = ipc_request(
            &ctx,
            &mut app,
            &mut viewport,
            &descriptor,
            json!({
                "op": "edit",
                "expected_revision": 1,
                "request": {"api_version": 1, "edits": [{
                    "op": "move", "node": id.to_string(), "position": [0., 0.]
                }]}
            }),
        );
        assert_eq!(restored["ok"], true, "{restored}");
        assert_eq!(restored["revision"], 2, "{restored}");
        assert_eq!(app.project.graph, baseline);
        assert!(!app.dirty, "saved baseline must be clean");
        assert!(app.history.can_undo());
        assert!(!app.history.can_redo());

        let key = |key| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers: egui::Modifiers::COMMAND,
            pressed: true,
            repeat: false,
        };
        gui_frame(
            &ctx,
            &mut app,
            &mut viewport,
            vec![key(egui::Key::Z)],
            vec![],
        );
        assert_eq!(app.project.graph.node(id).unwrap().position, [10., 0.]);
        assert!(app.dirty);
        assert!(app.history.can_redo());
        gui_frame(
            &ctx,
            &mut app,
            &mut viewport,
            vec![key(egui::Key::Y)],
            vec![],
        );
        assert_eq!(app.project.graph, baseline);
        assert!(!app.dirty);
        assert!(!app.history.can_redo());

        let inspected = ipc_request(
            &ctx,
            &mut app,
            &mut viewport,
            &descriptor,
            json!({"op": "inspect"}),
        );
        assert_eq!(inspected["ok"], true, "{inspected}");
        assert_eq!(inspected["document"]["dirty"], false, "{inspected}");
        let revision = inspected["revision"].as_u64().unwrap();

        let edited = ipc_request(
            &ctx,
            &mut app,
            &mut viewport,
            &descriptor,
            json!({
                "op": "edit",
                "expected_revision": revision,
                "request": {"api_version": 1, "edits": [{
                    "op": "move", "node": id.to_string(), "position": [20., 5.]
                }]}
            }),
        );
        assert_eq!(edited["ok"], true, "{edited}");
        assert_eq!(edited["revision"].as_u64(), Some(revision + 1), "{edited}");
        assert_eq!(app.project.graph.node(id).unwrap().position, [20., 5.]);
        assert!(app.dirty);
        assert!(app.history.can_undo());

        gui_frame(
            &ctx,
            &mut app,
            &mut viewport,
            vec![key(egui::Key::Z)],
            vec![],
        );
        assert_eq!(app.project.graph, baseline);
        assert!(!app.dirty);
    }

    #[test]
    fn expired_ticket_is_rejected_even_without_worker_poll() {
        let mut graph = Graph::default();
        let mut revision = 0;
        let (command, reply) = commit(0, Ticket::new(Instant::now()));
        assert!(!service(command, &mut graph, &mut revision, false, false));
        assert!(reply.recv().is_err());
        assert!(graph.nodes.is_empty());
    }

    #[test]
    fn cancellation_reports_unknown_after_claim() {
        let ticket = Ticket::default();
        assert!(ticket.claim());
        assert_eq!(ticket.cancel_or_unknown("gui_timeout"), "outcome_unknown");
        assert!(!ticket.claim());
    }

    #[test]
    fn disconnect_after_enqueue_cancels_commit_before_gui_resumes() {
        struct DisconnectAfterQueue(bool);
        impl Read for DisconnectAfterQueue {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                if self.0 {
                    Ok(0)
                } else {
                    self.0 = true;
                    Err(io::ErrorKind::WouldBlock.into())
                }
            }
        }

        let (send, commands) = mpsc::sync_channel(1);
        let mut peer = DisconnectAfterQueue(false);
        let stop = AtomicBool::new(false);
        let ctx = eframe::egui::Context::default();
        let result = dispatch(
            &mut peer,
            &send,
            &stop,
            Instant::now() + DEADLINE,
            &ctx,
            |ticket, reply| UiCommand::Commit {
                ticket,
                expected: 0,
                candidate: candidate(),
                reply,
            },
        );
        assert_eq!(result, Err("disconnected_or_timeout"));
        let mut graph = Graph::default();
        let mut revision = 0;
        assert!(!service(
            commands.try_recv().unwrap(),
            &mut graph,
            &mut revision,
            false,
            false,
        ));
        assert_eq!(revision, 0);
        assert!(graph.nodes.is_empty());
    }

    fn add_at(x: u32) -> Value {
        json!({
            "op": "edit",
            "expected_revision": 0,
            "request": {"api_version": 1, "edits": [{
                "op": "add", "alias": "remote", "kind": NodeKind::Number, "position": [x, 0]
            }]}
        })
    }

    #[test]
    fn gui_stall_returns_timeout_and_rejects_late_commit() {
        let mut session = Session::start(eframe::egui::Context::default()).unwrap();
        let mut graph = Graph::default();
        let descriptor = ready(&mut session, &mut graph);
        let (client, response) = spawn_request(&descriptor, add_at(1));
        let snapshot = session.commands.recv_timeout(DEADLINE).unwrap();
        assert!(matches!(&snapshot, UiCommand::Snapshot { .. }));
        assert!(!service(
            snapshot,
            &mut graph,
            &mut session.revision,
            false,
            false,
        ));
        let commit = session.commands.recv_timeout(DEADLINE).unwrap();
        assert!(matches!(&commit, UiCommand::Commit { .. }));
        // Deliberately stop servicing the GUI until the client gets an error.
        let result = response
            .recv_timeout(DEADLINE + Duration::from_secs(1))
            .unwrap();
        client.join().unwrap();
        assert_eq!(result["ok"], false);
        assert_eq!(result["error"], "gui_timeout");
        assert!(!service(
            commit,
            &mut graph,
            &mut session.revision,
            false,
            false,
        ));
        assert_eq!(session.revision, 0);
        assert!(graph.nodes.is_empty());
    }

    #[test]
    fn concurrent_live_clients_cannot_both_commit_same_revision() {
        let mut session = Session::start(eframe::egui::Context::default()).unwrap();
        let mut graph = Graph::default();
        let descriptor = ready(&mut session, &mut graph);
        let (first, first_reply) = spawn_request(&descriptor, add_at(1));
        let (second, second_reply) = spawn_request(&descriptor, add_at(2));
        let mut responses = [None, None];
        let until = Instant::now() + DEADLINE + Duration::from_secs(1);
        while responses.iter().any(Option::is_none) {
            session.tick(&mut graph, false, false, false).unwrap();
            for (slot, reply) in responses.iter_mut().zip([&first_reply, &second_reply]) {
                if slot.is_none() {
                    match reply.try_recv() {
                        Ok(value) => *slot = Some(value),
                        Err(TryRecvError::Disconnected) => panic!("client failed"),
                        Err(TryRecvError::Empty) => {}
                    }
                }
            }
            assert!(Instant::now() < until, "concurrent IPC requests timed out");
            thread::sleep(POLL);
        }
        first.join().unwrap();
        second.join().unwrap();
        let [first, second] = responses.map(Option::unwrap);
        let (winner, loser, position) = if first["ok"] == true {
            (first, second, [1., 0.])
        } else {
            (second, first, [2., 0.])
        };
        assert_eq!(winner["ok"], true, "{winner}");
        assert_eq!(winner["revision"], 1);
        assert_eq!(loser["error"], "revision_conflict", "{loser}");
        assert_eq!(session.revision, 1);
        assert_eq!(graph.nodes.len(), 1);
        assert_eq!(graph.nodes[0].position, position);
    }

    #[test]
    fn selection_and_document_state_over_actual_ipc() {
        let mut graph = candidate();
        let original = graph.clone();
        let id = graph.nodes[0].id;
        let mut session = Session::start(eframe::egui::Context::default()).unwrap();
        let descriptor = ready(&mut session, &mut graph);
        let mut selected = BTreeSet::new();
        let document = DocumentState {
            name: "日本語の作品".into(),
            dirty: true,
            evaluation_revision: 12,
            result_revision: Some(10),
            in_flight_revision: Some(11),
            queued: true,
            worker_failed: false,
        };
        let mut request = |selected: &mut BTreeSet<NodeId>, command: Value| {
            let (client, receive) = spawn_request(&descriptor, command);
            let until = Instant::now() + DEADLINE;
            loop {
                let change = session
                    .tick_live(&mut graph, selected, false, false, true, document.clone())
                    .unwrap();
                assert_ne!(change, Change::Graph);
                match receive.try_recv() {
                    Ok(response) => {
                        client.join().unwrap();
                        return response;
                    }
                    Err(TryRecvError::Disconnected) => panic!("client failed"),
                    Err(TryRecvError::Empty) => {}
                }
                assert!(Instant::now() < until, "IPC request timed out");
                thread::sleep(POLL);
            }
        };
        let before = request(&mut selected, json!({"op": "inspect"}));
        assert_eq!(before["revision"], 0);
        assert_eq!(before["selected_nodes"], json!([]));
        assert_eq!(before["document"]["name"], "日本語の作品");
        assert_eq!(before["document"]["dirty"], true);
        assert_eq!(before["document"]["evaluation_revision"], 12);
        assert_eq!(before["document"]["result_revision"], 10);
        assert_eq!(before["document"]["in_flight_revision"], 11);
        assert_eq!(before["document"]["queued"], true);
        assert_eq!(before["evaluation_pending"], true);
        let select = |revision, nodes: Value| json!({"op": "select", "expected_revision": revision, "nodes": nodes});
        let response = request(&mut selected, select(0, json!([id])));
        assert_eq!(response["revision"], 1, "{response}");
        assert_eq!(selected, BTreeSet::from([id]));
        let response = request(&mut selected, select(1, json!([id])));
        assert_eq!(response["revision"], 1, "{response}");
        for nodes in [json!([id, id]), json!([u64::MAX])] {
            let response = request(&mut selected, select(1, nodes));
            assert_eq!(response["error"], "invalid_selection");
            assert_eq!(selected, BTreeSet::from([id]));
        }
        selected.clear(); // Human selection wins before servicing a stale request.
        let response = request(&mut selected, select(1, json!([id])));
        assert_eq!(response["error"], "revision_conflict");
        let after = request(&mut selected, json!({"op": "inspect"}));
        assert_eq!(after["revision"], 2);
        assert_eq!(after["selected_nodes"], json!([]));
        assert_eq!(graph, original);
    }

    #[test]
    fn cancelled_selection_does_not_change_revision_or_selection() {
        let mut graph = candidate();
        let id = graph.nodes[0].id;
        let mut revision = 5;
        let mut selected = BTreeSet::new();
        let (reply, receive) = mpsc::sync_channel(1);
        let ticket = Ticket::default();
        ticket.cancel();
        let change = service_live(
            UiCommand::Select {
                ticket,
                expected: revision,
                nodes: BTreeSet::from([id]),
                reply,
            },
            &mut graph,
            &mut revision,
            &mut selected,
            false,
            false,
            DocumentState::default(),
        );
        assert_eq!(change, Change::None);
        assert!(receive.recv().is_err());
        assert_eq!(revision, 5);
        assert!(selected.is_empty());
    }

    #[test]
    fn evaluation_pending_snapshot_has_live_graph_not_old_result() {
        let mut graph = candidate();
        let mut revision = 9;
        let (reply, receive) = mpsc::sync_channel(1);
        let command = UiCommand::Snapshot {
            ticket: Ticket::default(),
            reply,
        };
        assert!(!service(command, &mut graph, &mut revision, false, true));
        let snapshot = receive.recv().unwrap().unwrap();
        assert_eq!(snapshot.revision, 9);
        assert!(snapshot.evaluation_pending);
        assert_eq!(snapshot.graph, graph);
    }
}
