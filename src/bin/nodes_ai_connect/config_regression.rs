//! Independent expectations for client configs; no real client or home directory.
use super::*;
use crate::files;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

fn literal_launch() -> Launch {
    Launch {
        executable: if cfg!(windows) {
            r"C:\Program Files\設計 データ\O'Neil\nodes-agent.exe".into()
        } else {
            "/opt/設計 データ/O'Neil/nodes-agent".into()
        },
        args: [
            "--profile",
            r"C:\設計 データ\",
            "",
            r#"a"b"#,
            "O'Neil",
            r"\\server\share\設計 data",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
    }
}

#[test]
fn generated_configs_preserve_literal_argument_boundaries() {
    let launch = literal_launch();
    let local = json!({
        "type": "local",
        "command": [
            launch.executable,
            "--profile",
            r"C:\設計 データ\",
            "",
            r#"a"b"#,
            "O'Neil",
            r"\\server\share\設計 data"
        ]
    });
    let stdio = json!({
        "type": "stdio",
        "command": launch.executable,
        "args": [
            "--profile",
            r"C:\設計 データ\",
            "",
            r#"a"b"#,
            "O'Neil",
            r"\\server\share\設計 data"
        ]
    });
    for (client, expected) in [
        (
            Client::OpenCodeV2,
            json!({"mcp": {"servers": {"nodes": local}}}),
        ),
        (Client::OpenCodeV1, json!({"mcp": {"nodes": local}})),
        (Client::Claude, json!({"mcpServers": {"nodes": stdio}})),
        (Client::Cursor, json!({"mcpServers": {"nodes": stdio}})),
    ] {
        let actual: Value = serde_json::from_str(&snippet(client, &launch).unwrap()).unwrap();
        assert_eq!(actual, expected, "{client:?}");
    }
    let generated = snippet(Client::Codex, &launch).unwrap();
    let doc = generated.parse::<toml_edit::DocumentMut>().unwrap();
    assert_codex_entry(&doc, &launch);
}

fn assert_codex_entry(doc: &toml_edit::DocumentMut, launch: &Launch) {
    let entry = &doc["mcp_servers"]["nodes"];
    assert_eq!(entry["command"].as_str(), Some(launch.executable.as_str()));
    let args = entry["args"].as_array().unwrap();
    let actual: Vec<_> = args.iter().map(|value| value.as_str().unwrap()).collect();
    assert_eq!(
        actual,
        [
            "--profile",
            r"C:\設計 データ\",
            "",
            r#"a"b"#,
            "O'Neil",
            r"\\server\share\設計 data",
        ]
    );
}

#[test]
fn codex_preserves_existing_tables_and_every_original_byte() {
    let launch = literal_launch();
    let fixture = include_str!("fixtures/codex-independent.toml");
    let lf = fixture.replace("\r\n", "\n");
    for source in [
        lf.clone(),
        crlf_test_fixture(fixture),
        lf.trim_end_matches('\n').to_owned(),
    ] {
        let added = edit_codex(&source, &launch, Action::Register).unwrap();
        assert!(added.changed);
        assert!(added.after.as_bytes().starts_with(source.as_bytes()));
        assert!(!added.summary.contains("SYNTHETIC_NOT_A_SECRET"));

        let doc = added.after.parse::<toml_edit::DocumentMut>().unwrap();
        assert_eq!(doc["model"].as_str(), Some("fixture-model"));
        assert_eq!(
            doc["mcp_servers"]["other"]["env"]["EXAMPLE"].as_str(),
            Some("SYNTHETIC_NOT_A_SECRET")
        );
        assert_eq!(
            doc["projects"][r"C:\work\project"]["trust_level"].as_str(),
            Some("trusted")
        );
        assert_codex_entry(&doc, &launch);

        let repeated = edit_codex(&added.after, &launch, Action::Register).unwrap();
        assert!(!repeated.changed);
        assert_eq!(repeated.after, added.after);
        let removed = edit_codex(&added.after, &launch, Action::Remove).unwrap();
        assert!(removed.changed);
        assert_eq!(removed.after.as_bytes(), source.as_bytes());
        assert!(!removed.summary.contains("SYNTHETIC_NOT_A_SECRET"));
    }
}

#[test]
fn codex_refuses_unowned_or_unextendable_settings() {
    let launch = literal_launch();
    let fixture = include_str!("fixtures/codex-independent.toml");
    let conflict = format!("{fixture}\n[mcp_servers.nodes]\ncommand = 'other'\n");
    for action in [Action::Register, Action::Remove] {
        let error = edit_codex(&conflict, &launch, action).unwrap_err();
        assert!(!error.contains("SYNTHETIC_NOT_A_SECRET"));
    }
    // Extending a TOML inline table using a later table declaration is invalid.
    let inline = "mcp_servers = { other = { command = 'keep' } }\n";
    assert!(edit_codex(inline, &launch, Action::Register).is_err());
    let removed = edit_codex(inline, &launch, Action::Remove).unwrap();
    assert!(!removed.changed);
    assert_eq!(removed.after, inline);
}

#[test]
fn powershell_declines_lossy_arguments_but_structured_config_remains_available() {
    let mut launch = literal_launch();
    launch.args.clear();
    for client in [Client::OpenCodeV2, Client::Claude, Client::Codex] {
        let global = client == Client::Codex;
        let command = powershell_add(client, &launch, global).unwrap().unwrap();
        assert!(command.contains("O''Neil"));
        for arg in ["", r#"a"b"#, r"C:\space dir\", "a’b", "%PATH%", "a&b"] {
            launch.args = vec![arg.into()];
            assert!(powershell_add(client, &launch, global).unwrap().is_none());
            assert!(snippet(client, &launch).is_ok());
        }
        launch.args.clear();
    }
}

#[cfg(windows)]
#[test]
fn windows_unc_and_unquoted_executable_path_are_literal() {
    let mut launch = literal_launch();
    launch.executable = r"\\server\share\設計 データ\nodes-agent.exe".into();
    let generated = snippet(Client::Codex, &launch).unwrap();
    let doc = generated.parse::<toml_edit::DocumentMut>().unwrap();
    assert_codex_entry(&doc, &launch);

    launch.executable = r#"C:\bad"quote\nodes-agent.exe"#.into();
    assert!(snippet(Client::Codex, &launch).is_err());
    launch.executable = r#""C:\Program Files\nodes-agent.exe""#.into();
    assert!(snippet(Client::OpenCodeV2, &launch).is_err());
}

struct TempFixture(std::path::PathBuf);

impl Drop for TempFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn codex_file_preview_backup_roundtrip_and_stale_refusal() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let stamp = format!(
        "{stamp}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let root = TempFixture(std::env::temp_dir().join(format!(
        "nodes-ai-independent-{}-{stamp}",
        std::process::id()
    )));
    fs::create_dir(&root.0).unwrap();
    let path = root.0.join("config.toml");
    let unrelated = root.0.join("unrelated.txt");
    let source = crlf_test_fixture(include_str!("fixtures/codex-independent.toml"));
    fs::write(&path, &source).unwrap();
    fs::write(&unrelated, b"keep").unwrap();
    let launch = literal_launch();

    let plan = files::prepare(path.clone(), Client::Codex, &launch, Action::Register).unwrap();
    assert!(plan.changed());
    assert_eq!(fs::read(&path).unwrap(), source.as_bytes());
    let applied = plan.apply().unwrap();
    assert!(applied.changed);
    assert_eq!(
        fs::read(applied.backup.unwrap()).unwrap(),
        source.as_bytes()
    );
    let added = fs::read_to_string(&path).unwrap();
    assert!(added.starts_with(&source));
    assert_codex_entry(&added.parse::<toml_edit::DocumentMut>().unwrap(), &launch);

    let plan = files::prepare(path.clone(), Client::Codex, &launch, Action::Remove).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), added);
    let applied = plan.apply().unwrap();
    assert_eq!(fs::read_to_string(applied.backup.unwrap()).unwrap(), added);
    assert_eq!(fs::read(&path).unwrap(), source.as_bytes());

    let pending = files::prepare(path.clone(), Client::Codex, &launch, Action::Register).unwrap();
    let external = format!("{source}\r\n# external edit\r\n");
    fs::write(&path, &external).unwrap();
    assert!(pending.apply().is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), external);
    assert_eq!(fs::read(unrelated).unwrap(), b"keep");
}
