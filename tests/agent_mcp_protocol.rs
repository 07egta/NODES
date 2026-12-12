//! End-to-end protocol tests against the actual local subprocess.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

struct Server {
    child: Child,
    input: ChildStdin,
    output: Receiver<String>,
    next_id: u64,
}

impl Server {
    fn start(edit: bool) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_nodes-agent"));
        command.arg("--empty");
        if edit {
            command.arg("--allow-edit").arg("--allow-export");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::sync_channel(4);
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else {
                    break;
                };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            input,
            output: rx,
            next_id: 1,
        }
    }

    fn send(&mut self, message: Value) {
        writeln!(self.input, "{message}").unwrap();
        self.input.flush().unwrap();
    }

    fn receive(&self) -> Value {
        let line = self
            .output
            .recv_timeout(Duration::from_secs(20))
            .expect("no protocol response");
        serde_json::from_str(&line).expect("stdout must contain only JSON-RPC messages")
    }

    fn request(&mut self, method: &str, mut params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {}
        });
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
        let response = self.receive();
        assert_eq!(response["id"], id);
        assert_eq!(response["jsonrpc"], "2.0");
        response
    }

    fn legacy_request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
        let response = self.receive();
        assert_eq!(response["id"], id);
        response
    }

    fn initialize(&mut self, version: &str) -> Value {
        self.legacy_request(
            "initialize",
            json!({"protocolVersion":version,"capabilities":{},
                "clientInfo":{"name":"process-test","version":"1"}}),
        )
    }

    fn tool(&mut self, name: &str, arguments: Value) -> Value {
        self.request("tools/call", json!({"name":name,"arguments":arguments}))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn stdio_discovery_and_notification_framing() {
    let mut server = Server::start(false);
    let result = server.request("server/discover", json!({}));
    assert_eq!(result["result"]["supportedVersions"][0], "2026-07-28");
    let result = server.request("tools/list", json!({}));
    let tools = result["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 8);
    assert_eq!(tools.len(), 7);
    assert!(!tools.iter().any(|tool| tool["name"] == "agent_edit"));

    // An unknown cancellation is a notification, not a request.
    server.send(json!({
        "jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":999}
    }));
    let result = server.request("ping", json!({}));
    assert_eq!(result["result"]["resultType"], "complete");
    let denied = server.tool("agent_edit", json!({}));
    assert_eq!(denied["error"]["code"], -32602);
}

#[test]
fn stdio_transaction_parameters_wires_and_evaluation() {
    let mut server = Server::start(true);
    let status = server.tool("agent_status", json!({}));
    let project = status["result"]["structuredContent"]["project"]
        .as_str()
        .unwrap();
    let edits = json!({
        "project":project,"revision":0,"request":{
            "api_version":1,"edits":[
                {"op":"add","alias":"n","kind":"number","position":[0,0]},
                {"op":"set","node":"n","input":"value","value":42},
                {"op":"add","alias":"sum","kind":"add","position":[200,0]},
                {"op":"connect","from":"n","to":"sum","input":"a"}
            ]
        }
    });
    let result = server.tool("agent_edit", edits.clone());
    assert_eq!(result["result"]["isError"], false, "{result}");
    let data = &result["result"]["structuredContent"];
    assert_eq!(data["revision"], 1);
    let n = data["aliases"]["n"].as_str().unwrap();
    let sum = data["aliases"]["sum"].as_str().unwrap();

    let node = server.tool(
        "agent_node",
        json!({"project":project,"revision":1,"node":n}),
    );
    assert_eq!(
        node["result"]["structuredContent"]["node"]["params"]["value"],
        42.0
    );
    let node = server.tool(
        "agent_node",
        json!({"project":project,"revision":1,"node":sum}),
    );
    assert_eq!(
        node["result"]["structuredContent"]["node"]["inputs"]["a"],
        n
    );
    let result = server.tool("agent_edit", edits);
    assert_eq!(result["result"]["isError"], true);

    let result = server.tool("agent_evaluate", json!({"project":project,"revision":1}));
    assert_eq!(result["result"]["isError"], false, "{result}");
    let errors = server.tool("agent_errors", json!({"project":project,"revision":1}));
    assert_eq!(errors["result"]["structuredContent"]["total"], 0);
    let geometry = server.tool(
        "agent_geometry",
        json!({"project":project,"revision":1,"node":sum}),
    );
    assert_eq!(
        geometry["result"]["structuredContent"]["types"]["Number"],
        1
    );
}

#[test]
fn legacy_handshake_and_same_registry() {
    for (requested, expected) in [
        ("2025-11-25", "2025-11-25"),
        ("2025-06-18", "2025-06-18"),
        ("1900-01-01", "2025-11-25"),
    ] {
        let mut server = Server::start(false);
        let init = server.initialize(requested);
        assert_eq!(init["result"]["protocolVersion"], expected);
        assert_eq!(init["result"]["serverInfo"]["name"], "nodes-agent");
        assert!(init["result"].get("resultType").is_none());
        let before = server.legacy_request("tools/list", json!({}));
        assert_eq!(before["error"]["code"], 1002);
        server.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        let list = server.legacy_request("tools/list", json!({}));
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 8);
        assert!(list["result"].get("resultType").is_none());
        let result =
            server.legacy_request("tools/call", json!({"name":"agent_status","arguments":{}}));
        assert_eq!(result["result"]["isError"], false);
        assert!(result["result"]["structuredContent"]["project"].is_string());
        assert!(result["result"]["content"][0]["text"].is_string());
        assert!(result["result"].get("_meta").is_none());
        assert_eq!(server.initialize(requested)["error"]["code"], -32600);
        assert_eq!(
            server.request("tools/list", json!({}))["error"]["code"],
            -32600
        );
    }
}

#[test]
fn modern_without_discover_and_error_recovery() {
    let mut server = Server::start(false);
    writeln!(server.input, "{{broken").unwrap();
    server.input.flush().unwrap();
    assert_eq!(server.receive()["error"]["code"], -32700);
    let missing = server.legacy_request("tools/list", json!({}));
    assert_eq!(missing["error"]["code"], -32602);
    server.send(
        json!({"jsonrpc":"2.0","id":"unsupported","method":"server/discover",
        "params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"1900-01-01",
        "io.modelcontextprotocol/clientCapabilities":{}}}}),
    );
    let unsupported = server.receive();
    assert_eq!(unsupported["id"], "unsupported");
    assert_eq!(unsupported["error"]["code"], -32022);
    assert_eq!(unsupported["error"]["data"]["supported"][0], "2026-07-28");
    let list = server.request("tools/list", json!({}));
    assert_eq!(list["result"]["resultType"], "complete");
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 8);
    let unknown = server.request("unknown/method", json!({}));
    assert_eq!(unknown["error"]["code"], -32601);
    let invalid = server.tool("agent_status", json!([1]));
    assert_eq!(invalid["error"]["code"], -32602);
    assert_eq!(server.initialize("2025-11-25")["error"]["code"], -32600);
}

#[test]
fn preview_and_workspace_handles_are_process_local() {
    let mut first = Server::start(true);
    let mut second = Server::start(true);
    let a = first.tool("agent_status", json!({}));
    let b = second.tool("agent_status", json!({}));
    let handle = &a["result"]["structuredContent"]["project"];
    assert_ne!(handle, &b["result"]["structuredContent"]["project"]);
    let edits = json!([{"op":"add","alias":"box","kind":"box","position":[0,0]}]);
    let preview = first.tool("nodes_preview", json!({"api_version":1,"edits":edits}));
    assert_eq!(preview["result"]["isError"], false, "{preview}");
    assert_eq!(preview["result"]["structuredContent"]["applied"], false);
    let foreign = second.tool("agent_graph", json!({"project":handle,"revision":0}));
    assert_eq!(foreign["result"]["isError"], true);
    let status = first.tool("agent_status", json!({}));
    assert_eq!(status["result"]["structuredContent"]["revision"], 0);
    assert_eq!(status["result"]["structuredContent"]["node_count"], 0);
}

#[test]
fn oversized_frame_terminates_connection() {
    let mut server = Server::start(false);
    let mut frame = vec![b' '; 1024 * 1024 + 1];
    *frame.last_mut().unwrap() = b'\n';
    server.input.write_all(&frame).unwrap();
    server.input.flush().unwrap();
    assert!(matches!(
        server.output.recv_timeout(Duration::from_secs(20)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
}
