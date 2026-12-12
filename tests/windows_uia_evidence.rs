//! Independent Windows UIA evidence contract. No desktop or Windows APIs in CI.
//! Synthetic tests exercise the validator, not the NODES accessibility provider.

use serde::Deserialize;
use std::{collections::HashSet, env, fs::File, io::Read, path::Path};

const STAGES: [&str; 5] = ["add", "wire", "value", "error", "save"];
const MAX_EVIDENCE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Element {
    parent: Option<usize>,
    process_id: u32,
    runtime_id: String,
    automation_id: String,
    control_type: String,
    name: String,
    help_text: String,
    value: Option<String>,
    is_enabled: bool,
    is_offscreen: bool,
    is_keyboard_focusable: bool,
    has_keyboard_focus: bool,
}

impl Element {
    fn contains(&self, term: &str) -> bool {
        self.name.contains(term)
            || self.help_text.contains(term)
            || self
                .value
                .as_deref()
                .is_some_and(|value| value.contains(term))
    }

    fn visible(&self) -> bool {
        !self.is_offscreen
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    schema: u32,
    stage: String,
    source_sha: String,
    exe_sha256: String,
    process_id: u32,
    process_start_utc: String,
    captured_utc: String,
    focused_runtime_id: String,
    truncated: bool,
    nodes: Vec<Element>,
}

fn require(ok: bool, message: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(message.to_owned()) }
}

fn hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// The capture script emits fixed-width UTC round-trip timestamps. The test
// checks the format and ordering, not the accuracy of the operator's clock.
fn utc(value: &str) -> bool {
    value.len() == 28
        && value.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            10 => b == b'T',
            13 | 16 => b == b':',
            19 => b == b'.',
            27 => b == b'Z',
            _ => b.is_ascii_digit(),
        })
}

fn verify_snapshot(snapshot: &Snapshot, expected_stage: &str) -> Result<(), String> {
    require(snapshot.schema == 1, "unsupported schema")?;
    require(snapshot.stage == expected_stage, "wrong stage")?;
    require(!snapshot.truncated, "truncated tree")?;
    require(
        hex(&snapshot.source_sha, 40) && hex(&snapshot.exe_sha256, 64),
        "invalid source/executable hash",
    )?;
    require(
        utc(&snapshot.process_start_utc)
            && utc(&snapshot.captured_utc)
            && snapshot.process_start_utc <= snapshot.captured_utc,
        "invalid capture timestamps",
    )?;
    require(
        snapshot.nodes.len() > 1 && snapshot.nodes.len() <= 10_000,
        "empty/root-only/oversized tree",
    )?;
    require(snapshot.process_id != 0, "invalid process")?;
    let root = &snapshot.nodes[0];
    require(
        root.parent.is_none()
            && root.control_type == "ControlType.Window"
            && root.name.contains("NODES"),
        "missing NODES window root",
    )?;
    let mut runtime_ids = HashSet::new();
    for (index, node) in snapshot.nodes.iter().enumerate() {
        require(
            !node.runtime_id.is_empty() && runtime_ids.insert(node.runtime_id.as_str()),
            "empty or duplicate UIA runtime identity",
        )?;
        require(
            node.process_id == snapshot.process_id,
            "foreign-process element",
        )?;
        require(
            index == 0 || node.parent.is_some_and(|parent| parent < index),
            "invalid parent index",
        )?;
        require(
            node.control_type.starts_with("ControlType.")
                && node.control_type.len() > "ControlType.".len(),
            "missing control role",
        )?;
        require(
            node.runtime_id.len() <= 16_384
                && node.automation_id.len() <= 16_384
                && node.name.len() <= 16_384
                && node.help_text.len() <= 16_384
                && node
                    .value
                    .as_ref()
                    .is_none_or(|value| value.len() <= 16_384),
            "oversized text",
        )?;
    }
    let mut focused = snapshot.nodes.iter().filter(|node| node.has_keyboard_focus);
    let focus = focused.next().ok_or("no focused element")?;
    require(focused.next().is_none(), "multiple focused elements")?;
    require(
        focus.runtime_id == snapshot.focused_runtime_id,
        "tree focus differs from native focused element",
    )?;
    require(
        focus.parent.is_some()
            && focus.visible()
            && focus.is_enabled
            && focus.is_keyboard_focusable
            && !focus.name.trim().is_empty()
            && !matches!(
                focus.control_type.as_str(),
                "ControlType.Window" | "ControlType.Pane" | "ControlType.Text"
            ),
        "focus must be a named visible enabled keyboard control, not a window or label",
    )?;
    let named = |term: &str| {
        snapshot.nodes[1..]
            .iter()
            .any(|node| node.visible() && node.name.contains(term))
    };
    match expected_stage {
        "add" => require(focus.name.contains("箱"), "Box node not focused"),
        "wire" => require(
            focus.name.contains("入力")
                && focus.name.contains("形状")
                && focus.contains("接続済み")
                && (focus.contains("Mesh") || focus.contains("メッシュ"))
                && snapshot.nodes[1..].iter().any(|node| {
                    node.visible() && node.name.contains("箱") && node.name.contains("出力")
                })
                && named("移動"),
            "named input, mesh type, connected state or source/output context missing",
        ),
        "value" => require(
            (focus.name.contains('X') || focus.name.contains('x'))
                && matches!(
                    focus.control_type.as_str(),
                    "ControlType.Edit" | "ControlType.Slider" | "ControlType.Spinner"
                )
                && focus
                    .value
                    .as_deref()
                    .and_then(|value| value.parse::<f64>().ok())
                    == Some(20.0),
            "focused X control must expose numeric value 20",
        ),
        "error" => require(
            (focus.name.contains("エラー") || focus.name.contains("式"))
                && named("エラー")
                && named("式"),
            "error or affected expression is not exposed",
        ),
        "save" => require(
            focus.name.contains("保存") || focus.name.contains("ファイル名"),
            "save dialog control not focused",
        ),
        _ => Err("unknown stage".into()),
    }
}

fn verify_run(
    snapshots: &[Snapshot],
    expected_sha: &str,
    expected_exe: &str,
) -> Result<(), String> {
    require(hex(expected_sha, 40), "invalid expected SHA")?;
    require(hex(expected_exe, 64), "invalid expected executable hash")?;
    require(snapshots.len() == STAGES.len(), "missing stages")?;
    let first = &snapshots[0];
    for (index, (snapshot, stage)) in snapshots.iter().zip(STAGES).enumerate() {
        verify_snapshot(snapshot, stage).map_err(|error| format!("{stage}: {error}"))?;
        require(snapshot.source_sha == expected_sha, "wrong source SHA")?;
        require(snapshot.exe_sha256 == expected_exe, "wrong executable hash")?;
        require(
            snapshot.exe_sha256 == first.exe_sha256
                && snapshot.process_id == first.process_id
                && snapshot.process_start_utc == first.process_start_utc,
            "mixed executables or process sessions",
        )?;
        require(
            index == 0 || snapshots[index - 1].captured_utc < snapshot.captured_utc,
            "duplicate or out-of-order capture",
        )?;
    }
    Ok(())
}

fn fixture() -> Vec<Snapshot> {
    let sha = "a".repeat(40);
    let hash = "b".repeat(64);
    STAGES
        .iter()
        .enumerate()
        .map(|(i, stage)| {
            let element = |id: &str, name: &str, role: &str, value: Option<&str>, focused: bool| {
                serde_json::json!({
                    "parent": 0, "process_id": 4242, "control_type": role,
                    "runtime_id": id, "automation_id": "",
                    "name": name, "help_text": "", "value": value,
                    "is_enabled": true, "is_offscreen": false,
                    "is_keyboard_focusable": focused, "has_keyboard_focus": focused
                })
            };
            let mut root = element("0", "NODES", "ControlType.Window", None, false);
            root["parent"] = serde_json::Value::Null;
            let (name, role, value) = match *stage {
                "add" => ("箱", "ControlType.Button", None),
                "wire" => (
                    "移動、形状の入力、Mesh、接続済み",
                    "ControlType.Button",
                    None,
                ),
                "value" => ("X", "ControlType.Edit", Some("20")),
                "error" => ("式 エラー", "ControlType.Button", None),
                "save" => ("ファイル名", "ControlType.Edit", None),
                _ => unreachable!(),
            };
            serde_json::from_value(serde_json::json!({
                "schema": 1, "stage": stage, "source_sha": sha, "exe_sha256": hash,
                "process_id": 4242, "process_start_utc": "2026-12-08T08:00:00.0000000Z",
                "captured_utc": format!("2026-12-08T08:01:0{i}.0000000Z"),
                "truncated": false, "focused_runtime_id": "1",
                "nodes": [
                    root, element("1", name, role, value, true),
                    element("2", "箱の出力", "ControlType.Button", None, false),
                    element("3", "移動", "ControlType.Button", None, false)
                ]
            }))
            .unwrap()
        })
        .collect()
}

#[test]
fn accepts_complete_synthetic_run_and_rejects_missing_or_reordered_stage() {
    let mut snapshots = fixture();
    assert!(verify_run(&snapshots, &"a".repeat(40), &"b".repeat(64)).is_ok());
    snapshots.swap(0, 1);
    assert!(verify_run(&snapshots, &"a".repeat(40), &"b".repeat(64)).is_err());
    snapshots.pop();
    assert!(verify_run(&snapshots, &"a".repeat(40), &"b".repeat(64)).is_err());
}

#[test]
fn rejects_root_only_truncated_or_foreign_tree() {
    let base = fixture();
    let mut truncated = base[0].clone();
    truncated.truncated = true;
    assert!(verify_snapshot(&truncated, "add").is_err());
    let mut root_only = base[0].clone();
    root_only.nodes.truncate(1);
    assert!(verify_snapshot(&root_only, "add").is_err());
    let mut foreign = base[0].clone();
    foreign.nodes[1].process_id = 99;
    assert!(verify_snapshot(&foreign, "add").is_err());
    foreign.nodes[1].process_id = foreign.process_id;
    foreign.nodes[1].parent = Some(1);
    assert!(verify_snapshot(&foreign, "add").is_err());
}

#[test]
fn rejects_inaccessible_or_ambiguous_focus() {
    let base = fixture();
    for case in 0..8 {
        let mut snapshot = base[0].clone();
        match case {
            0 => snapshot.nodes[1].has_keyboard_focus = false,
            1 => snapshot.nodes[2].has_keyboard_focus = true,
            2 => snapshot.nodes[1].is_offscreen = true,
            3 => snapshot.nodes[1].is_enabled = false,
            4 => snapshot.nodes[1].control_type = "ControlType.Text".into(),
            5 => snapshot.nodes[1].is_keyboard_focusable = false,
            6 => snapshot.focused_runtime_id = "2".into(),
            7 => snapshot.nodes[2].runtime_id = "1".into(),
            _ => unreachable!(),
        }
        assert!(verify_snapshot(&snapshot, "add").is_err(), "case {case}");
    }
}

#[test]
fn rejects_wrong_connection_value_error_and_save_controls() {
    let mut snapshots = fixture();
    snapshots[1].nodes[1].name = "移動、形状の入力、Mesh、未接続".into();
    assert!(verify_snapshot(&snapshots[1], "wire").is_err());
    snapshots[1].nodes[1].name = "移動、形状の入力、接続済み".into();
    assert!(verify_snapshot(&snapshots[1], "wire").is_err());
    snapshots[2].nodes[1].value = Some("200".into());
    assert!(verify_snapshot(&snapshots[2], "value").is_err());
    snapshots[3].nodes[1].name = "式".into();
    assert!(verify_snapshot(&snapshots[3], "error").is_err());
    snapshots[4].nodes[1].name = "キャンセル".into();
    assert!(verify_snapshot(&snapshots[4], "save").is_err());
}

#[test]
fn rejects_stale_mixed_or_unidentified_evidence() {
    let base = fixture();
    assert!(verify_run(&base, &"c".repeat(40), &"b".repeat(64)).is_err());
    assert!(verify_run(&base, &"a".repeat(40), &"c".repeat(64)).is_err());
    for case in 0..4 {
        let mut snapshots = base.clone();
        match case {
            0 => snapshots[2].exe_sha256 = "c".repeat(64),
            1 => snapshots[2].process_start_utc = "2026-12-08T07:00:00.0000000Z".into(),
            2 => snapshots[2].captured_utc = snapshots[1].captured_utc.clone(),
            3 => snapshots[2].source_sha = "c".repeat(40),
            _ => unreachable!(),
        }
        assert!(verify_run(&snapshots, &"a".repeat(40), &"b".repeat(64)).is_err());
    }
}

#[test]
#[ignore = "requires five actual interactive Windows UIA snapshots; never count synthetic CI as native proof"]
fn verify_interactive_windows_evidence() {
    let directory = env::var_os("NODES_UIA_EVIDENCE").expect("set NODES_UIA_EVIDENCE");
    let expected_sha = env::var("NODES_UIA_SOURCE_SHA").expect("set NODES_UIA_SOURCE_SHA");
    let expected_exe = env::var("NODES_UIA_EXE_SHA256").expect("set NODES_UIA_EXE_SHA256");
    let snapshots: Vec<Snapshot> = STAGES
        .iter()
        .map(|stage| {
            let path = Path::new(&directory).join(format!("{stage}.json"));
            let mut bytes = Vec::new();
            File::open(&path)
                .unwrap_or_else(|error| panic!("{path:?}: {error}"))
                .take(MAX_EVIDENCE_BYTES + 1)
                .read_to_end(&mut bytes)
                .unwrap_or_else(|error| panic!("{path:?}: {error}"));
            assert!(
                bytes.len() as u64 <= MAX_EVIDENCE_BYTES,
                "{path:?}: oversized"
            );
            serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{path:?}: {error}"))
        })
        .collect();
    verify_run(&snapshots, &expected_sha, &expected_exe).expect("UIA acceptance evidence failed");
}
