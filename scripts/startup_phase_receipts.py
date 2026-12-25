#!/usr/bin/env python3
"""Developer-only startup phase receipts; never patches the checkout in use."""
import argparse
import ctypes
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import time
import tomllib

RUST = r'''
// Generated measurement-only module in a detached worktree, not product source.
use eframe::egui;
use std::{cell::RefCell, collections::BTreeMap, path::PathBuf, time::{Instant, SystemTime, UNIX_EPOCH}};
struct Trace {
    entry: Instant,
    epoch_ns: u64,
    marks: BTreeMap<&'static str, f64>,
    signal: PathBuf,
    requested: bool,
}
thread_local! { static TRACE: RefCell<Option<Trace>> = const { RefCell::new(None) }; }
pub fn start(entry: Instant) {
    let Some(signal) = std::env::var_os("NODES_STARTUP_PHASE_SIGNAL") else { return; };
    let epoch_ns = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64;
    TRACE.with(|s| *s.borrow_mut() = Some(Trace {
        entry, epoch_ns, marks: BTreeMap::new(), signal: signal.into(), requested: false,
    }));
}
fn record(t: &mut Trace, name: &'static str) {
    let elapsed = t.entry.elapsed().as_secs_f64() * 1000.0;
    t.marks.entry(name).or_insert(elapsed);
}
pub fn mark(name: &'static str) {
    TRACE.with(|s| { if let Some(t) = s.borrow_mut().as_mut() { record(t, name); } });
}
pub fn end_update(ctx: &egui::Context, find_open: bool) {
    TRACE.with(|s| {
        let mut slot = s.borrow_mut();
        let Some(t) = slot.as_mut() else { return; };
        record(t, "first_update_end");
        if !find_open || !t.marks.contains_key("find_action") || t.marks.contains_key("input_readback") { return; }
        record(t, "input_update_end");
        if t.requested {
            let valid = ctx.input(|input| input.events.iter().any(|event| {
                if let egui::Event::Screenshot { image, .. } = event {
                    image.width() > 0 && image.height() > 0 &&
                        image.pixels.first().is_some_and(|first| image.pixels.iter().any(|p| p != first))
                } else { false }
            }));
            if valid {
                record(t, "input_readback");
                // After the final timestamp; no disk I/O inside the measured spans.
                let _ = std::fs::write(&t.signal, b"readback\n");
            }
        } else {
            t.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        if !t.marks.contains_key("input_readback") {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    });
}
pub fn report() -> serde_json::Value {
    TRACE.with(|s| s.borrow().as_ref().map_or(serde_json::Value::Null, |t| {
        serde_json::json!({"schema": 1, "main_epoch_ns": t.epoch_ns, "marks_ms": t.marks})
    }))
}
'''
# Exact, unique anchors. Any source drift aborts instead of guessing.
EDIT = {
    "src/main.rs": [
        ("mod startup;\n", "mod startup;\nmod startup_measure;\n"),
        ("    let process_entry = std::time::Instant::now();",
         "    let process_entry = std::time::Instant::now();\n    startup_measure::start(process_entry);"),
    ],
    "src/startup.rs": [
        ("    let result = eframe::run_native(",
         '    crate::startup_measure::mark("glow_start");\n    let result = eframe::run_native('),
        ("            let inner = NodesApp::new(cc, args.open_file, args.screenshot);",
         '            crate::startup_measure::mark("app_creator_enter");\n            let inner = NodesApp::new(cc, args.open_file, args.screenshot);\n            crate::startup_measure::mark("app_created");'),
    ],
    "src/app.rs": [
        ("        let settings = ui_polish::SettingsSnapshot::load();",
         '        crate::startup_measure::mark("settings_begin");\n        let settings = ui_polish::SettingsSnapshot::load();\n        crate::startup_measure::mark("settings_end");'),
        ("        let loaded_favorites = ui_polish::load_favorites();",
         '        crate::startup_measure::mark("favorites_begin");\n        let loaded_favorites = ui_polish::load_favorites();\n        crate::startup_measure::mark("favorites_end");'),
        ("        let _ui_sample = crate::ui_profile::begin(ctx);",
         '        crate::startup_measure::mark("first_update_begin");\n        let _ui_sample = crate::ui_profile::begin(ctx);'),
        ("            self.find_open = true;\n            self.find_focus = true;",
         '            self.find_open = true;\n            self.find_focus = true;\n            crate::startup_measure::mark("find_action");'),
        ("\n    }\n}\n\n/// Copies the chosen subgraph atomically.",
         "\n        crate::startup_measure::end_update(ctx, self.find_open);\n    }\n}\n\n/// Copies the chosen subgraph atomically."),
        ("fn ordered_kinds() -> Vec<NodeKind> {\n    let mut ordered: Vec<_> = NodeKind::library();\n    ordered.sort_by_key(|kind| category_rank(kind.spec().category));\n    ordered",
         'fn ordered_kinds() -> Vec<NodeKind> {\n    crate::startup_measure::mark("node_list_begin");\n    let mut ordered: Vec<_> = NodeKind::library();\n    ordered.sort_by_key(|kind| category_rank(kind.spec().category));\n    crate::startup_measure::mark("node_list_end");\n    ordered'),
    ],
    "src/node_shelf.rs": [
        ("pub fn categories() -> Vec<&'static str> {\n    group_by_category(&NodeKind::library())\n        .into_iter()\n        .map(|(name, _)| name)\n        .collect()\n}",
         'pub fn categories() -> Vec<&\'static str> {\n    crate::startup_measure::mark("categories_begin");\n    let categories = group_by_category(&NodeKind::library())\n        .into_iter()\n        .map(|(name, _)| name)\n        .collect();\n    crate::startup_measure::mark("categories_end");\n    categories\n}'),
    ],
    "src/ui_profile.rs": [
        ('        "schema": 1,\n        "package_version":',
         '        "schema": 1,\n        "startup_measure": crate::startup_measure::report(),\n        "package_version":'),
    ],
}

def digest(path):
    with Path(path).open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()

def patch_sources(originals):
    patched = {}
    for path, replacements in EDIT.items():
        content = originals[path]
        for old, new in replacements:
            if content.count(old) != 1:
                raise ValueError(f"{path}: anchor absent or ambiguous: {old[:80]}")
            content = content.replace(old, new, 1)
        patched[path] = content
    return patched

def git(repo, *args):
    return subprocess.check_output(["git", "-C", str(repo), *args], text=True).strip()

def prepare(a):
    repo, dest = a.repo.resolve(), a.worktree.resolve()
    if not re.fullmatch(r"[0-9a-f]{40}", a.sha):
        raise ValueError("provide a full commit SHA")
    if dest.exists() or dest.is_relative_to(repo):
        raise ValueError("scratch worktree must be new and outside the source checkout")
    if git(repo, "rev-parse", a.sha + "^{commit}") != a.sha:
        raise ValueError("SHA mismatch")
    originals = {p: subprocess.check_output(["git", "-C", str(repo), "show", f"{a.sha}:{p}"]).decode("utf-8")
                 for p in EDIT}
    patched = patch_sources(originals)  # preflight before worktree creation
    subprocess.run(["git", "-C", str(repo), "worktree", "add", "--detach", str(dest), a.sha], check=True)
    for path, content in patched.items():
        (dest / path).write_bytes(content.encode("utf-8"))
    (dest / "src/startup_measure.rs").write_bytes(RUST.encode("utf-8"))
    manifest = {"schema": 1, "source_sha": a.sha,
                "instrumentation_sha256": digest(__file__),
                "instrumented_files": {p: digest(dest / p) for p in [*EDIT, "src/startup_measure.rs"]}}
    (dest / "startup-measure-manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(f"Scratch only: {dest}; run build --manifest {dest / 'startup-measure-manifest.json'}")

def windows_api():
    from ctypes import wintypes as w
    user = ctypes.WinDLL("user32", use_last_error=True)
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    user.GetForegroundWindow.restype = w.HWND
    user.GetWindowThreadProcessId.argtypes = [w.HWND, ctypes.POINTER(w.DWORD)]
    user.GetWindowThreadProcessId.restype = w.DWORD
    user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
    user.PostMessageW.restype = w.BOOL
    user.keybd_event.argtypes = [w.BYTE, w.BYTE, w.DWORD, ctypes.c_size_t]
    user.keybd_event.restype = None
    kernel.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
    kernel.OpenProcess.restype = w.HANDLE
    kernel.GetProcessTimes.argtypes = [w.HANDLE, *([ctypes.POINTER(w.FILETIME)] * 4)]
    kernel.GetProcessTimes.restype = w.BOOL
    kernel.CloseHandle.argtypes = [w.HANDLE]
    kernel.GetTickCount64.restype = ctypes.c_ulonglong
    return user, kernel, w

def foreground(user, w, pid):
    hwnd = user.GetForegroundWindow()
    owner = w.DWORD()
    if hwnd and user.GetWindowThreadProcessId(hwnd, ctypes.byref(owner)) and owner.value == pid:
        return hwnd
    return None

def creation_ns(kernel, w, pid):
    handle = kernel.OpenProcess(0x1000, False, pid)
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        values = [w.FILETIME() for _ in range(4)]
        if not kernel.GetProcessTimes(handle, *(ctypes.byref(x) for x in values)):
            raise ctypes.WinError(ctypes.get_last_error())
        ticks = (values[0].dwHighDateTime << 32) | values[0].dwLowDateTime
        return (ticks - 116444736000000000) * 100
    finally:
        kernel.CloseHandle(handle)

def ctrl_f(user):
    # Only called for the isolated process while its own window is foreground.
    user.keybd_event(0x11, 0, 0, 0)
    try:
        user.keybd_event(0x46, 0, 0, 0)
        user.keybd_event(0x46, 0, 2, 0)
    finally:
        user.keybd_event(0x11, 0, 2, 0)

def phases(trace, created_ns, launch_ns, clock_ok):
    if not clock_ok or not isinstance(trace, dict) or trace.get("schema") != 1:
        raise ValueError("missing trace or wall/monotonic clock discontinuity")
    marks = trace["marks_ms"]
    if not isinstance(marks, dict) or any(type(v) not in (int, float) or not math.isfinite(v) or v < 0 for v in marks.values()):
        raise ValueError("invalid marks")
    epoch = trace["main_epoch_ns"]
    if type(epoch) is not int or not launch_ns - 2_000_000 <= created_ns <= epoch:
        raise ValueError("inconsistent process creation/main clocks")
    pre = (epoch - created_ns) / 1e6
    def span(begin, end, required=False):
        if begin not in marks or end not in marks:
            if required:
                raise ValueError(f"missing required span: {begin}/{end}")
            return None
        if marks[end] < marks[begin]:
            raise ValueError(f"reversed span: {begin}/{end}")
        return marks[end] - marks[begin]
    required_order = ["glow_start", "app_creator_enter", "settings_begin", "settings_end",
                      "favorites_begin", "favorites_end", "app_created", "first_update_begin"]
    if any(k not in marks for k in required_order) or any(marks[b] < marks[a] for a,b in zip(required_order,required_order[1:])):
        raise ValueError("startup stages missing or out of order")
    span("first_update_begin", "first_update_end", True)
    span("first_update_begin", "find_action", True)
    span("find_action", "input_update_end", True)
    span("input_update_end", "input_readback", True)
    total = pre + marks["input_readback"]
    return {"process_creation_to_main_ms": pre,
            "glow_window_context_envelope_ms": span("glow_start", "app_creator_enter", True),
            "gpu_only_ms": None, "settings_snapshot_ms": span("settings_begin", "settings_end", True),
            "favorites_read_ms": span("favorites_begin", "favorites_end", True),
            "node_registration_ms": None, "node_categories_first_ms": span("categories_begin", "categories_end"),
            "node_list_first_ms": span("node_list_begin", "node_list_end"),
            "app_constructor_ms": span("app_creator_enter", "app_created", True),
            "first_update_end_ms": pre + marks["first_update_end"],
            "input_action_ms": pre + marks["find_action"],
            "input_update_end_ms": pre + marks["input_update_end"],
            "input_readback_proxy_ms": total, "proxy_delta_to_1000_ms": total - 1000,
            "presented_input_ready_ms": None}

def fixture_hash(path):
    files = sorted(p for p in path.rglob("*") if p.is_file())
    h = hashlib.sha256()
    for p in files:
        h.update(json.dumps([p.relative_to(path).as_posix(), digest(p)], ensure_ascii=True).encode())
    return h.hexdigest()

def sample(exe, target, fixture, mode, manifest, boot_id, hardware, binary_hash, prepared=None):
    user, kernel, w = windows_api()
    profile = target / "profile"
    if prepared is None:
        target.mkdir()
        if fixture:
            shutil.copytree(fixture, profile)
        else:
            profile.mkdir()
        profile_hash = fixture_hash(profile)
    else:
        if not profile.is_dir() or (target / "receipt.json").exists() or (target / "ui.json").exists() or (target / "signal.txt").exists():
            raise ValueError("cold profile already used or missing")
        profile_hash = prepared["profile_sha256"]
    signal, report = target / "signal.txt", target / "ui.json"
    env = dict(os.environ, LOCALAPPDATA=str(profile), APPDATA=str(profile),
               XDG_DATA_HOME=str(profile), NODES_STARTUP_PHASE_SIGNAL=str(signal))
    row = {"schema": 1, "mode": mode, "boot_id": boot_id, "hardware": hardware,
           "uptime_ms": int(kernel.GetTickCount64()), "binary_sha256": binary_hash,
           "profile_sha256": profile_hash, "manifest": manifest,
           "cold_preparation": prepared,
           "os": platform.platform(), "status": "failed", "phases": None}
    proc = None
    try:
        wall, mono = time.time_ns(), time.perf_counter_ns()
        proc = subprocess.Popen([str(exe), "--ui-profile", str(report)], env=env, cwd=target)
        created = creation_ns(kernel, w, proc.pid)
        deadline = time.perf_counter() + 30
        next_input = 0.0
        first_send = None
        last_send = None
        while time.perf_counter() < deadline and proc.poll() is None and not signal.exists():
            now = time.perf_counter()
            if now >= next_input and foreground(user, w, proc.pid):
                if first_send is None:
                    first_send = time.perf_counter_ns()
                last_send = time.perf_counter_ns()
                ctrl_f(user)
                next_input = now + 0.1
            time.sleep(0.01)
        observed = time.perf_counter_ns()
        row["first_input_send_from_launch_ms"] = None if first_send is None else (first_send-mono)/1e6
        row["last_input_send_from_launch_ms"] = None if last_send is None else (last_send-mono)/1e6
        row["signal_observed_from_launch_ms"] = (observed-mono)/1e6
        if not signal.exists() or first_send is None:
            raise ValueError("no verified input readback (focus/GUI/timeout)")
        hwnd = foreground(user, w, proc.pid)
        if not hwnd or not user.PostMessageW(hwnd, 0x0010, 0, 0):
            raise ValueError("cannot gracefully close the isolated foreground window")
        if proc.wait(timeout=10) != 0:
            raise ValueError("application exited unsuccessfully")
        drift = abs((time.time_ns()-wall)-(time.perf_counter_ns()-mono))
        row["clock_drift_ms"] = drift/1e6
        row["process_created_epoch_ns"] = created
        row["launcher_epoch_ns"] = wall
        data = json.loads(report.read_text(encoding="utf-8"))
        row["phases"] = phases(data.get("startup_measure"), created, wall, drift < 20_000_000)
        actual_binary_hash = digest(exe)
        row["binary_sha256"] = actual_binary_hash
        if actual_binary_hash != binary_hash:
            raise ValueError("executable differs from build receipt")
        row["status"] = "proxy_measured"
    except (OSError, ValueError, KeyError, TypeError, subprocess.TimeoutExpired) as e:
        row["error"] = str(e)
    finally:
        if proc is not None and proc.poll() is None:
            proc.kill()
            proc.wait()
        (target / "receipt.json").write_text(json.dumps(row, indent=2, allow_nan=False), encoding="utf-8")
    return row

def verify_sources(root, manifest):
    if git(root, "rev-parse", "HEAD") != manifest["source_sha"] or any(
        digest(root / p) != h for p,h in manifest["instrumented_files"].items()):
        raise ValueError("prepared source does not match manifest")

def gui_binary(root):
    """NODES3D, or NODES in checkouts from before the December 2026 rename."""
    manifest = tomllib.loads((Path(root) / "Cargo.toml").read_text(encoding="utf-8"))
    return manifest["package"].get("default-run", "NODES")


def build(a):
    manifest_path = a.manifest.resolve()
    root = manifest_path.parent
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if manifest.get("instrumentation_sha256") != digest(__file__):
        raise ValueError("instrumentation script differs from prepared source")
    verify_sources(root, manifest)
    target = root / "startup-measure-target"
    subprocess.run(["cargo", "build", "--locked", "--release", "--bin", gui_binary(root), "--target-dir", str(target)], cwd=root, check=True)
    verify_sources(root, manifest)
    exe = target / "release" / (gui_binary(root) + (".exe" if os.name == "nt" else ""))
    manifest["build"] = {"binary_sha256": digest(exe), "binary_relative_path": exe.relative_to(root).as_posix(),
                         "rustc": subprocess.check_output(["rustc", "-Vv"], text=True),
                         "cargo": subprocess.check_output(["cargo", "-V"], text=True),
                         "command": f"cargo build --locked --release --bin {gui_binary(root)}", "platform": platform.platform()}
    manifest_path.write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(exe)

def stage_cold(a):
    if os.name != "nt":
        raise ValueError("Windows required")
    out = a.output.resolve()
    fixture = a.fixture.resolve() if a.fixture else None
    if fixture and (not fixture.is_dir() or out.is_relative_to(fixture)):
        raise ValueError("fixture must be a separate directory")
    out.mkdir(parents=True, exist_ok=False)
    sample_dir = out / "sample-001"
    sample_dir.mkdir()
    profile = sample_dir / "profile"
    if fixture:
        shutil.copytree(fixture, profile)
    else:
        profile.mkdir()
    data = {"profile_sha256": fixture_hash(profile), "prepared_epoch_ns": time.time_ns()}
    (out / "cold-prepared.json").write_text(json.dumps(data, indent=2), encoding="utf-8")
    print("Reboot Windows (Restart, not Fast Startup shutdown); do not read or launch the binary or profile before collection.")

def collect(a):
    if os.name != "nt":
        raise ValueError("interactive Windows desktop required, not headless CI")
    if a.mode == "cold" and (a.count != 1 or not a.boot_id):
        raise ValueError("cold: one trial per reboot; supply an operator boot ID")
    if not 1 <= a.count <= 100:
        raise ValueError("count must be 1..100")
    exe, out = a.exe.resolve(), a.output.resolve()
    manifest = json.loads(a.manifest.read_text(encoding="utf-8"))
    if manifest.get("instrumentation_sha256") != digest(__file__):
        raise ValueError("instrumentation script differs from prepared source")
    root = a.manifest.resolve().parent
    build_info = manifest.get("build")
    if not build_info or exe != (root / build_info["binary_relative_path"]).resolve():
        raise ValueError("build receipt absent or executable path mismatch")
    binary_hash = build_info["binary_sha256"]
    fixture = a.fixture.resolve() if a.fixture else None
    if fixture and (not fixture.is_dir() or out.is_relative_to(fixture)):
        raise ValueError("fixture must be a separate directory")
    if a.mode == "cold":
        if fixture is not None:
            raise ValueError("use stage-cold before reboot to copy the fixture")
        prepared = json.loads((out / "cold-prepared.json").read_text(encoding="utf-8"))
        _, kernel, _ = windows_api()
        boot_epoch = time.time_ns() - int(kernel.GetTickCount64()) * 1_000_000
        if boot_epoch <= prepared["prepared_epoch_ns"] + 1_000_000_000:
            raise ValueError("no later reboot observed after profile preparation")
        prepared["estimated_boot_epoch_ns"] = boot_epoch
        # Do not hash executable or settings before this sample: that warms cache.
        row = sample(exe, out / "sample-001", None, a.mode, manifest, a.boot_id, a.hardware, binary_hash, prepared)
        try:
            verify_sources(root, manifest)
        except (ValueError, OSError, subprocess.CalledProcessError) as error:
            row["status"] = "failed"
            row["error"] = str(error)
            (out / "sample-001" / "receipt.json").write_text(json.dumps(row, indent=2, allow_nan=False), encoding="utf-8")
        print(row["status"], row["phases"])
        return
    verify_sources(root, manifest)
    if digest(exe) != binary_hash:
        raise ValueError("executable differs from build receipt")
    out.mkdir(parents=True, exist_ok=False)
    if a.mode == "warm":
        primer = sample(exe, out / "primer", fixture, "primer", manifest, a.boot_id, a.hardware, binary_hash)
        if primer["status"] != "proxy_measured":
            raise ValueError("warm primer failed; no warm evidence")
    for i in range(a.count):
        row = sample(exe, out / f"sample-{i+1:03}", fixture, a.mode, manifest, a.boot_id, a.hardware, binary_hash)
        print(f"{i+1}: {row['status']} {row['phases']}")

def percentile(values, p):
    return sorted(values)[math.ceil(len(values)*p)-1] if values else None

def summarize(rows):
    groups = {}
    for row in rows:
        if row["mode"] not in ("cold", "warm"):
            continue
        identity = json.dumps([row["mode"], row["manifest"]["source_sha"], row["manifest"]["instrumentation_sha256"],
                               row["binary_sha256"], row["profile_sha256"], row["hardware"], row["os"]])
        groups.setdefault(identity, []).append(row)
    result = []
    for identity, group in groups.items():
        mode = group[0]["mode"]
        good = [r for r in group if r["status"] == "proxy_measured"]
        metrics = {}
        for key in sorted({k for r in good for k in r["phases"]}):
            values = [r["phases"][key] for r in good if r["phases"][key] is not None]
            metrics[key] = {"n": len(values), "p50": percentile(values, .5), "p95": percentile(values, .95)}
        boots = [r.get("boot_id") for r in group]
        complete = len(good) == len(group) and len(good) >= (10 if mode == "cold" else 30)
        if mode == "cold":
            epochs = [r.get("cold_preparation", {}).get("estimated_boot_epoch_ns") for r in group if r.get("cold_preparation")]
            distinct_reboots = len(epochs) == len(group) and all(b-a > 2_000_000_000 for a,b in zip(sorted(epochs), sorted(epochs)[1:]))
            complete = complete and all(boots) and len(set(boots)) == len(boots) and distinct_reboots
        p95 = metrics.get("input_readback_proxy_ms", {}).get("p95")
        result.append({"identity": json.loads(identity), "attempts": len(group), "valid": len(good),
                       "failed": len(group)-len(good), "metrics_ms": metrics,
                       "proxy_goal": "insufficient_evidence" if not complete else (
                           "within_1000ms" if p95 is not None and p95 <= 1000 else "over_1000ms"),
                       "physical_presented_input_goal": "unverified"})
    return result

def self_test():
    assert percentile([3, 1, 2], .5) == 2
    assert percentile([3, 1, 2], .95) == 3
    for path, edits in EDIT.items():
        originals = {p: "\n".join(old for old, _ in pairs) for p,pairs in EDIT.items()}
        assert patch_sources(originals)[path] != originals[path]
        originals[path] += edits[0][0]
        try:
            patch_sources(originals)
        except ValueError:
            pass
        else:
            raise AssertionError("ambiguous anchor accepted")
    trace = {"schema":1,"main_epoch_ns":110_000_000,"marks_ms":{
        "glow_start":1,"app_creator_enter":10,"settings_begin":11,"settings_end":12,
        "favorites_begin":13,"favorites_end":14,"app_created":20,"first_update_begin":22,
        "first_update_end":25,"find_action":30,"input_update_end":35,"input_readback":40}}
    receipt = phases(trace, 100_000_000, 99_000_000, True)
    assert receipt["input_readback_proxy_ms"] == 50 and receipt["proxy_delta_to_1000_ms"] == -950
    assert receipt["gpu_only_ms"] is None and receipt["node_registration_ms"] is None
    row = {"mode":"warm","manifest":{"source_sha":"a","instrumentation_sha256":"b"},
           "binary_sha256":"c","profile_sha256":"d","hardware":"test","os":"test",
           "status":"proxy_measured","phases":receipt}
    assert summarize([row])[0]["proxy_goal"] == "insufficient_evidence"
    assert summarize([row]*30)[0]["proxy_goal"] == "within_1000ms"
    assert summarize([row]*30)[0]["physical_presented_input_goal"] == "unverified"
    print("synthetic receipt tests passed; no GUI measurement")

def main():
    p = argparse.ArgumentParser(description=__doc__)
    s = p.add_subparsers(dest="command", required=True)
    prep = s.add_parser("prepare")
    prep.add_argument("--repo", type=Path, required=True)
    prep.add_argument("--sha", required=True)
    prep.add_argument("--worktree", type=Path, required=True)
    b = s.add_parser("build")
    b.add_argument("--manifest", type=Path, required=True)
    sc = s.add_parser("stage-cold")
    sc.add_argument("--output", type=Path, required=True)
    sc.add_argument("--fixture", type=Path)
    c = s.add_parser("collect")
    for name in ("exe","manifest","output"):
        c.add_argument("--"+name, required=True, type=Path)
    c.add_argument("--fixture", type=Path)
    c.add_argument("--mode", choices=["cold","warm"], required=True)
    c.add_argument("--count", type=int, required=True)
    c.add_argument("--boot-id")
    c.add_argument("--hardware", required=True, help="CPU/GPU/driver/RAM/power/DPI/storage; operator declared")
    q = s.add_parser("summarize")
    q.add_argument("roots", nargs="+", type=Path)
    s.add_parser("self-test")
    a = p.parse_args()
    if a.command == "prepare":
        prepare(a)
    elif a.command == "build":
        build(a)
    elif a.command == "stage-cold":
        stage_cold(a)
    elif a.command == "collect":
        collect(a)
    elif a.command == "summarize":
        paths = {f.resolve() for r in a.roots for f in r.rglob("receipt.json")}
        print(json.dumps(summarize([json.loads(f.read_text(encoding="utf-8")) for f in sorted(paths)]), indent=2, allow_nan=False))
    else:
        self_test()

if __name__ == "__main__":
    main()
