# Glow runtime failure: document recovery boundary

Base: b6e148016e1a7a6c5827b76f21647addb8bc2685.

## Existing contract and gap

The native desktop uses eframe 0.33.3 / Glow, not a wgpu Surface. The
separate wgpu vector-compute adapter already has device-lost and uncaptured
error callbacks, session retirement and CPU-reference fallback. Its active
buffer-reuse and residency work is outside this change (#885, #1099).
#1561 covers broader accelerator/worker/storage fault injection.

In the pinned eframe implementation, a root swap-buffers error is returned
from Glow rendering, the event loop records the error and exits, and
save_and_destroy invokes App::on_exit before destroying the painter.
See [Glow integration](https://github.com/emilk/egui/blob/0.33.3/crates/eframe/src/native/glow_integration.rs)
and [native run loop](https://github.com/emilk/egui/blob/0.33.3/crates/eframe/src/native/run.rs).
NodesApp previously had no on_exit checkpoint; edits made after the last
20-second autosave could be lost even if orderly teardown was reached.

## Scope

- A dirty document without explicit exit approval makes one best-effort
  recovery snapshot using the existing validated atomic RecoverySlot writer.
- Bypass the periodic deadline only at unexpected orderly exit; preserve
  the periodic behavior, manual project file, backups and dirty state.
- Never access the GL argument, retry/reinitialize the device, schedule
  repaint, or show UI during this callback. Clean and explicitly approved
  exits do not write an additional checkpoint. Existing startup probe
  wrapper does not forward this callback.
- On failure, stderr is best effort and non-panicking; on Windows with no
  attached console it may be unavailable. Existing startup/runtime error
  logging in startup.rs is unchanged. Failed final publication preserves the existing latest snapshot; fallback
  rotation retains the existing writer contract.
- No resize, DPI, renderer initialization, pipeline, evaluator, project
  format, persistence implementation, or workflow changes.

## Limits and user recovery

This is recovery of the last committed CPU document, not live GPU restoration.
It does not detect every driver reset: if eframe never reaches on_exit
(native crash, forced process termination, abort, panic before teardown,
GPU/OS hang, or errors swallowed inside a backend), the periodic recovery
snapshot is the only existing protection. A failed disk/profile write or
uncommitted UI draft cannot be guaranteed recoverable. No auto-restart or
GPU context recreation is introduced.

On the next normal launch, use the existing recovery dialog and Save As.
If hardware startup remains unavailable, try a fresh process with
NODES.exe --software-rendering; do not replace or delete the original work.

## Validation

The five deterministic fixtures exercise the real app's exit callback or
its recovery helper with a temporary profile-independent slot. They cover
a recent dirty edit, no prior autosave, clean/explicit exit, unavailable
destination and corrupt-slot write refusal. They do not simulate a
physical device reset. Run:

    cargo fmt --all -- --check
    cargo test --locked --bin NODES runtime_recovery_tests
    cargo test --all-targets --locked

For a physical Windows/Intel Arc check, use a disposable project/profile,
observe actual reported driver failures without forcing a reset in an
active work session, and confirm the error exits once, the original file
remains byte-identical, the recovery dialog can reopen the latest
committed snapshot when the callback ran, and a separate software-mode
launch is possible. A native abort/hang is a distinct unsupported case.

Local Rust compilation and physical GPU testing were unavailable in the
authoring environment. Consult GitHub Actions on the exact PR head.
