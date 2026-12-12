//! Local one-shot client for the explicitly selected NODES GUI session.
//! Credentials and command are read from stdin, never process arguments.
//! This is not an MCP server and does not change MCP transport or policy.
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    process::ExitCode,
    sync::mpsc,
    thread,
    time::Duration,
};

const MAX_FRAME: usize = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(7);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connection {
    protocol: u32,
    endpoint: String,
    token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    connection: Connection,
    command: Value,
}

fn hex_of_length(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(windows)]
fn valid_endpoint(endpoint: &str) -> bool {
    endpoint
        .strip_prefix(r"\\.\pipe\NODES-gui-")
        .is_some_and(|id| hex_of_length(id, 64))
}

#[cfg(unix)]
fn valid_endpoint(endpoint: &str) -> bool {
    endpoint
        .strip_prefix("/tmp/nodes-ipc-")
        .and_then(|rest| rest.strip_suffix("/gui.sock"))
        .is_some_and(|id| hex_of_length(id, 24))
}

#[cfg(windows)]
fn connect(endpoint: &str) -> io::Result<impl Read + Write> {
    use std::os::windows::fs::OpenOptionsExt;
    // SECURITY_IDENTIFICATION: the peer can identify this client but cannot
    // impersonate it. OpenOptionsExt adds SECURITY_SQOS_PRESENT.
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(0x0001_0000)
        .open(endpoint)
}

#[cfg(unix)]
fn connect(endpoint: &str) -> io::Result<impl Read + Write> {
    use std::{
        fs,
        os::unix::{
            fs::{FileTypeExt, MetadataExt},
            net::UnixStream,
        },
        path::Path,
    };
    let path = Path::new(endpoint);
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("invalid IPC directory"))?;
    let metadata = fs::symlink_metadata(parent)?;
    if !metadata.is_dir() || metadata.mode() & 0o077 != 0 {
        return Err(io::Error::other("insecure IPC directory"));
    }
    if !fs::symlink_metadata(path)?.file_type().is_socket() {
        return Err(io::Error::other("invalid IPC socket"));
    }
    let stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    Ok(stream)
}

fn parse_input(bytes: &[u8]) -> Result<Input, &'static str> {
    if bytes.is_empty() || bytes.len() > MAX_FRAME {
        return Err("invalid_input_size");
    }
    let input: Input = serde_json::from_slice(bytes).map_err(|_| "invalid_input")?;
    if input.connection.protocol != 1
        || !valid_endpoint(&input.connection.endpoint)
        || !hex_of_length(&input.connection.token, 64)
        || !input.command.is_object()
    {
        return Err("invalid_connection_or_command");
    }
    Ok(input)
}

fn exchange(input: Input) -> Result<Value, &'static str> {
    let payload = serde_json::to_vec(&json!({
        "protocol": input.connection.protocol,
        "token": input.connection.token,
        "command": input.command,
    }))
    .map_err(|_| "invalid_request")?;
    if payload.len() > MAX_FRAME {
        return Err("request_too_large");
    }
    let mut peer = connect(&input.connection.endpoint).map_err(|_| "connect_failed")?;
    peer.write_all(&(payload.len() as u32).to_be_bytes())
        .and_then(|()| peer.write_all(&payload))
        .map_err(|_| "write_failed")?;
    let mut header = [0; 4];
    peer.read_exact(&mut header).map_err(|_| "read_failed")?;
    let size = u32::from_be_bytes(header) as usize;
    if !(1..=MAX_FRAME).contains(&size) {
        return Err("invalid_response_size");
    }
    let mut bytes = vec![0; size];
    peer.read_exact(&mut bytes).map_err(|_| "read_failed")?;
    // The full response is authoritative even if the final ACK is lost.
    let _ = peer.write_all(&[0]);
    serde_json::from_slice(&bytes).map_err(|_| "invalid_response")
}

fn run() -> Result<Value, &'static str> {
    if std::env::args_os().len() != 1 {
        return Err("credentials_and_command_must_be_json_on_stdin");
    }
    let mut input = Vec::new();
    io::stdin()
        .lock()
        .take((MAX_FRAME + 1) as u64)
        .read_to_end(&mut input)
        .map_err(|_| "stdin_failed")?;
    let input = parse_input(&input)?;
    let (send, receive) = mpsc::sync_channel(1);
    let _worker = thread::Builder::new()
        .name("nodes-gui-ipc-client".into())
        .spawn(move || {
            let _ = send.try_send(exchange(input));
        })
        .map_err(|_| "client_start_failed")?;
    // Bound even a blocking OS connect/read. On timeout the process exits;
    // no automatic replay because the edit may have committed before loss.
    receive
        .recv_timeout(TIMEOUT)
        .map_err(|_| "timeout_or_disconnected")?
}

fn main() -> ExitCode {
    let response = match run() {
        Ok(response) => response,
        Err(code) => json!({"ok": false, "error": code}),
    };
    println!("{response}");
    if response.get("ok").and_then(Value::as_bool) == Some(true) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_non_local_and_arbitrary_file_endpoints() {
        for endpoint in [
            "/etc/passwd",
            "C:\\Users\\user\\secret.txt",
            r"\\remote\pipe\NODES-gui-0000000000000000000000000000000000000000000000000000000000000000",
            "127.0.0.1:5555",
            "/tmp/nodes-ipc-../../gui.sock",
        ] {
            assert!(!valid_endpoint(endpoint));
        }
    }

    #[test]
    fn rejects_missing_or_bad_token_without_connecting() {
        #[cfg(windows)]
        let endpoint = format!(r"\\.\pipe\NODES-gui-{}", "0".repeat(64));
        #[cfg(unix)]
        let endpoint = format!("/tmp/nodes-ipc-{}/gui.sock", "0".repeat(24));
        assert!(valid_endpoint(&endpoint));
        let input = json!({
            "connection": {"protocol": 1, "endpoint": endpoint, "token": "invalid"},
            "command": {"op":"inspect"}
        });
        assert!(parse_input(&serde_json::to_vec(&input).unwrap()).is_err());
        let mut input = input;
        input["connection"]["token"] = json!("0".repeat(64));
        assert!(parse_input(&serde_json::to_vec(&input).unwrap()).is_ok());
    }
}
