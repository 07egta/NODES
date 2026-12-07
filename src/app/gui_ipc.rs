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
    model::Graph,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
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
    Edit {
        expected_revision: u64,
        request: GraphRequest,
    },
}

type Reply<T> = Result<T, &'static str>;

struct Snapshot {
    revision: u64,
    evaluation_pending: bool,
    graph: Graph,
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
        self.0
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    fn cancel(&self) {
        let _ = self
            .0
            .compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire);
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
                && n.params.keys().chain(n.inputs.keys()).all(|k| k.len() <= 128)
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
    pub(super) fn tick(
        &mut self,
        graph: &mut Graph,
        human_changed: bool,
        busy: bool,
        evaluation_pending: bool,
    ) -> Result<bool, String> {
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
        if human_changed {
            self.revision = self
                .revision
                .checked_add(1)
                .ok_or("IPC revision exhausted")?;
        }
        let command = match self.commands.try_recv() {
            Ok(command) => command,
            Err(TryRecvError::Empty) => return Ok(false),
            Err(TryRecvError::Disconnected) => return Err("IPC が停止しました。".into()),
        };
        Ok(service(
            command,
            graph,
            &mut self.revision,
            busy,
            evaluation_pending,
        ))
    }
}

fn service(
    command: UiCommand,
    graph: &mut Graph,
    revision: &mut u64,
    busy: bool,
    evaluation_pending: bool,
) -> bool {
    match command {
        UiCommand::Snapshot { ticket, reply } => {
            if !ticket.claim() {
                return false;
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
                })
            };
            let _ = reply.try_send(result);
            false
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
                return false;
            }
            let changed = if let Ok(next) = result {
                *graph = candidate;
                *revision = next;
                true
            } else {
                false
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
                        &mut stream, &payload, &token, &commands, stop, deadline, ctx,
                    );
                    if write_frame(&mut stream, &reply, stop, deadline).is_ok() {
                        // Windows DisconnectNamedPipe discards unread bytes.
                        // Wait for the client's one-byte ACK or disconnect.
                        let _ = read_exact_until(
                            &mut stream,
                            &mut [0_u8; 1],
                            stop,
                            deadline,
                        );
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
    } = snapshot;
    match request.command {
        Command::Inspect => {
            if graph_api::validate_safe(&graph).is_err() {
                return error("unsupported_or_unsafe_graph");
            }
            json!({"ok": true, "revision": revision,
                "evaluation_pending": evaluation_pending, "graph": graph})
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
    if !live(stop, deadline) || !peer_waiting(stream) {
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
                ticket.cancel();
                return Err("disconnected");
            }
            Err(TryRecvError::Empty) => {}
        }
        if !live(stop, deadline) || !peer_waiting(stream) {
            ticket.cancel();
            return Err("disconnected_or_timeout");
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

fn read_frame(
    stream: &mut impl Read,
    stop: &AtomicBool,
    deadline: Instant,
) -> io::Result<Vec<u8>> {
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
        let mut oversized = ((MAX_FRAME + 1) as u32).to_be_bytes();
        assert!(read_frame(&mut &mut oversized[..], &stop, Instant::now() + DEADLINE).is_err());
        let mut short = &[0, 0, 0, 3, 1][..];
        assert!(read_frame(&mut short, &stop, Instant::now() + DEADLINE).is_err());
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
