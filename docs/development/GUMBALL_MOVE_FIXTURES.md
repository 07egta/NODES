# Gumball move regression fixtures

This is a stacked test-only change on #941 at `129a4d378849b1216c0c85b19b97fc94c83ee8a0`.
Starting main: `ce63f51c848f4d91eea199396165a292f2e11f2d`. Main has no
`src/viewport/gumball.rs`; do not duplicate the implementation there.
The parent was 5 commits ahead and 277 behind main at the initial comparison,
and GitHub reported it as not mergeable. Do not merge this child or its parent
until integration and quality gates have passed.

## Automated assertions (authored, not executed locally)

| Case | Independent expectation |
| --- | --- |
| X/Y/Z, both signs | Drag by half the projected axis; only the selected world coordinate changes by signed half the screen handle's world length. |
| Drag/commit | Sampled preview endpoint matches the analytic coordinate; the existing evaluator returns the same coordinate after one Move node is added. Original graph stays unchanged during preview. |
| Numeric local X | A local displacement of -7 with +90 degrees around world Z yields world (0,-7,0), regardless of the custom pivot or inactive-axis inputs. |
| Escape during drag | Preview amount resets; release cannot commit; original graph and ID sequence remain unchanged. |
| Missing eligible single selection | The existing host supplies no candidate for zero/multiple selections. Gumball drops the pending operation and cannot edit the graph. |

The pointer fixtures exercise the existing headless egui harness, sampled
preview transform path, actual Commit::apply, and Evaluator. The screen-space
assertions allow 1e-4 world units because pointer/projection coordinates use
f32. This is not a rendered-pixel or Windows desktop measurement.

Run from the child branch:

```sh
cargo test --locked --bin NODES viewport::gumball::tests::move_fixtures
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

## Windows / host acceptance (unrun)

- Drag each visible axis positively and negatively; compare the preview and
  final evaluated geometry using known coordinates. Try different camera
  angles; near edge-on axes must not capture an unsupported gesture.
- Apply a numeric local-axis movement, including a non-origin pivot. Confirm
  that the original graph branch and unrelated wires are preserved.
- Drag and cancel with Escape, then release. Repeat with selection change or
  focus loss. No Move node or history entry should be created.
- Select two distinct nodes and attempt a drag. The existing app gate
  (`canvas.selected.len() == 1` both before and after gesture) must prevent
  a commit for either node. Confirm coordinates and graph are unchanged.
  This is a rejection case, not supported multi-object translation.
- A genuine independent-CAD multi-object Gumball needs the scene/selection
  and transaction integration; do not infer it from this test-only change.
  #1134 and #1137 are separate prerequisites for that host.
- Verify history and save/reopen on the integrated Windows build; record
  exact checkout SHA and operation logs.

## Verification limits

Parent Check [47715834779](https://github.com/07egta/NODES/actions/runs/47715834779)
failed in Linux formatting; check, Clippy and test were skipped, and the
Windows job was skipped. No local cargo, rustc or rustfmt was available;
direct GitHub clone also failed DNS. Record child Actions status separately.
No changes to movement, rotation, scaling, snapping, transform math, app
selection, graph schema, history or renderer are made by these fixtures.
