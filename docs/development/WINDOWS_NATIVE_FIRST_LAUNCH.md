# Windows native first launch and close

Pinned main: b6e148016e1a7a6c5827b76f21647addb8bc2685. This QA-only fixture complements, rather than replaces, the following drafts:

- #1699 / #1692: real constructor and headless egui frames, Japanese defaults and first settings write. The current implementation intentionally creates LOCALAPPDATA/NODES when a setting is actually saved, not during idle startup. Do not eagerly write defaults or manufacture an app directory just to make a test pass.
- #1718: explicit first-run guide dismissal and persistence.
- #1714: stock visible-window timing; its cleanup kills the process, so it cannot establish graceful shutdown.
- #1690 / #870 / #1588: diagnostic/probe mode, error recovery, distribution and offline smoke.
- #1689: manual release acceptance R01/R07 and automated headless workflow. This fixture targets only the normal no-document process, not edited-project exit or release acceptance.

Run on a dedicated Windows desktop session (never a production user profile). Build or independently verify the exact candidate executable first. Run from the same source checkout:

```powershell
cargo build --locked --bin NODES
$sha = git rev-parse HEAD
python scripts/windows_native_first_launch.py --self-test
python scripts/windows_native_first_launch.py --exe target/debug/NODES.exe --output native-first-launch-evidence --source-sha $sha
```

Two runs: a new LOCALAPPDATA with no NODES child directory, and a separate one with an existing empty NODES directory. Both start without settings, recovery, or a project path, and use ordinary NODES.exe with no flags. The child alone receives redirected Local/Roaming/XDG paths and a separate working directory. Verify the exact PID's visible nonempty root window and bounded WM_NULL response, request WM_CLOSE, then require natural process exit 0. A timeout, early exit, missing window, failed close, or forced cleanup is never a pass. Capture each profile snapshot, stdout/stderr, process result and executable SHA256; never overwrite evidence or remove the real profile. This is not a full OS sandbox; use a disposable VM for manual validation.

Hosted Windows may have no interactive desktop or usable OpenGL. In that event the native test must fail (not be silently accepted); inspect its receipt/log. It measures neither presented frames nor user interaction, does not prove a clean Windows installation or hardware GPU, and is not an installer/distribution qualification. The source SHA in a manual invocation is operator-supplied, not inferred from the exe; CI verifies the checkout before building it.

For a physical Windows 11 standard-user VM, use a clean snapshot and the exact release package, run the fixture, additionally observe the initial GUI, then start normally in a new isolated profile, change one setting and verify NODES/settings.txt and the parent directory are created and preserved on restart (the constructor/write contract is separately owned by #1699). Confirm visible Japanese rendering and normal interactive close; record GPU, driver, DPI, binary hash and source/packaging provenance. Do not substitute headless or hosted CI success for these checks. No production fix is warranted until an actual reproducible failure is observed.
