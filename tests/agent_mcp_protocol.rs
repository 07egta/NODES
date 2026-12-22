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
        Self::start_with_stderr(edit, Stdio::null())
    }

    fn start_with_stderr(edit: bool, stderr: Stdio) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_nodes-agent"));
        command.arg("--empty");
        if edit {
            command.arg("--allow-edit").arg("--allow-export");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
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
    assert_eq!(tools.len(), 10);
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
fn legacy_initialization_and_structured_results() {
    let mut server = Server::start(false);
    server.send(json!({"jsonrpc":"2.0","id":"before","method":"tools/list"}));
    assert_eq!(server.receive()["error"]["code"], -32602);
    server.send(json!({
        "jsonrpc":"2.0","id":"init","method":"initialize",
        "params":{"protocolVersion":"2025-11-25","capabilities":{},
                  "clientInfo":{"name":"fixture","version":"1"}}
    }));
    let reply = server.receive();
    assert_eq!(reply["id"], "init");
    assert_eq!(reply["result"]["protocolVersion"], "2025-11-25");
    assert!(reply["result"].get("resultType").is_none());
    server.send(json!({"jsonrpc":"2.0","id":"not-ready","method":"tools/list"}));
    assert_eq!(server.receive()["error"]["code"], -32602);
    server.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    server.send(json!({"jsonrpc":"2.0","id":"list","method":"tools/list"}));
    let list = server.receive();
    assert_eq!(list["id"], "list");
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 10);
    server.send(json!({"jsonrpc":"2.0","id":"call","method":"tools/call",
                      "params":{"name":"agent_status","arguments":{}}}));
    let reply = server.receive();
    assert_eq!(reply["id"], "call");
    assert_eq!(reply["result"]["structuredContent"]["revision"], 0);
    assert!(reply["result"].get("resultType").is_none());
    assert_eq!(server.request("ping", json!({}))["error"]["code"], -32600);
    server.send(json!({"jsonrpc":"2.0","id":"legacy-ping","method":"ping"}));
    let ping = server.receive();
    assert_eq!(ping["id"], "legacy-ping");
    assert_eq!(ping["result"], json!({}));
}

#[test]
fn older_legacy_client_receives_text_only() {
    let mut server = Server::start(false);
    for (index, version) in ["2024-11-05", "2025-03-26"].into_iter().enumerate() {
        if index > 0 {
            server = Server::start(false);
        }
        server.send(json!({
            "jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{"protocolVersion":version,"capabilities":{},
                      "clientInfo":{"name":"fixture","version":"1"}}
        }));
        assert_eq!(server.receive()["result"]["protocolVersion"], version);
        server.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        server.send(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
        let list = server.receive();
        assert!(list["result"]["tools"][0].get("outputSchema").is_none());
        server.send(json!({"jsonrpc":"2.0","id":3,"method":"tools/call",
                          "params":{"name":"agent_status"}}));
        let reply = server.receive();
        assert!(reply["result"].get("structuredContent").is_none());
        let data: Value =
            serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(data["revision"], 0);
    }
}

#[test]
fn independent_workspaces_and_preview_rollback() {
    let mut first = Server::start(false);
    let mut second = Server::start(false);
    let a = first.tool("agent_status", json!({}));
    let b = second.tool("agent_status", json!({}));
    let project = &a["result"]["structuredContent"]["project"];
    assert_ne!(project, &b["result"]["structuredContent"]["project"]);
    let foreign = second.tool("agent_graph", json!({"project":project,"revision":0}));
    assert_eq!(foreign["result"]["isError"], true);
    let preview = first.tool(
        "agent_preview",
        json!({"project":project,"revision":0,"request":{"api_version":1,"edits":[
            {"op":"add","alias":"n","kind":"number","position":[0,0]}
        ]}}),
    );
    assert_eq!(preview["result"]["isError"], false, "{preview}");
    assert_eq!(preview["result"]["structuredContent"]["applied"], false);
    let state = first.tool("agent_status", json!({}));
    assert_eq!(state["result"]["structuredContent"]["revision"], 0);
    assert_eq!(state["result"]["structuredContent"]["node_count"], 0);
}

#[test]
fn malformed_and_unknown_requests_do_not_break_framing() {
    let mut server = Server::start(false);
    writeln!(server.input, "{{").unwrap();
    server.input.flush().unwrap();
    assert_eq!(server.receive()["error"]["code"], -32700);
    assert_eq!(
        server.request("unsupported/method", json!({}))["error"]["code"],
        -32601
    );
    server.send(json!({"jsonrpc":"2.0","id":null,"method":"ping"}));
    assert_eq!(server.receive()["error"]["code"], -32600);
    server.send(json!({"jsonrpc":"2.0","method":"notifications/unknown"}));
    assert_eq!(
        server.request("ping", json!({}))["result"]["resultType"],
        "complete"
    );
}

#[test]
fn oversized_frame_terminates_without_stdout_garbage() {
    let mut server = Server::start(false);
    let mut oversized = vec![b' '; 1024 * 1024];
    oversized.extend_from_slice(b"{}\n");
    let _ = server.input.write_all(&oversized);
    let _ = server.input.flush();
    assert!(server.output.recv_timeout(Duration::from_secs(20)).is_err());
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = server.child.try_wait().unwrap() {
            assert!(!status.success());
            break;
        }
        assert!(std::time::Instant::now() < deadline, "server did not exit");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn cancellation_is_silent_and_transaction_commit_is_atomic() {
    let mut server = Server::start(true);
    let status = server.tool("agent_status", json!({}));
    let project = &status["result"]["structuredContent"]["project"];
    let edits: Vec<_> = (0..128)
        .map(|n| json!({"op":"add","alias":format!("n{n}"),"kind":"number","position":[0,0]}))
        .collect();
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion":"2026-07-28",
        "io.modelcontextprotocol/clientCapabilities":{}
    });
    server.send(json!({
        "jsonrpc":"2.0","id":"cancel-edit","method":"tools/call","params":{
            "_meta":meta,"name":"agent_edit","arguments":{
                "project":project,"revision":0,
                "request":{"api_version":1,"edits":edits}
            }
        }
    }));
    server.send(json!({
        "jsonrpc":"2.0","method":"notifications/cancelled",
        "params":{"requestId":"cancel-edit"}
    }));

    // Cancellation may race the atomic commit. Either outcome is permitted,
    // but a silent cancellation must never leave a partially committed graph.
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let mut committed = false;
    let mut saw_edit_reply = false;
    let mut attempt = 0;
    loop {
        let id = format!("barrier-{attempt}");
        server.send(json!({
            "jsonrpc":"2.0","id":id,"method":"ping","params":{"_meta":meta}
        }));
        let ready = loop {
            let reply = server.receive();
            if reply["id"] == "cancel-edit" {
                assert!(!saw_edit_reply, "duplicate edit response");
                saw_edit_reply = true;
                committed = reply["result"]["structuredContent"]["committed"] == true;
                continue;
            }
            assert_eq!(reply["id"], id, "unexpected notification response");
            if reply.get("error").is_some() {
                assert_eq!(reply["error"]["code"], 1001);
                break false;
            }
            assert_eq!(reply["result"]["resultType"], "complete");
            break true;
        };
        if ready {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "workspace did not become ready"
        );
        attempt += 1;
        std::thread::sleep(Duration::from_millis(10));
    }
    let status = server.tool("agent_status", json!({}));
    let data = &status["result"]["structuredContent"];
    if committed {
        assert_eq!(data["revision"], 1);
        assert_eq!(data["node_count"], 128);
    } else {
        assert_eq!(data["revision"], 0);
        assert_eq!(data["node_count"], 0);
    }
}

#[test]
fn stdin_eof_shuts_down_idle_process() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nodes-agent"))
        .arg("--empty")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    drop(child.stdin.take());
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("server did not exit on EOF");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn modern_direct_request_and_version_errors() {
    let mut server = Server::start(false);
    server.send(json!({
        "jsonrpc":"2.0","id":"future","method":"server/discover",
        "params":{"_meta":{
            "io.modelcontextprotocol/protocolVersion":"2099-01-01",
            "io.modelcontextprotocol/clientCapabilities":{}
        }}
    }));
    let response = server.receive();
    assert_eq!(response["error"]["code"], -32022);
    assert_eq!(response["error"]["data"]["requested"], "2099-01-01");
    assert_eq!(response["error"]["data"]["supported"][0], "2026-07-28");
    let response = server.tool("agent_status", json!({}));
    assert_eq!(response["result"]["resultType"], "complete");
    let result = &response["result"];
    let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text, result["structuredContent"]);

    server.send(json!({"jsonrpc":"2.0","id":"missing","method":"tools/list"}));
    assert_eq!(server.receive()["error"]["code"], -32602);
    server.send(json!({
        "jsonrpc":"2.0","id":"legacy","method":"initialize",
        "params":{"protocolVersion":"2025-11-25","capabilities":{},
                  "clientInfo":{"name":"fixture","version":"1"}}
    }));
    assert_eq!(server.receive()["error"]["code"], -32602);
    assert_eq!(
        server.request("ping", json!({}))["result"]["resultType"],
        "complete"
    );
}

#[test]
fn malformed_metadata_does_not_select_protocol_era() {
    let mut server = Server::start(false);
    server.send(json!({
        "jsonrpc":"2.0","id":1,"method":"tools/list",
        "params":{"_meta":{
            "io.modelcontextprotocol/protocolVersion":"2026-07-28",
            "io.modelcontextprotocol/clientCapabilities":[]
        }}
    }));
    assert_eq!(server.receive()["error"]["code"], -32602);
    server.send(json!({
        "jsonrpc":"2.0","id":2,"method":"initialize",
        "params":{"protocolVersion":"2025-06-18","capabilities":{},
                  "clientInfo":{"name":"fixture","version":"1"}}
    }));
    assert_eq!(server.receive()["result"]["protocolVersion"], "2025-06-18");
    server.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    server.send(json!({"jsonrpc":"2.0","id":3,"method":"tools/call",
                      "params":{"name":"agent_status"}}));
    let reply = server.receive();
    assert_eq!(reply["result"]["structuredContent"]["revision"], 0);
    assert!(reply["result"].get("resultType").is_none());
}

#[test]
fn malformed_initialized_notification_does_not_unlock_legacy_tools() {
    let mut server = Server::start(false);
    server.send(json!({
        "jsonrpc":"2.0","id":1,"method":"initialize",
        "params":{"protocolVersion":"2025-11-25","capabilities":{},
                  "clientInfo":{"name":"fixture","version":"1"}}
    }));
    assert_eq!(server.receive()["result"]["protocolVersion"], "2025-11-25");
    server.send(json!({
        "jsonrpc":"2.0","method":"notifications/initialized","params":{"_meta":[]}
    }));
    server.send(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
    let reply = server.receive();
    assert_eq!(reply["id"], 2);
    assert_eq!(reply["error"]["code"], -32602);
    server.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    server.send(json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}));
    let reply = server.receive();
    assert_eq!(reply["id"], 3);
    assert_eq!(reply["result"]["tools"].as_array().unwrap().len(), 10);
    assert!(reply["result"].get("resultType").is_none());
}

#[test]
fn modern_completed_request_id_can_be_reused_and_errors_are_correlated() {
    let mut server = Server::start(false);
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion":"2026-07-28",
        "io.modelcontextprotocol/clientCapabilities":{}
    });
    for method in ["ping", "tools/list"] {
        server.send(json!({
            "jsonrpc":"2.0","id":"reusable","method":method,"params":{"_meta":meta}
        }));
        let reply = server.receive();
        assert_eq!(reply["id"], "reusable");
        assert_eq!(reply["result"]["resultType"], "complete");
    }
    server.send(json!({
        "jsonrpc":"2.0","id":"invalid","method":"tools/call",
        "params":{"_meta":meta,"name":"agent_status","arguments":[]}
    }));
    let reply = server.receive();
    assert_eq!(reply["id"], "invalid");
    assert_eq!(reply["error"]["code"], -32602);
    server.send(json!({
        "jsonrpc":"2.0","method":"notifications/cancelled",
        "params":{"requestId":"reusable","reason":42}
    }));
    assert_eq!(
        server.request("ping", json!({}))["result"]["resultType"],
        "complete"
    );
}

#[test]
fn unterminated_frame_is_rejected_on_eof() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nodes-agent"))
        .arg("--empty")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(b"{}").unwrap();
    drop(input);
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("server did not exit after partial frame");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let result = child.wait_with_output().unwrap();
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8_lossy(&result.stderr).contains("unterminated request"));
}

#[test]
fn mixed_envelopes_and_id_bearing_notifications_cannot_select_or_unlock_era() {
    let mut server = Server::start(false);
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {}
    });
    server.send(json!({
        "jsonrpc":"2.0","id":"mixed","method":"ping",
        "params":{"_meta":meta},"result":null
    }));
    let rejected = server.receive();
    assert_eq!(rejected["id"], "mixed");
    assert_eq!(rejected["error"]["code"], -32600);
    for method in ["notifications/initialized", "notifications/cancelled"] {
        server.send(json!({
            "jsonrpc":"2.0","id":method,"method":method,
            "params":{"_meta":meta,"requestId":"mixed"}
        }));
        let rejected = server.receive();
        assert_eq!(rejected["id"], method);
        assert_eq!(rejected["error"]["code"], -32600);
    }
    // Neither invalid frame should have pinned the connection to modern.
    server.send(json!({
        "jsonrpc":"2.0","id":"init","method":"initialize",
        "params":{"protocolVersion":"2025-11-25","capabilities":{},
                  "clientInfo":{"name":"fixture","version":"1"}}
    }));
    assert_eq!(server.receive()["result"]["protocolVersion"], "2025-11-25");

    server.send(json!({
        "jsonrpc":"2.0","method":"notifications/initialized","result":{}
    }));
    server.send(json!({"jsonrpc":"2.0","id":"blocked","method":"tools/list"}));
    let blocked = server.receive();
    assert_eq!(blocked["id"], "blocked");
    assert_eq!(blocked["error"]["code"], -32602);

    server.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    server.send(json!({"jsonrpc":"2.0","id":"ready","method":"tools/list"}));
    let ready = server.receive();
    assert_eq!(ready["id"], "ready");
    assert!(ready["result"]["tools"].is_array());
    assert!(ready["result"].get("resultType").is_none());
}

#[test]
fn discovery_probe_allows_legacy_fallback() {
    let mut server = Server::start(false);
    let discovery = server.request("server/discover", json!({}));
    assert_eq!(discovery["result"]["resultType"], "complete");
    server.send(json!({
        "jsonrpc":"2.0","id":"invalid-init","method":"initialize",
        "params":{"protocolVersion":"2025-11-25","capabilities":[]}
    }));
    let invalid = server.receive();
    assert_eq!(invalid["id"], "invalid-init");
    assert_eq!(invalid["error"]["code"], -32602);
    server.send(json!({
        "jsonrpc":"2.0","id":"fallback","method":"initialize",
        "params":{"protocolVersion":"2025-11-25","capabilities":{},
                  "clientInfo":{"name":"fixture","version":"1"}}
    }));
    assert_eq!(server.receive()["result"]["protocolVersion"], "2025-11-25");
    server.send(json!({
        "jsonrpc":"2.0","method":"notifications/initialized",
        "params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}}
    }));
    server.send(json!({"jsonrpc":"2.0","id":"pending","method":"tools/list"}));
    assert_eq!(server.receive()["error"]["code"], -32602);
    server.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    server.send(json!({"jsonrpc":"2.0","id":"ready","method":"tools/list"}));
    let reply = server.receive();
    assert_eq!(reply["id"], "ready");
    assert!(reply["result"]["tools"].is_array());
    assert!(reply["result"].get("resultType").is_none());
}

#[test]
fn malformed_frames_preserve_correlation_and_recover() {
    let mut server = Server::start(false);
    server.input.write_all(b"\xff\n").unwrap();
    server.input.flush().unwrap();
    assert_eq!(server.receive()["error"]["code"], -32700);
    server.send(json!({"jsonrpc":"2.0","id":"readable","method":false}));
    let response = server.receive();
    assert_eq!(response["id"], "readable");
    assert_eq!(response["error"]["code"], -32600);
    server.send(json!({"jsonrpc":"1.0","method":"notifications/cancelled",
                      "params":{"requestId":"readable"}}));
    server.send(json!({"jsonrpc":"2.0","method":"notifications/cancelled",
                      "params":{"requestId":"readable","reason":false}}));
    let response = server.request("ping", json!({}));
    assert_eq!(response["result"]["resultType"], "complete");
}

#[test]
fn audit_logs_use_stderr_and_closed_stderr_is_nonfatal() {
    let mut server = Server::start_with_stderr(false, Stdio::piped());
    let stderr = server.child.stderr.take().unwrap();
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut line = String::new();
        let mut reader = BufReader::new(stderr);
        reader.read_line(&mut line).unwrap();
        tx.send(line).unwrap();
    });
    let response = server.tool("agent_status", json!({}));
    assert_eq!(response["result"]["isError"], false);
    let log = rx.recv_timeout(Duration::from_secs(20)).unwrap();
    let log: Value = serde_json::from_str(&log).unwrap();
    assert_eq!(log["event"], "agent_tool");
    assert_eq!(log["tool"], "agent_status");

    let mut server = Server::start_with_stderr(false, Stdio::piped());
    drop(server.child.stderr.take());
    let response = server.tool("agent_status", json!({}));
    assert_eq!(response["result"]["isError"], false);
    assert_eq!(
        server.request("ping", json!({}))["result"]["resultType"],
        "complete"
    );
}

#[test]
fn startup_failure_does_not_pollute_stdout() {
    let output = Command::new(env!("CARGO_BIN_EXE_nodes-agent"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("usage: nodes-agent"));
}

#[test]
fn typed_ports_over_actual_agent_tools() {
    let mut server = Server::start(true);
    let status = server.tool("agent_status", json!({}));
    let project = status["result"]["structuredContent"]["project"]
        .as_str()
        .unwrap();
    let edits = server.tool(
        "agent_edit",
        json!({"project":project,"revision":0,"request":{"api_version":1,"edits":[
            {"op":"add","alias":"p","kind":"point","position":[0,0]},
            {"op":"set","node":"p","input":"x","value":2},
            {"op":"set","node":"p","input":"z","value":19},
            {"op":"add","alias":"sum","kind":"add","position":[200,0]},
            {"op":"set","node":"sum","input":"b","value":100}
        ]}}),
    );
    assert_eq!(edits["result"]["isError"], false, "{edits}");
    let aliases = &edits["result"]["structuredContent"]["aliases"];
    let p = aliases["p"].as_str().unwrap();
    let sum = aliases["sum"].as_str().unwrap();
    let connect = server.tool(
        "agent_port_connect",
        json!({"project":project,"revision":1,"to":sum,"input":"a",
            "expected":null,"from":{"node":p,"port":3}}),
    );
    assert_eq!(connect["result"]["isError"], false, "{connect}");
    assert_eq!(connect["result"]["structuredContent"]["revision"], 2);
    let graph = server.tool("agent_port_graph", json!({"project":project,"revision":2}));
    assert_eq!(
        graph["result"]["structuredContent"]["nodes"][1]["inputs"][0]["from"]["port"],
        3
    );
    let output = server.tool(
        "agent_port_output",
        json!({"project":project,"revision":2,"node":sum,"port":0}),
    );
    assert_eq!(output["result"]["isError"], false, "{output}");
    let data = &output["result"]["structuredContent"];
    assert_eq!(data["state"], "ok");
    assert_eq!(data["branch"]["items"][0]["value"], 119.);
    let invalid = server.tool(
        "agent_port_output",
        json!({"project":project,"revision":2,"node":p,"port":99}),
    );
    assert_eq!(invalid["result"]["isError"], true);
}

#[test]
fn port_output_discovery_admits_successful_plane_path_and_null_summaries() {
    let mut server = Server::start(true);
    let status = server.tool("agent_status", json!({}));
    let project = status["result"]["structuredContent"]["project"]
        .as_str()
        .unwrap();
    let advertised = server.request("tools/list", json!({}));
    let output_tool = advertised["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "agent_port_output")
        .unwrap();
    let cases = &output_tool["outputSchema"]["properties"]["branch"]["oneOf"][0]["properties"]["items"]
        ["items"]["oneOf"];
    let summary = cases
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["properties"]["representation"]["const"] == "summary")
        .unwrap();
    let kinds = summary["properties"]["kind"]["enum"].as_array().unwrap();
    let edits = server.tool(
        "agent_edit",
        json!({"project":project,"revision":0,
            "request":{"api_version":1,"edits":[
                {"op":"add","alias":"n","kind":"number","position":[0,0]},
                {"op":"set","node":"n","input":"value","value":7},
                {"op":"add","alias":"path","kind":"construct_path","position":[150,0]},
                {"op":"connect","from":"n","to":"path","input":"tree"},
                {"op":"add","alias":"null","kind":"null_value","position":[0,100]},
                {"op":"add","alias":"o","kind":"point","position":[0,200]},
                {"op":"add","alias":"x","kind":"point","position":[0,260]},
                {"op":"set","node":"x","input":"x","value":1},
                {"op":"add","alias":"y","kind":"point","position":[0,320]},
                {"op":"set","node":"y","input":"y","value":1},
                {"op":"add","alias":"plane","kind":"construct_plane","position":[150,200]},
                {"op":"connect","from":"o","to":"plane","input":"origin"},
                {"op":"connect","from":"x","to":"plane","input":"axis_x"},
                {"op":"connect","from":"y","to":"plane","input":"axis_y"}
            ]}
        }),
    );
    assert_eq!(edits["result"]["isError"], false, "{edits}");
    let aliases = &edits["result"]["structuredContent"]["aliases"];
    let mut miss = Vec::new();
    for (alias, kind) in [("plane", "Plane"), ("path", "Path"), ("null", "Null")] {
        let response = server.tool(
            "agent_port_output",
            json!({
                "project":project,"revision":1,"node":aliases[alias],"port":0
            }),
        );
        assert_eq!(response["result"]["isError"], false, "{response}");
        let data = &response["result"]["structuredContent"];
        assert_eq!(data["state"], "ok");
        let item = &data["branch"]["items"][0];
        assert_eq!(
            item,
            &json!({"kind":kind,"representation":"summary","weight":1})
        );
        if !kinds.contains(&item["kind"]) {
            miss.push(kind);
        }
    }
    let point = server.tool(
        "agent_port_output",
        json!({
            "project":project,"revision":1,"node":aliases["x"],"port":1
        }),
    );
    assert_eq!(point["result"]["isError"], false, "{point}");
    assert_eq!(
        point["result"]["structuredContent"]["branch"]["items"][0],
        json!({"kind":"Number","representation":"value","value":1.0})
    );
    assert!(
        miss.is_empty(),
        "successful summary kind absent from advertised agent schema: {miss:?}"
    );
    assert!(kinds.contains(&json!("Text")));
    for non_summary in ["Number", "Point", "Geometry", "DisplayGeometry", "Any"] {
        assert!(!kinds.contains(&json!(non_summary)));
    }
}
