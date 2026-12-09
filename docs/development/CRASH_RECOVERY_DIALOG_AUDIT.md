# Existing crash-recovery dialog audit (test-only)

Baseline: `81d759c0149ca1969e0fa13d98c2c6f274322ab2`. The production recovery implementation is unchanged.

## Verified by source inspection

- `src/persistence.rs:422-559`: completed recovery files and previous generations are discovered by modification time (newest first; path tie-break). An empty slot, staging residue, symlink, or non-regular candidate is not listed. A corrupt completed file is **listed** and rejected only on open, not prevalidated or badged.
- `src/app.rs:442-454,4320-4386`: normal startup without a successfully opened project discovers candidates. Clicking a corrupt row reports an error without replacing the document or dismissing the prompt. The explicit Skip button clears the in-memory list, not files. A successful open creates a dirty, pathless document and resets history; it does not remove the selected source.
- Explicitly opening a valid project or screenshot mode suppresses startup discovery. No claim that the current UI identifies *validity* before clicking, shows a reliable origin project or a named session, or handles Escape as Skip. These are limitations, not newly implemented features.

## Independent fixture

`cargo test --locked --bin NODES app::crash_recovery_dialog_tests::published_checkpoint_recovery_dialog -- --exact --nocapture`

The test subprocess uses the actual RecoverySlot API to publish latest/previous and another session, then exits with code 73 without unwinding. The parent verifies discovery, injects truncation and a staging residue, and sets distinct mtimes. Two fresh headless NodesApp instances use the actual recovery dialog and pointer events, not a copied dialog or a mocked loader. One rejects the broken row then clicks explicit Skip; the next independently rediscovers the same paths, rejects the broken row and selects the good second row. It asserts project/path/dirty/history/revision transitions and exact bytes of all candidates, staging residue and the source file. Explicit scratch-path injection is only to isolate discovery from the real user profile; this is not a native startup/window/process-kill or full frame-loop test.

The subprocess exits **after** successful publication. Truncation is separately injected; this does not simulate torn writes, physical power loss, live-process ownership detection, real Windows GUI rendering, or actual storage exhaustion. No autosave, backup, persistence codec, or recovery implementation changes; no new dependencies. Current main has no pre-open candidate-validity label or dedicated keyboard cancellation in this dialog. A manually opened recovered copy's eventual save policy is outside scope.

## Overlap review

- Merged #246 and #467 / current persistence tests cover slot isolation, broken bytes, fallback rotation and interrupted staging.
- Open #622 tests extracted modal mouse/keyboard choice (including Escape); this audit uses the current real NodesApp dialog, actual on-disk mixed candidates, post-failure state and rediscovery. It does not implement Escape or touch its modal code.
- Open #1146 adds recovery checksums, metadata and safe restored-copy saving; #1475 extends its cleanup. The new test does not use these unmerged APIs or exercise their write policies.
- #1561 covers failure injection/soak, #1693 save failure retention. This is a published-checkpoint exit and existing modal audit only.

## Validation status

Local Rust/Cargo and GitHub DNS were unavailable at authoring. Test results must be checked on the exact Draft PR head in the existing Linux/Windows Check workflow. Do not infer a passing build or Windows execution from this document or from the presence of a fixture.
