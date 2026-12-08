# Windows root window placement

## Scope and contract

- Existing settings.txt, projects, recovery, renderer, GPU loss and DPI drawing
  pipeline are unchanged. Only the ordinary Windows root window is managed.
- The separate `%LOCALAPPDATA%\NODES\window-placement.txt` record contains four
  signed native-pixel coordinates (left top right bottom), not egui points.
  Missing, unreadable, malformed, oversized or invalid records fall back to
  the ordinary OS placement. The last reachable **normal** window rectangle is
  saved on clean app drop; minimized/maximized sentinel coordinates are not
  persisted and maximize state is intentionally not restored.
- The native adapter requires the existing per-monitor-aware GUI thread.
  It enumerates real monitor work areas (taskbars excluded), preserves valid
  negative origins, prefers largest overlap, then nearest, primary, stable
  coordinates. If necessary it clamps position/size to a real work area.
  It does not treat gaps in a virtual desktop bounding box as screens.
- Work-area changes are polled at one-second intervals in ordinary sessions;
  no native move during mouse drag or a close request. Minimized/maximized
  windows are deferred until restored. A DPI-change follow-up allows winit
  to handle its normal DPI messages. The stored size is a native pixel size,
  not a guaranteed identical logical size after DPI change. OS minimum-size
  constraints can prevent total containment on very small/high-DPI displays;
  reachable title bar is the recovery goal in that case.
- No use of egui's persistence feature or change to existing settings migration.
  Compact, screenshot and startup-probe windows do not read/write this record.
  Same-directory temporary + rename avoids overwriting a valid record with a
  partial write; failure is best effort and never prevents application startup.
  Concurrent normal sessions use last successful close, not merged settings.

## Automated evidence

Run independent fixtures with Rust 1.88+:

```powershell
rustc --edition=2024 --test src/window_placement_policy.rs -o "$env:TEMP\nodes-window-placement-tests.exe"
& "$env:TEMP\nodes-window-placement-tests.exe"
cargo check --locked --bin NODES
```

The dedicated Windows workflow checks out the pull request head SHA, prints
and verifies the actual SHA, then runs the standalone fixtures and checks the
Windows binary. The fixtures are synthetic coordinate layouts and do not
constitute physical-monitor, native HWND, or Windows UI acceptance evidence.
Record the head SHA, workflow run URL, rustc version, and result separately.

## Physical Windows 10/11 acceptance (not performed by this patch)

Use a separate temporary profile (do not replace an existing settings file):

```powershell
$old = $env:LOCALAPPDATA
$profile = Join-Path ([IO.Path]::GetTempPath()) ("nodes-placement-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $profile | Out-Null
try {
    $env:LOCALAPPDATA = $profile
    # Replace the executable path with the build of the tested SHA.
    Start-Process .\target\debug\NODES.exe -Wait
    Get-Content -LiteralPath (Join-Path $profile 'NODES\window-placement.txt')
} finally {
    $env:LOCALAPPDATA = $old
}
```

Repeat with the same profile for relaunch; keep the folder as evidence, and
remove it only after closing the test app. Record Windows build, monitor
physical arrangement/resolution/DPI, taskbar placement, screenshots before
and after, and the actual result (pass/fail/not run) per case.

| Case | Expected result |
| --- | --- |
| Secondary screen to left or above primary (negative X/Y), close normally, relaunch | Same valid position on connected screen; signed coordinates remain negative. |
| Close on secondary, unplug, then relaunch | Root returns to a reachable surviving work area; no project/settings changes. |
| Unplug/rearrange a secondary screen with normal window open | Window reachable after OS/placement polling; no focus steal or infinite relocation. |
| Change resolution or move taskbar (including top/left taskbar) | Root fits the changed work area where OS minimum size permits. |
| 100% + 125%, 150%, 200% (both primary/secondary directions) | Drag, close/reopen, unplug and change scale; no mixed-origin multiplication, title bar reachable; record actual native size after DPI transition. |
| L-shaped monitor arrangement with a gap | Saved/off-screen rectangle returns to a real monitor, not the gap. |
| Maximize or minimize after moving, then close; also unplug while minimized/maximized and restore | Last observed normal rectangle is kept; no minimized sentinel; recovery deferred until normal. |
| Intentional partial overlap while dragging | No reposition while mouse is held; accessible spanning windows are not snapped on ordinary steady polls. |
| Invalid text, extra fields, oversized or read-only record in isolated profile | App opens normally and does not change other settings or projects. |
| --compact-window, --screenshot and --startup-check | Existing diagnostic geometry and isolation remain unchanged. |

Native checks: inspect real screen coordinates (e.g. Win32 GetWindowRect and
GetMonitorInfoW in a per-monitor-aware diagnostic context); confirm title-bar
drag and ordinary UI interactions. A hosted Windows runner is not evidence of
a real display hot-unplug or mixed-DPI desktop.

## Review notes

Existing #870 touches startup error handling and #1202 touches settings
loading; this patch only adds a root app wrapper in launch and an independent
file. Dependencies are the existing locked raw-window-handle 0.6.2 and
windows-sys 0.61.2, enabled directly only for Windows. Their versions and
third-party sources do not change. Recheck overlap with concurrently changing
startup/manifest PRs before merging. Do not merge this draft before native
acceptance or while CI is unverified.
