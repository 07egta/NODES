//! One `solidcraft-cli mcp` child process: JSON-RPC, one message per line, over stdio.

use super::{STOPPED, Stop};
use serde_json::{Value as Json, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// Starts every message in which SolidCraft itself refused a request.
pub(super) const NOT_STARTED: &str = "SolidCraft を起動できません";
pub(super) const NO_REPLY: &str = "SolidCraft が時間内に応答しませんでした。";
pub(super) const ENDED: &str = "SolidCraft が途中で終了しました。";
pub(super) const REFUSED: &str = "SolidCraft: ";
const START_TIMEOUT: Duration = Duration::from_secs(30);
const CALL_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_REPLY_BYTES: u64 = 64 * 1024 * 1024;

/// A command that does not flash a console window.
pub(super) fn hidden(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub(super) struct Session {
    child: Child,
    /// Feeds the thread that writes to SolidCraft: a full pipe must not block the deadline.
    requests: Option<Sender<String>>,
    lines: Receiver<Vec<u8>>,
    next: u64,
    pub(super) version: String,
}

impl Session {
    pub(super) fn start(cli: &Path, arguments: &[&str], stop: Stop) -> Result<Self, String> {
        let mut child = hidden(cli)
            .arg("mcp")
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{NOT_STARTED}: {e}"))?;
        let stdin = child.stdin.take();
        let (requests, waiting) = channel::<String>();
        let stdout = child.stdout.take();
        let (send, lines) = channel();
        // Drop ends the process, so an early return below leaves nothing running.
        let mut session = Self {
            child,
            requests: Some(requests),
            lines,
            next: 0,
            version: String::new(),
        };
        let mut stdin = stdin.ok_or("SolidCraft の入力を開けません。")?;
        std::thread::spawn(move || {
            for line in waiting {
                if writeln!(stdin, "{line}")
                    .and_then(|()| stdin.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut reader = BufReader::new(stdout.ok_or("SolidCraft の出力を開けません。")?);
        std::thread::spawn(move || {
            loop {
                let mut line = Vec::new();
                match (&mut reader)
                    .take(MAX_REPLY_BYTES)
                    .read_until(b'\n', &mut line)
                {
                    Ok(0) | Err(_) => break,
                    // An oversized reply has no line end; stop reading rather than guess.
                    Ok(_) if line.last() != Some(&b'\n') => break,
                    Ok(_) if send.send(line).is_err() => break,
                    Ok(_) => {}
                }
            }
        });
        let hello = session.request(
            "initialize",
            json!({
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {"name": "nodes", "version": env!("CARGO_PKG_VERSION")}
            }),
            START_TIMEOUT,
            stop,
        )?;
        session.write(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        hello["serverInfo"]["version"]
            .as_str()
            .unwrap_or("?")
            .clone_into(&mut session.version);
        Ok(session)
    }

    fn write(&mut self, message: &Json) -> Result<(), String> {
        self.requests
            .as_ref()
            .and_then(|requests| requests.send(message.to_string()).ok())
            .ok_or_else(|| "SolidCraft との接続は終了しています。".into())
    }

    fn request(
        &mut self,
        method: &str,
        params: Json,
        timeout: Duration,
        stop: Stop,
    ) -> Result<Json, String> {
        if stop() {
            return Err(STOPPED.into());
        }
        self.next += 1;
        let id = self.next;
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let started = Instant::now();
        loop {
            if stop() {
                return Err(STOPPED.into());
            }
            if started.elapsed() > timeout {
                return Err(NO_REPLY.into());
            }
            let line = match self.lines.recv_timeout(Duration::from_millis(50)) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(ENDED.into());
                }
            };
            // Notifications have no matching id.
            let Ok(mut reply) = serde_json::from_slice::<Json>(&line) else {
                continue;
            };
            if reply["id"].as_u64() != Some(id) {
                continue;
            }
            if let Some(error) = reply.get("error") {
                let message = error["message"].as_str().unwrap_or("不明なエラー");
                return Err(format!("{REFUSED}{message}"));
            }
            return Ok(reply["result"].take());
        }
    }

    /// Calls one MCP tool and returns its JSON reply.
    pub(super) fn tool(&mut self, name: &str, arguments: Json, stop: Stop) -> Result<Json, String> {
        let reply = self.request(
            "tools/call",
            json!({"name": name, "arguments": arguments}),
            CALL_TIMEOUT,
            stop,
        )?;
        let text = reply["content"][0]["text"].as_str().unwrap_or_default();
        if reply["isError"] == json!(true) {
            return Err(format!("{REFUSED}{}", error_text(text)));
        }
        Ok(serde_json::from_str(text).unwrap_or_else(|_| json!(text)))
    }

    pub(super) fn command(&mut self, id: &str, params: Json, stop: Stop) -> Result<Json, String> {
        self.tool("call_command", json!({"id": id, "params": params}), stop)
    }

    /// True when the session drives the desktop app rather than a design of its own.
    pub(super) fn connected(&mut self, stop: Stop) -> Result<bool, String> {
        let reply = self.tool("version", json!({}), stop)?;
        Ok(reply["mode"]
            .as_str()
            .is_some_and(|mode| mode != "headless"))
    }

    pub(super) fn close(&mut self) {
        self.requests = None; // end of input asks the server to finish
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(2) {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// The message of a failed reply, which is plain text or a JSON report.
fn error_text(text: &str) -> String {
    let message = serde_json::from_str::<Json>(text).ok().and_then(|reply| {
        let error = &reply["error"];
        error
            .as_str()
            .or_else(|| error["message"].as_str())
            .map(str::to_owned)
    });
    message
        .as_deref()
        .unwrap_or(text)
        .chars()
        .take(600)
        .collect()
}

/// A private folder removed when dropped.
pub(super) struct Scratch(PathBuf);

impl Scratch {
    pub(super) fn new() -> Result<Self, String> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut random = [0_u8; 8];
        getrandom::getrandom(&mut random).map_err(|e| e.to_string())?;
        let path = std::env::temp_dir().join(format!(
            "nodes-solidcraft-{}-{}-{:016x}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
            u64::from_le_bytes(random)
        ));
        std::fs::create_dir(&path).map_err(|e| format!("作業フォルダーを作れません: {e}"))?;
        Ok(Self(path))
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
