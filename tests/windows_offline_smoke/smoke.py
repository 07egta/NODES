"""Windows distribution offline smoke. QA-only Python 3.11+."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import uuid
import zipfile

EXES = ("NODES3D.exe", "nodes-cli.exe")


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def identity(archive, package, expected, source):
    require(re.fullmatch(r"[0-9a-f]{64}", expected) and
            re.fullmatch(r"[0-9a-f]{40}", source), "invalid SHA")
    require(sha(archive) == expected, "archive SHA mismatch")
    with zipfile.ZipFile(archive) as z:
        names = z.namelist()
        require(len({n.casefold() for n in names}) == len(names), "duplicate ZIP names")
        manifests = [n for n in ("MANIFEST.json", "BUILD-MANIFEST.json") if n in names]
        require(len(manifests) == 1, "distribution manifest missing/ambiguous")
        name = manifests[0]
        require(z.getinfo(name).file_size <= 8 * 1024**2, "manifest too large")
        raw = z.read(name)
        require((package / name).read_bytes() == raw, "extracted manifest mismatch")
        m = json.loads(raw)
        static = name == "MANIFEST.json"
        require(m["source" if static else "source_sha"] == source, "source SHA mismatch")
        records = {x["path"]: x for x in m["files"]} if static else m["files"]
        require(len(records) == len(m["files"]), "duplicate manifest records")
        verified = {}
        for n in EXES:
            p = package / n
            require(p.is_file() and not p.is_symlink(), "missing or unsafe exe: " + n)
            require(p.stat().st_size == records[n]["bytes"] == z.getinfo(n).file_size,
                    "exe size mismatch: " + n)
            with z.open(n) as f:
                archived = hashlib.file_digest(f, "sha256").hexdigest()
            require(sha(p) == archived == records[n]["sha256"], "exe hash mismatch: " + n)
            verified[n] = archived
    return {"source_sha": source, "archive_sha256": expected, "manifest": name,
            "executables": verified, "declared_pe_imports": m.get("pe_imports")}


def oracle(result, a, b):
    require(result["project"]["node_count"] == 3, "wrong project size")
    e = result["evaluation"]
    ns = e["nodes"]
    require(e["cancelled"] is False and len(ns) == 3 and
            len({n["node_id"] for n in ns}) == 3, "incomplete evaluation")
    values = {"number": [], "add": []}
    for n in ns:
        require(n["kind"] in values and n["disabled"] is False, "wrong or disabled node")
        d = n["data"]
        require(d["item_count"] == d["branch_count"] == 1 and
                d["preview_truncated"] is False and len(d["preview"]) == 1, "wrong data tree")
        v = d["preview"][0]
        require(v["kind"] == "number" and type(v["value"]) in (int, float), "not numeric")
        values[n["kind"]].append(v["value"])
    require(sorted(values["number"]) == sorted([a, b]) and values["add"] == [a + b],
            "wrong evaluated values: " + str(values))


def request():
    return {"api_version": 1, "edits": [
        {"op": "add", "alias": "a", "kind": "number", "position": [80, 80]},
        {"op": "add", "alias": "b", "kind": "number", "position": [80, 220]},
        {"op": "add", "alias": "sum", "kind": "add", "position": [350, 150]},
        {"op": "set", "node": "a", "input": "value", "value": 7},
        {"op": "set", "node": "b", "input": "value", "value": 5},
        {"op": "connect", "from": "a", "to": "sum", "input": "a"},
        {"op": "connect", "from": "b", "to": "sum", "input": "b"}]}


def write_json(path, obj):
    path.write_text(json.dumps(obj, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def isolated(root):
    root.mkdir()
    keys = {"SYSTEMROOT", "WINDIR", "SYSTEMDRIVE", "COMSPEC", "OS", "PATHEXT",
            "PROCESSOR_ARCHITECTURE", "NUMBER_OF_PROCESSORS", "USERNAME", "USERDOMAIN", "SESSIONNAME"}
    env = {k: v for k, v in os.environ.items() if k.upper() in keys}
    for k in ("LOCALAPPDATA", "APPDATA", "USERPROFILE", "TEMP", "TMP"):
        p = root / k
        p.mkdir()
        env[k] = str(p)
    win = Path(os.environ["SystemRoot"])
    env["PATH"] = os.pathsep.join(map(str, (win / "System32", win, win / "System32" / "Wbem")))
    return env


class Smoke:
    def __init__(self, package, output, receipt):
        self.package, self.output, self.receipt = package, output, receipt
        self.cwd = output / "empty-cwd"
        self.cwd.mkdir()

    def run(self, label, args, env, timeout):
        args = list(map(str, args))
        record = self.receipt.setdefault("commands", {})[label] = {"args": args, "timeout_s": timeout}
        try:
            p = subprocess.run(args, cwd=self.cwd, env=env, capture_output=True,
                               timeout=timeout, check=False)
            record["exit_code"] = p.returncode
            out, err = p.stdout, p.stderr
        except subprocess.TimeoutExpired as exc:
            record["timed_out"] = True
            out, err = exc.stdout or b"", exc.stderr or b""
            p = None
        except OSError as exc:
            record["launch_error"] = str(exc)
            raise
        (self.output / (label + ".stdout")).write_bytes(out)
        (self.output / (label + ".stderr")).write_bytes(err)
        require(p is not None and p.returncode == 0, label + " failed or timed out")
        return out

    def gui(self):
        attempts = self.receipt["gui_attempts"] = {}
        for mode in ("preferred", "software"):
            report = self.output / (mode + ".log")
            args = [self.package / EXES[0], "--startup-probe", report]
            if mode == "software":
                args.append("--software-rendering")
            try:
                self.run("gui-" + mode, args, isolated(self.output / ("profile-" + mode)), 35)
                lines = report.read_text(encoding="utf-8").splitlines()
                require("app-created" in lines and "frame-rendered" in lines, "no rendered frame")
                attempts[mode] = "passed"
                return
            except (OSError, RuntimeError, UnicodeError) as exc:
                attempts[mode] = str(exc)
        raise RuntimeError("neither GUI probe rendered successfully")

    def cli(self, label, command, *args):
        raw = self.run(label, [self.package / EXES[1], command, *args], self.env, 30)
        obj = json.loads(raw)
        require(obj["ok"] is True and obj["cli_version"] == obj["api_version"] == 1
                and obj["command"] == command, "invalid CLI response")
        return obj["result"]

    def graph(self, gui_project):
        self.env = isolated(self.output / "profile-cli")
        catalog = self.cli("catalog", "catalog")["catalog"]["nodes"]
        require({"number", "add"} <= {n["kind"] for n in catalog}, "catalog missing nodes")
        req = self.output / "\u52a0\u7b97 request.json"
        original = self.output / "\u52a0\u7b97 original.morph"
        edit = self.output / "edit.json"
        changed = self.output / "\u52a0\u7b97 changed.morph"
        write_json(req, request())
        oracle(self.cli("build", "build", req, original), 7, 5)
        before = sha(original)
        self.validate_reload(original, "original", 7)
        require(sha(original) == before, "original changed during reload")
        write_json(edit, {"api_version": 1, "edits": [
            {"op": "set", "node": "0", "input": "value", "value": 11}]})
        oracle(self.cli("apply", "apply", original, edit, changed), 11, 5)
        after = sha(changed)
        require(after != before and sha(original) == before, "save/edit hash mismatch")
        self.validate_reload(changed, "changed", 11)
        require(sha(changed) == after, "edited project changed during reload")
        self.receipt["projects"] = {original.name: before, changed.name: after}
        if gui_project:
            h = sha(gui_project)
            oracle(self.cli("gui-project-readback", "evaluate", gui_project), 11, 5)
            require(sha(gui_project) == h, "operator project changed")
            self.receipt["operator_project_readback"] = h

    def validate_reload(self, path, label, a):
        valid = self.cli("validate-" + label, "validate", path)
        require(valid["evaluation_performed"] is False and valid["project"]["node_count"] == 3,
                "invalid saved project")
        oracle(self.cli("evaluate-" + label, "evaluate", path), a, 5)


def ps(script, extra=None):
    win = Path(os.environ["SystemRoot"])
    p = subprocess.run([str(win / "System32/WindowsPowerShell/v1.0/powershell.exe"),
                        "-NoProfile", "-NonInteractive", "-Command",
                        "$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); " + script],
                       env=dict(os.environ, **(extra or {})), capture_output=True, timeout=45)
    require(p.returncode == 0, p.stderr.decode("utf-8", errors="replace"))
    return p.stdout.decode("utf-8-sig").strip()


def disconnected():
    state = json.loads(ps("""
      $i = @(Get-NetIPInterface | Where-Object { $_.InterfaceIndex -ne 1 -and $_.ConnectionState -eq 'Connected' } | Select-Object InterfaceIndex,InterfaceAlias,AddressFamily)
      $r = @(Get-NetRoute -PolicyStore ActiveStore | Where-Object { $_.InterfaceIndex -ne 1 -and $_.DestinationPrefix -in @('0.0.0.0/0','::/0') } | Select-Object InterfaceIndex,DestinationPrefix,NextHop)
      @{connected=$i;default_routes=$r} | ConvertTo-Json -Depth 5 -Compress
    """))
    require(not state["connected"] and not state["default_routes"], "guest not disconnected: " + str(state))
    return state


class Firewall:
    def __init__(self, package, receipt):
        require(os.environ.get("GITHUB_ACTIONS") == "true" and
                os.environ.get("RUNNER_OS") == "Windows", "firewall mode is CI-only")
        self.receipt = receipt
        self.curl = Path(os.environ["SystemRoot"]) / "System32/curl.exe"
        rules = {"NODES-offline-QA-" + uuid.uuid4().hex: str(p)
                 for p in [*(package / n for n in EXES), self.curl]}
        self.env = {"NODES_QA_RULES": json.dumps(rules)}
        self.receipt["rule_names"] = list(rules)

    def control(self, label, allowed):
        p = subprocess.run([str(self.curl), "--noproxy", "*", "--connect-timeout", "6",
                            "--max-time", "10", "--silent", "--show-error", "--head",
                            "https://api.github.com/"], capture_output=True, timeout=15)
        self.receipt[label] = {"exit_code": p.returncode, "stderr": p.stderr.decode(errors="replace")[:2000]}
        require((p.returncode == 0) == allowed, "network control failed: " + label)

    def install(self):
        self.control("curl_before", True)
        ps("""
          $rules = ConvertFrom-Json $env:NODES_QA_RULES
          foreach ($e in $rules.PSObject.Properties) {
            New-NetFirewallRule -Name $e.Name -DisplayName $e.Name -Program $e.Value -Direction Outbound -Action Block -Profile Any -Enabled True -PolicyStore PersistentStore | Out-Null
          }
        """, self.env)
        self.receipt["firewall_before"] = self.check()
        self.control("curl_blocked", False)

    def check(self):
        return json.loads(ps("""
          $profiles = @(Get-NetFirewallProfile -PolicyStore ActiveStore)
          if ($profiles.Count -ne 3 -or @($profiles | Where-Object { $_.Enabled -ne 'True' }).Count) { throw 'Firewall disabled' }
          $rules = ConvertFrom-Json $env:NODES_QA_RULES
          $actual = @(foreach ($e in $rules.PSObject.Properties) {
            $r = Get-NetFirewallRule -Name $e.Name -PolicyStore ActiveStore
            $f = $r | Get-NetFirewallApplicationFilter
            if ($r.Enabled -ne 'True' -or $r.Action -ne 'Block' -or $r.Direction -ne 'Outbound' -or $r.Profile -ne 'Any' -or $f.Program -ine $e.Value) { throw "Rule mismatch: $($e.Name)" }
            @{name=$e.Name;program=$f.Program;action='Block';direction='Outbound'}
          })
          ConvertTo-Json -InputObject $actual -Depth 4 -Compress
        """, self.env))

    def cleanup(self):
        ps("""
          $rules = ConvertFrom-Json $env:NODES_QA_RULES
          foreach ($e in $rules.PSObject.Properties) {
            $r = Get-NetFirewallRule -Name $e.Name -PolicyStore PersistentStore -ErrorAction SilentlyContinue
            if ($null -ne $r) { $r | Remove-NetFirewallRule -ErrorAction Stop }
          }
          foreach ($e in $rules.PSObject.Properties) {
            if (Get-NetFirewallRule -Name $e.Name -PolicyStore PersistentStore -ErrorAction SilentlyContinue) { throw 'Rule cleanup failed' }
          }
        """, self.env)
        self.receipt["firewall_cleanup"] = True


def runtime_observations(package):
    # Presence alone is not proof of loader resolution, version compatibility or a clean OS.
    import winreg
    names = ("vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll", "ucrtbase.dll")
    system32 = Path(os.environ["SystemRoot"]) / "System32"
    result = {"system32": {n: (system32 / n).is_file() for n in names},
              "app_directory": {n: (package / n).is_file() for n in names}}
    try:
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,
                            r"SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64",
                            0, winreg.KEY_READ | winreg.KEY_WOW64_64KEY) as key:
            result["vc_redist_x64"] = {}
            for name in ("Installed", "Version"):
                try:
                    result["vc_redist_x64"][name] = winreg.QueryValueEx(key, name)[0]
                except FileNotFoundError:
                    result["vc_redist_x64"][name] = None
    except FileNotFoundError:
        result["vc_redist_x64"] = None
    except OSError as exc:
        result["vc_redist_registry_error"] = str(exc)
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("archive", "package", "output"):
        p.add_argument("--" + name, type=Path, required=True)
    p.add_argument("--source", required=True)
    p.add_argument("--sha256", required=True)
    p.add_argument("--mode", choices=["vm", "firewall"], required=True)
    p.add_argument("--gui-project", type=Path)
    a = p.parse_args()
    require(sys.platform == "win32", "Windows required")
    require(not a.gui_project or a.mode == "vm", "operator project is VM-only")
    package, output, archive = (x.resolve() for x in (a.package, a.output, a.archive))
    require(not output.is_relative_to(package) and not package.is_relative_to(output), "separate evidence directory required")
    output.mkdir(exist_ok=False)
    r = {"mode": a.mode, "source_sha": a.source, "passed": False,
         "gui_startup_passed": False, "cli_graph_passed": False, "guest_disconnection_observed": False,
         "clean_os_verified": False, "interactive_gui_verified": False, "errors": []}
    fw = None
    try:
        r["identity"] = identity(archive, package, a.sha256, a.source)
        r["windows_version"] = str(sys.getwindowsversion())
        r["runtime_observations"] = runtime_observations(package)
        if a.mode == "firewall":
            fw = Firewall(package, r)
            fw.install()
        else:
            r["network_before"] = disconnected()
        s = Smoke(package, output, r)
        for key, action in (("gui_startup_passed", s.gui),
                            ("cli_graph_passed", lambda: s.graph(a.gui_project.resolve() if a.gui_project else None))):
            try:
                action()
                r[key] = True
            except Exception as exc:
                r["errors"].append(key + ": " + repr(exc))
        if fw:
            r["firewall_after"] = fw.check()
            fw.control("curl_still_blocked", False)
        else:
            r["network_after"] = disconnected()
            r["guest_disconnection_observed"] = True
        for n, h in r["identity"]["executables"].items():
            require(sha(package / n) == h, "exe changed during smoke")
    except Exception as exc:
        r["errors"].append(repr(exc))
    finally:
        if fw:
            try:
                fw.cleanup()
                fw.control("curl_restored", True)
            except Exception as exc:
                r["errors"].append("cleanup: " + repr(exc))
        r["passed"] = not r["errors"] and r["gui_startup_passed"] and r["cli_graph_passed"]
        write_json(output / "receipt.json", r)
        print(json.dumps(r, ensure_ascii=True, indent=2))
    return 0 if r["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
