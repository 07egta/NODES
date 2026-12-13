# Gumball movement regression fixtures (stacked on #941)

- Observed main: `ce63f51c848f4d91eea199396165a292f2e11f2d`.
- Parent #941: `129a4d378849b1216c0c85b19b97fc94c83ee8a0`, branch `feat/gumball-nondestructive-dec07`, 5 ahead / 277 behind observed main.
- Parent [Check 47715834779](https://github.com/07egta/NODES/actions/runs/47715834779) failed formatting; check, Clippy, tests and Windows skipped. Applied only matching logged rustfmt hunks to Gumball files (40 gumball.rs / 1 viewport.rs; unmatched 0). Re-run exact candidate checks.
- #941 supports one selected evaluated node. Multiple selected nodes (including independent CAD objects) are **not supported** by this implementation. The app's candidate/commit gates share the same single-selection helper; no selection engine or new multi-object transform.
- Existing Move node, geometry evaluator, transform mathematics, rotation/scale behavior, snapping and saved schema are unchanged. Preview is bounded sampled geometry, not exact CAD rendering.

## Assertions

`src/viewport/gumball_move_fixtures.rs` includes six tests: 12 analytic numeric world/local axis/plane cases, six signed axis drag events, numeric cancel/invalid/no-op, multiple selection pending discard, selection change during captured drag, Escape cancellation. Tests compare existing sampled preview step path with actual evaluator output; they do not compare rendered pixels. Existing parent tests cover release position differing from hover, focus loss, stale revisions and click-only. The source graph and unrelated output are preserved.

## Reproduction and evidence gates

```sh
cargo fmt --all -- --check
cargo test --locked --bin NODES viewport::gumball::tests::move_fixture
cargo check --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
```

Local cargo/rustc/rustfmt unavailable and direct GitHub clone DNS failed; authored tests not locally compiled or run. On Windows: select one evaluated point/curve/mesh, enable Gumball, test signed X/Y/Z and XY/YZ/ZX drag/numeric entry; compare preview endpoints and evaluated coordinates; test release, Escape, focus loss, select a second object during/after drag (no commit), zero move, and Undo/Redo/reopen. Record exact checked-out SHA, DPI, screenshots and coordinates. No GUI measurement claimed. Parent must land and this stacked change be retargeted and rechecked before integration. Never merge automatically.
