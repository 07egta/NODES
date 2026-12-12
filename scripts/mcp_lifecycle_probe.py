#!/usr/bin/env python3
"""Opt-in black-box nodes-agent lifecycle audit (stdlib only; no product hooks).

Build the exact target revision: cargo build --locked --bin nodes-agent
Run: python scripts/mcp_lifecycle_probe.py --agent target/debug/nodes-agent --sha <git HEAD>
On Windows use target/debug/nodes-agent.exe. JSON output is evidence, not a CI pass.
Exit: 0 observed gates pass; 1 failure; 2 insufficient evidence or setup error.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import queue
import subprocess
import tempfile
import threading
import time

LIMIT = 6.5  # Proposed observation bound: 5s cooperative budget + 1.5s slack.
META = {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {}}


def ms(start):
    return round((time.monotonic() - start) * 1000, 1)


def frame(rid, method, params=None):
    return {"jsonrpc": "2.0", "id": rid, "method": method,
            "params": {**(params or {}), "_meta": META}}


def tool(rid, name, args=None):
    return frame(rid, "tools/call", {"name": name, "arguments": args or {}})


def fixture(path, count):
    # Parameter ranges from src/bio_patterns.rs; no executable/file nodes.
    nodes = [{"id": i, "kind": "reaction_diffusion", "name": "lifecycle",
              "position": [0, i * 20], "params": {"side": 64, "spacing": 2,
              "steps": 200, "feed": .035, "kill": .06, "threshold": .15,
              "seed": i + 1}, "inputs": {}, "preview": False}
             for i in range(count)]
    path.write_text(json.dumps({"schema_version": 1, "name": "MCP lifecycle",
        "graph": {"nodes": nodes, "next_id": count}, "pan": [0, 0], "zoom": 1}),
        encoding="utf-8")


class Agent:
    def __init__(self, executable, project, stall=False):
        self.p = subprocess.Popen([str(executable), str(project)], stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.PIPE, bufsize=0)
        self.messages, self.audit = queue.Queue(), []
        self.wire_sizes = {}
        self.first_byte = threading.Event()
        self.pipe_capacity = None
        if stall and os.name == "posix":
            try:
                import fcntl
                fcntl.fcntl(self.p.stdout, fcntl.F_SETPIPE_SZ, 4096)
                self.pipe_capacity = fcntl.fcntl(self.p.stdout, fcntl.F_GETPIPE_SZ)
            except (AttributeError, OSError):
                pass
        def out():
            if stall:
                if self.p.stdout.read(1):
                    self.first_byte.set()
                return  # Deliberately keep the read end open, without draining.
            import io
            with io.BufferedReader(self.p.stdout) as stream:
                for raw in stream:
                    try:
                        message = json.loads(raw)
                        if isinstance(message, dict) and isinstance(message.get("id"), (str, int)):
                            self.wire_sizes[message["id"]] = len(raw)
                        self.messages.put(message)
                    except ValueError:
                        self.messages.put({"bad_stdout": repr(raw[:200])})
            self.messages.put(None)
        def err():
            import io
            with io.BufferedReader(self.p.stderr) as stream:
                for raw in stream:
                    try:
                        self.audit.append(json.loads(raw))
                    except ValueError:
                        self.audit.append({"diagnostic": raw.decode(errors="replace")[:500]})
        self.threads = [threading.Thread(target=f, daemon=True) for f in (out, err)]
        for t in self.threads:
            t.start()

    def send(self, msg):
        data = (json.dumps(msg, separators=(",", ":")) + "\n").encode()
        # All outbound fixture frames are small; handle partial pipe writes.
        while data:
            n = self.p.stdin.write(data)
            if not n:
                raise BrokenPipeError("short stdin write")
            data = data[n:]

    def recv(self, deadline):
        try:
            msg = self.messages.get(timeout=max(0, deadline - time.monotonic()))
        except queue.Empty as exc:
            raise TimeoutError("protocol deadline") from exc
        if msg is None or "bad_stdout" in msg:
            raise RuntimeError(f"unexpected stdout: {msg}")
        return msg

    def eof(self):
        if not self.p.stdin.closed:
            self.p.stdin.close()

    def snapshot(self):
        alive = self.p.poll() is None
        threads = None if alive else 0
        if alive and os.path.isdir(f"/proc/{self.p.pid}/task"):
            try:
                threads = len(os.listdir(f"/proc/{self.p.pid}/task"))
            except OSError:
                pass
        return {"direct_child_alive": alive, "direct_child_threads": threads}

    def finish(self, deadline):
        self.eof()
        killed = False
        try:
            self.p.wait(timeout=max(0, deadline - time.monotonic()))
        except subprocess.TimeoutExpired:
            killed = True
            before = self.snapshot()
            self.p.kill()
            self.p.wait(timeout=5)
        else:
            before = self.snapshot()
        for t in self.threads:
            t.join(timeout=2)
        for stream in (self.p.stdout, self.p.stderr):
            if not stream.closed:
                stream.close()
        return {"forced_kill": killed, "before_cleanup": before,
                "after_cleanup": self.snapshot(), "exit_code": self.p.returncode,
                "host_reader_threads_alive": sum(t.is_alive() for t in self.threads)}


def data(reply, rid):
    if reply.get("id") != rid or reply.get("result", {}).get("isError") is not False:
        raise RuntimeError(f"unexpected tool result: {reply}")
    return reply["result"]["structuredContent"]


def evaluate_case(executable, project, count, mode):
    a = Agent(executable, project)
    row = {"case": mode, "verdict": "INCONCLUSIVE"}
    start = time.monotonic()
    try:
        a.send(tool("initial", "agent_status"))
        initial = data(a.recv(time.monotonic() + 20), "initial")
        if initial["node_count"] != count or initial["evaluated"]:
            raise RuntimeError("fixture rejected or unexpectedly already evaluated")
        args = {"project": initial["project"], "revision": initial["revision"]}
        start = time.monotonic()
        a.send(tool("work", "agent_evaluate", args))
        if mode == "timeout":
            reply = a.recv(start + LIMIT)
            row["response_ms"] = ms(start)
            if reply.get("id") != "work":
                raise RuntimeError("wrong response ID")
            result = reply.get("result", {})
            if result.get("isError") is True and "cooperative timeout" in json.dumps(result):
                a.send(tool("after-timeout", "agent_status"))
                state = data(a.recv(time.monotonic() + LIMIT), "after-timeout")
                row["revision_unchanged"] = state["revision"] == initial["revision"]
                row["evaluated_after"] = state["evaluated"]
                row["verdict"] = ("PASS" if row["response_ms"] >= 4500 and
                    row["revision_unchanged"] and state["evaluated"] is False else "FAIL")
            else:
                row["reason"] = "no verified cooperative timeout; workload may be too short"
                row["tool_is_error"] = result.get("isError")
        else:
            a.send(frame("busy-proof", "ping"))
            proof = a.recv(start + LIMIT)
            row["busy_proof_ms"] = ms(start)
            if proof.get("id") != "busy-proof" or proof.get("error", {}).get("code") != 1001:
                row["reason"] = "request did not demonstrably overlap probe"
                return row
            trigger = time.monotonic()
            if mode == "eof":
                a.eof()
                try:
                    a.p.wait(timeout=LIMIT)
                except subprocess.TimeoutExpired as exc:
                    raise TimeoutError("EOF did not exit") from exc
                row["exit_ms"] = ms(trigger)
            else:
                a.send({"jsonrpc": "2.0", "method": "notifications/cancelled",
                        "params": {"requestId": "work", "reason": "fixture"}})
                index = 0
                while True:
                    rid = f"status-{index}"
                    a.send(tool(rid, "agent_status"))
                    reply = a.recv(trigger + LIMIT)
                    if reply.get("id") == "work":
                        row["late_work_reply"] = True  # commit/cancel race; not a pass
                        reply = a.recv(trigger + LIMIT)
                    if reply.get("id") == rid and reply.get("error", {}).get("code") == 1001:
                        index += 1
                        time.sleep(.02)
                        continue
                    state = data(reply, rid)
                    row["recovery_ms"] = ms(trigger)
                    row["revision_unchanged"] = state["revision"] == initial["revision"]
                    row["evaluated_after"] = state["evaluated"]
                    if not row["revision_unchanged"]:
                        row["verdict"] = "FAIL"
                    break
    except TimeoutError as exc:
        row.update(verdict="FAIL", reason=str(exc), elapsed_ms=ms(start),
                   at_deadline=a.snapshot())
    except (RuntimeError, OSError, KeyError) as exc:
        row["reason"] = str(exc)
    finally:
        # On timeout kill immediately, do not silently extend the deadline.
        deadline = time.monotonic() + (0 if "at_deadline" in row else LIMIT)
        row["cleanup"] = a.finish(deadline)
        row["evaluation_audit"] = [x for x in a.audit if isinstance(x, dict)
            and x.get("event") == "agent_tool" and x.get("tool") == "agent_evaluate"]
        remaining = []
        while not a.messages.empty():
            remaining.append(a.messages.get_nowait())
        late = any(isinstance(x, dict) and x.get("id") == "work" for x in remaining)
        row["late_work_reply"] = row.get("late_work_reply", False) or late
        if mode in ("cancel", "eof") and row["verdict"] != "FAIL":
            audit = row["evaluation_audit"]
            cancelled = len(audit) == 1 and audit[0].get("ok") is False
            observed = (mode == "eof" and "exit_ms" in row and a.p.returncode == 0
                        or mode == "cancel" and row.get("revision_unchanged")
                        and row.get("evaluated_after") is False)
            if "busy_proof_ms" in row and observed and cancelled and not row["late_work_reply"]:
                row["verdict"] = "PASS"
        if row["cleanup"]["forced_kill"]:
            row["verdict"] = "FAIL"
    return row


def backpressure(executable, close_stdout=False):
    control = Agent(executable, "--empty")
    try:
        control.send(frame("list", "tools/list"))
        reply = control.recv(time.monotonic() + 20)
        if reply.get("id") != "list" or "tools" not in reply.get("result", {}):
            raise RuntimeError("tools/list control failed")
        wire_bytes = control.wire_sizes["list"]
    finally:
        control.finish(time.monotonic() + LIMIT)
    a = Agent(executable, "--empty", stall=True)
    row = {"case": "both_pipes_closed" if close_stdout else "stdout_backpressure_eof",
           "verdict": "INCONCLUSIVE", "control_wire_bytes": wire_bytes,
           "pipe_capacity_bytes": a.pipe_capacity}
    try:
        a.send(frame("list", "tools/list"))
        if not a.first_byte.wait(20):
            row["reason"] = "response never started"
            return row
        start = time.monotonic()
        if close_stdout:
            a.threads[0].join(timeout=1)
            a.p.stdout.close()
        a.eof()
        try:
            a.p.wait(timeout=LIMIT)
        except subprocess.TimeoutExpired:
            row.update(verdict="FAIL", reason="client EOF did not stop blocked stdout writer",
                       exit_wait_ms=ms(start), at_deadline=a.snapshot())
        else:
            row["exit_wait_ms"] = ms(start)
            if close_stdout or (a.pipe_capacity is not None and wire_bytes > a.pipe_capacity + 1):
                row["verdict"] = "PASS"
            else:
                row["reason"] = "response may have fit in pipe; blocking unproven"
    finally:
        row["cleanup"] = a.finish(time.monotonic())
    return row


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--agent", type=Path, required=True)
    p.add_argument("--sha", required=True, help="source SHA label; verify checkout/build separately")
    p.add_argument("--nodes", type=int, choices=(32, 128, 256, 512), default=256)
    args = p.parse_args()
    if len(args.sha) != 40 or any(c not in "0123456789abcdefABCDEF" for c in args.sha):
        p.error("--sha must be the full 40-character source SHA")
    exe = args.agent.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="nodes-mcp-lifecycle-") as tmp:
        project = Path(tmp) / "fixture.morph"
        fixture(project, args.nodes)
        before = hashlib.sha256(project.read_bytes()).hexdigest()
        results = [evaluate_case(exe, project, args.nodes, m) for m in ("timeout", "cancel", "eof")]
        results.extend(backpressure(exe, close_stdout=x) for x in (False, True))
        unchanged = hashlib.sha256(project.read_bytes()).hexdigest() == before
    report = {"source_sha_label": args.sha, "binary_sha256": hashlib.sha256(exe.read_bytes()).hexdigest(),
              "platform": os.name, "fixture_nodes": args.nodes, "fixture_sha256": before,
              "source_unchanged": unchanged, "observation_limit_s": LIMIT, "cases": results,
              "limitations": "Direct process/thread count only; no detached descendants or internal task count observed. A short/racing evaluation is inconclusive."}
    print(json.dumps(report, indent=2))
    if not unchanged or any(r["verdict"] == "FAIL" for r in results):
        return 1
    return 0 if all(r["verdict"] == "PASS" for r in results) else 2


if __name__ == "__main__":
    raise SystemExit(main())
