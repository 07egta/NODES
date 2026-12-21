"""Development-only external agent session for nodes-cli workflow v1."""
import argparse
import copy
import hashlib
import json
import math
from pathlib import Path
import subprocess
import sys
import threading
import time


class Halt(Exception):
    pass


def canonical(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"),
                      allow_nan=False).encode("utf-8")


def digest(value):
    return hashlib.sha256(canonical(value)).hexdigest()


def read_json(path):
    with path.open("rb") as stream:
        raw = stream.read(1_048_577)
    if len(raw) > 1_048_576:
        raise Halt("plan_size_limit")
    return json.loads(raw, parse_constant=lambda x: (_ for _ in ()).throw(ValueError(x)))


def bounded_child(argv, deadline, remaining_bytes, cancelled):
    """Cap retained stdout+stderr, stop trusted CLI child on budget/cancel."""
    proc = subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    buffers = [bytearray(), bytearray()]
    lock = threading.Lock()
    overflow = threading.Event()

    def drain(pipe, target):
        with pipe:
            while chunk := pipe.read1(8192):
                with lock:
                    left = remaining_bytes - sum(map(len, buffers))
                    target.extend(chunk[:max(0, left)])
                    if len(chunk) > left:
                        overflow.set()
                        return

    threads = [threading.Thread(target=drain, args=(pipe, buf), daemon=True)
               for pipe, buf in zip((proc.stdout, proc.stderr), buffers)]
    for thread in threads:
        thread.start()
    reason = None
    try:
        while proc.poll() is None:
            if overflow.is_set():
                reason = "response_budget"
            elif cancelled():
                reason = "cancelled"
            elif time.monotonic() >= deadline:
                reason = "deadline"
            if reason:
                proc.kill()
                break
            time.sleep(0.01)
    finally:
        if proc.poll() is None:
            proc.kill()
        proc.wait()
        for thread in threads:
            thread.join(timeout=1)
    if any(thread.is_alive() for thread in threads):
        reason = "pipe_not_closed"
    elif overflow.is_set():
        reason = "response_budget"
    elif reason is None and cancelled():
        reason = "cancelled"
    elif reason is None and time.monotonic() >= deadline:
        reason = "deadline"
    return proc.returncode, bytes(buffers[0]), sum(map(len, buffers)), reason


class Session:
    """Trusted caller supplies candidate edits only; goals and paths stay fixed."""
    def __init__(self, cli, workspace, template, *, max_calls=8, seconds=120,
                 response_bytes=4_194_304):
        if (type(max_calls) is not int or not 1 <= max_calls <= 64
                or not math.isfinite(seconds) or not 0 < seconds <= 600
                or type(response_bytes) is not int or not 1 <= response_bytes <= 16_777_216):
            raise ValueError("invalid session budget")
        self.cli = list(cli)
        self.root = Path(workspace).resolve()
        self.plan = copy.deepcopy(template)
        self.plan.pop("candidates")
        if self.plan.get("source") is not None:
            raise ValueError("new graph only")
        self.names = [self.plan["save"]] + [e["file"] for e in self.plan["exports"]]
        if (len(set(n.casefold() for n in self.names)) != len(self.names)
                or any(not n or n in (".", "..") or any(c in n for c in "/\\:")
                       or n.casefold() in ("agent-plan.json", "agent-cancel.flag") for n in self.names)):
            raise ValueError("invalid output name")
        self.root.mkdir(parents=False, exist_ok=False)
        self.cancel = self.root / "agent-cancel.flag"
        self.plan["cancel_file"] = self.cancel.name
        self.start = time.monotonic()
        self.deadline = self.start + seconds
        self.max_calls = max_calls
        self.response_bytes = response_bytes
        self.calls = 0
        self.bytes = 0
        self.history = []
        self.seen = set()
        self.accepted = None
        self.metrics = None
        self.terminal = False

    def _call(self, candidate, publish):
        if self.terminal:
            raise Halt("terminal")
        if self.cancel.exists():
            self.terminal = True
            raise Halt("cancelled")
        remaining = self.deadline - time.monotonic()
        if remaining <= 0:
            self.terminal = True
            raise Halt("deadline")
        if self.calls >= self.max_calls or self.bytes >= self.response_bytes:
            self.terminal = True
            raise Halt("call_or_response_budget")
        plan = copy.deepcopy(self.plan)
        plan["candidates"] = [copy.deepcopy(candidate)]
        plan["limits"]["iterations"] = 1
        plan["limits"]["timeout_ms"] = min(plan["limits"]["timeout_ms"], max(1, int(remaining * 1000)))
        raw = canonical(plan)
        if len(raw) > 1_048_576:
            raise Halt("plan_size_limit")
        path = self.root / "agent-plan.json"
        path.write_bytes(raw)
        argv = self.cli + ["workflow", str(self.root), path.name]
        if not publish:
            argv.append("--evaluate-only")
        self.calls += 1
        begin = time.monotonic()
        entry = {"candidate_sha256": digest(candidate), "phase": "publish" if publish else "evaluate"}
        self.history.append(entry)
        try:
            code, stdout, used, reason = bounded_child(argv, self.deadline,
                self.response_bytes - self.bytes, self.cancel.exists)
            self.bytes += used
            entry.update(response_bytes=used, elapsed_ms=round((time.monotonic()-begin)*1000, 3))
            if reason:
                raise Halt(reason)
            envelope = json.loads(stdout)
            result = envelope["result"]
            status = result["status"]
            success = status in ("achieved", "goals_met")
            if (envelope["command"] != "workflow" or envelope["api_version"] != 1
                    or envelope["ok"] is not success or code != (0 if success else 1)
                    or (publish and status == "goals_met") or (not publish and status == "achieved")):
                raise Halt("invalid_envelope")
            attempts = result["attempts"]
            artifacts = result["artifacts"]
            if not isinstance(attempts, list) or len(attempts) > 1 or not isinstance(artifacts, list):
                raise Halt("invalid_report")
            entry.update(status=status, attempts=attempts, artifacts=artifacts)
            if not publish and (artifacts or any((self.root/n).exists() for n in self.names)):
                raise Halt("preview_published")
            if success:
                if len(attempts) != 1 or attempts[0]["status"] != "goals_met":
                    raise Halt("invalid_success")
                goals = attempts[0]["goals"]
                if (len(goals) != len(self.plan["goals"])
                        or any(g["met"] is not True or g["goal"] != expected
                               for g, expected in zip(goals, self.plan["goals"]))):
                    raise Halt("unmet_or_changed_goals")
                canonical(attempts[0]["metrics"])
            return result
        except (OSError, ValueError, KeyError, TypeError, IndexError, Halt) as exc:
            self.terminal = True
            entry["error"] = str(exc) if isinstance(exc, Halt) else type(exc).__name__
            raise Halt(entry["error"]) from exc

    def evaluate(self, candidate):
        self.accepted = None
        key = digest(candidate)
        if key in self.seen:
            self.terminal = True
            raise Halt("repeated_candidate")
        self.seen.add(key)
        result = self._call(candidate, False)
        if result["status"] == "goals_met":
            self.accepted = copy.deepcopy(candidate)
            self.metrics = result["attempts"][0]["metrics"]
        elif (result["status"] != "not_achieved" or len(result["attempts"]) != 1
              or result["attempts"][0]["status"] not in
              ("evaluation_failed", "invalid_plan", "goals_unmet", "export_incompatible", "invalid_geometry")):
            self.terminal = True
            raise Halt("nonrecoverable:" + result["status"])
        return result

    def publish(self):
        if self.accepted is None:
            raise Halt("no_accepted_candidate")
        try:
            result = self._call(self.accepted, True)
            if result["status"] != "achieved":
                raise Halt("publication:" + result["status"])
            if result["attempts"][0]["metrics"] != self.metrics:
                raise Halt("preview_publish_mismatch")
            listed = [a["file"] for a in result["artifacts"]]
            if sorted(listed) != sorted(self.names):
                raise Halt("artifact_manifest_mismatch")
            total = 0
            hashes = {}
            for item in result["artifacts"]:
                path = self.root / item["file"]
                if not path.is_file() or path.is_symlink() or path.stat().st_size != item["bytes"]:
                    raise Halt("artifact_size_mismatch")
                total += item["bytes"]
                if total > self.plan["limits"]["max_output_bytes"]:
                    raise Halt("artifact_budget")
                if item["file"] == self.plan["save"] and (item.get("reload_verified") is not True
                        or item.get("output_re_evaluated") is not True):
                    raise Halt("reload_unverified")
                with path.open("rb") as stream:
                    hashes[item["file"]] = hashlib.file_digest(stream, "sha256").hexdigest()
                if time.monotonic() >= self.deadline or self.cancel.exists():
                    raise Halt("post_publication_budget_or_cancel")
            self.history[-1]["artifact_sha256"] = hashes
            return result
        finally:
            self.terminal = True

    def report(self, status):
        stable = [{"candidate_sha256": e["candidate_sha256"], "phase": e["phase"],
                   "status": e.get("status"), "error": e.get("error"),
                   "attempts": [{k: a[k] for k in ("status", "metrics", "goals") if k in a}
                                for a in e.get("attempts", [])]} for e in self.history]
        return {"mode": "deterministic_mock_agent", "status": status, "calls": self.calls,
                "response_bytes": self.bytes, "elapsed_ms": round((time.monotonic()-self.start)*1000, 3),
                "history": self.history, "sequence_sha256": digest(stable),
                "real_llm": False, "manufacturing_verified": False}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--plan", type=Path, required=True)
    parser.add_argument("--workspace", type=Path, required=True)
    parser.add_argument("--max-calls", type=int, default=8)
    parser.add_argument("--seconds", type=float, default=120)
    parser.add_argument("--response-bytes", type=int, default=4_194_304)
    parser.add_argument("--publish", action="store_true")
    args = parser.parse_args()
    template = read_json(args.plan)
    session = Session([str(args.cli.resolve())], args.workspace, template,
                      max_calls=args.max_calls, seconds=args.seconds, response_bytes=args.response_bytes)
    status = "not_achieved"
    try:
        for candidate in template["candidates"]:
            result = session.evaluate(candidate)
            if result["status"] == "goals_met":
                status = "goals_met"
                if args.publish:
                    session.publish()
                    status = "achieved"
                break
    except Halt as exc:
        status = str(exc)
    print(json.dumps(session.report(status), ensure_ascii=True, allow_nan=False))
    return 0 if status == ("achieved" if args.publish else "goals_met") else 1


if __name__ == "__main__":
    sys.exit(main())
