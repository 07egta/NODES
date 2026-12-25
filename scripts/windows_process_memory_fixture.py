"""Windows-only supervisor for the opt-in NODES UI-boundary fixture.

Uses the OS process commit limit, not a replacement Rust allocator. No runtime
dependency is added to the shipped application.
"""
import argparse
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import subprocess
import tempfile

LIMIT = 512 * 1024 * 1024
TEST = "app::tests::constrained_process_preserves_edited_project"
MARKERS = (
    "allocation_refused",
    "oversized_project_rejected",
    "oversized_mesh_rejected",
    "retry_and_save_preserved",
)


class BasicLimit(ctypes.Structure):
    _fields_ = [
        ("PerProcessUserTimeLimit", ctypes.c_int64),
        ("PerJobUserTimeLimit", ctypes.c_int64),
        ("LimitFlags", wintypes.DWORD),
        ("MinimumWorkingSetSize", ctypes.c_size_t),
        ("MaximumWorkingSetSize", ctypes.c_size_t),
        ("ActiveProcessLimit", wintypes.DWORD),
        ("Affinity", ctypes.c_size_t),
        ("PriorityClass", wintypes.DWORD),
        ("SchedulingClass", wintypes.DWORD),
    ]


class IoCounters(ctypes.Structure):
    _fields_ = [
        (name, ctypes.c_uint64)
        for name in (
            "ReadOperationCount", "WriteOperationCount", "OtherOperationCount",
            "ReadTransferCount", "WriteTransferCount", "OtherTransferCount",
        )
    ]


class ExtendedLimit(ctypes.Structure):
    _fields_ = [
        ("BasicLimitInformation", BasicLimit),
        ("IoInfo", IoCounters),
        ("ProcessMemoryLimit", ctypes.c_size_t),
        ("JobMemoryLimit", ctypes.c_size_t),
        ("PeakProcessMemoryUsed", ctypes.c_size_t),
        ("PeakJobMemoryUsed", ctypes.c_size_t),
    ]


def checked(result):
    if not result:
        raise ctypes.WinError(ctypes.get_last_error())
    return result


def kernel32():
    api = ctypes.WinDLL("kernel32", use_last_error=True)
    signatures = {
        "CreateJobObjectW": ([ctypes.c_void_p, wintypes.LPCWSTR], wintypes.HANDLE),
        "SetInformationJobObject": (
            [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD],
            wintypes.BOOL,
        ),
        "QueryInformationJobObject": (
            [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD,
             ctypes.POINTER(wintypes.DWORD)],
            wintypes.BOOL,
        ),
        "OpenProcess": (
            [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD], wintypes.HANDLE,
        ),
        "AssignProcessToJobObject": (
            [wintypes.HANDLE, wintypes.HANDLE], wintypes.BOOL,
        ),
        "CloseHandle": ([wintypes.HANDLE], wintypes.BOOL),
    }
    for name, (arguments, result) in signatures.items():
        function = getattr(api, name)
        function.argtypes = arguments
        function.restype = result
    return api


def build_test():
    output = subprocess.run(
        ["cargo", "test", "--locked", "--bin", "NODES3D", "--no-run",
         "--message-format=json"],
        stdout=subprocess.PIPE, encoding="utf-8", errors="replace", check=True,
    )
    candidates = set()
    for line in output.stdout.splitlines():
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        if (
            event.get("reason") == "compiler-artifact"
            and event.get("target", {}).get("name") == "NODES3D"
            and event.get("profile", {}).get("test")
            and event.get("executable")
        ):
            candidates.add(Path(event["executable"]).resolve())
    if len(candidates) != 1:
        raise RuntimeError(f"Expected one NODES test executable, got {candidates}")
    return candidates.pop()


def run_fixture(executable, report):
    api = kernel32()
    # JobObjectExtendedLimitInformation = 9; PROCESS_MEMORY = 0x100;
    # KILL_ON_JOB_CLOSE = 0x2000. No limit is placed on the host or build process.
    job = checked(api.CreateJobObjectW(None, None))
    process = None
    try:
        settings = ExtendedLimit()
        settings.BasicLimitInformation.LimitFlags = 0x100 | 0x2000
        settings.ProcessMemoryLimit = LIMIT
        checked(api.SetInformationJobObject(
            job, 9, ctypes.byref(settings), ctypes.sizeof(settings)
        ))
        observed = ExtendedLimit()
        checked(api.QueryInformationJobObject(
            job, 9, ctypes.byref(observed), ctypes.sizeof(observed), None
        ))
        if (observed.ProcessMemoryLimit != LIMIT
                or not observed.BasicLimitInformation.LimitFlags & 0x100):
            raise RuntimeError("Process commit limit not installed")
        report["observed_process_commit_limit_bytes"] = observed.ProcessMemoryLimit
        with tempfile.TemporaryDirectory(prefix="nodes-memory-limit-") as directory:
            gate = Path(directory) / "job-assigned"
            local_app_data = Path(directory) / "local-app-data"
            local_app_data.mkdir()
            env = dict(os.environ, NODES_MEMORY_FIXTURE_GATE=str(gate),
                       LOCALAPPDATA=str(local_app_data))
            process = subprocess.Popen(
                [str(executable), "--exact", TEST, "--ignored", "--nocapture",
                 "--test-threads=1"],
                env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                encoding="utf-8", errors="replace",
            )
            try:
                # SET_QUOTA | TERMINATE; documented rights for assignment.
                handle = checked(api.OpenProcess(0x100 | 0x1, False, process.pid))
                try:
                    checked(api.AssignProcessToJobObject(job, handle))
                finally:
                    api.CloseHandle(handle)
                report["assigned"] = True
                gate.touch(exist_ok=False)
                try:
                    stdout, _ = process.communicate(timeout=120)
                except subprocess.TimeoutExpired:
                    process.kill()
                    stdout, _ = process.communicate()
                    report["stdout"] = stdout
                    raise RuntimeError("NODES fixture timed out")
                report["stdout"] = stdout
                report["exit_code"] = process.returncode
                print(stdout, flush=True)
                checked(api.QueryInformationJobObject(
                    job, 9, ctypes.byref(observed), ctypes.sizeof(observed), None
                ))
                report["peak_process_commit_bytes"] = observed.PeakProcessMemoryUsed
                report["markers"] = [
                    marker for marker in MARKERS
                    if stdout.count(f"MEMORY_FIXTURE {marker}") == 1
                ]
                if (
                    process.returncode != 0
                    or "test result: ok. 1 passed" not in stdout
                    or len(report["markers"]) != len(MARKERS)
                    or not 0 < observed.PeakProcessMemoryUsed <= LIMIT
                ):
                    raise RuntimeError("Constrained fixture failed; inspect receipt")
            finally:
                if process.poll() is None:
                    process.kill()
                    process.communicate()
    finally:
        api.CloseHandle(job)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sha", required=True)
    parser.add_argument("--report", required=True, type=Path)
    args = parser.parse_args()
    report = {"requested_sha": args.sha, "status": "failed",
              "process_commit_limit_bytes": LIMIT, "assigned": False}
    try:
        if os.name != "nt":
            raise RuntimeError("Windows Job Object is required")
        actual = subprocess.check_output(
            ["git", "rev-parse", "HEAD"], encoding="utf-8"
        ).strip()
        report["checkout_sha"] = actual
        if actual != args.sha:
            raise RuntimeError("Checkout SHA mismatch")
        run_fixture(build_test(), report)
        report["status"] = "passed"
    except Exception as error:
        report["error"] = repr(error)
        raise
    finally:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n",
                               encoding="utf-8")


if __name__ == "__main__":
    main()
