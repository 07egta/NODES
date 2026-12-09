# Clipboard rigid placement and endpoint contract

Stacked on clipboard Draft PR #1219 (parent `8bfa078ab14e97dbc19f5db40dff198a2c3d3e0c`), rather than duplicating its cross-document clipboard implementation. Main was audited at `29305e2b9b9015ac1143966cab004438eed03623`; #1457 also integrates #1219 and should receive this narrow follow-up when appropriate. Do not merge automatically.

## Behavior

Previously each translated coordinate was clamped independently to the existing ±1,000,000 canvas range. A selection at an edge could collapse multiple node positions. Limit the common translation independently on each axis instead, preserving the fragment layout subject to f32 storage precision. Nonfinite translations and invalid source coordinates are refused before publication; an empty selection remains a no-op. No new clipboard format or policy.

- Existing graph API capture/paste_at/duplicate: snapshot values, sparse selection including a stale ID, reordered node storage, position bounds, fresh IDs, retained original nodes and inbound/outbound wire policy.
- Existing tagged PortClipboard: X and Z outputs into different input ports of one node; authored interleaved wire order; repeated paste despite colliding destination IDs; duplicate retains inbound wires but never clones outgoing wires to unselected nodes; literal evaluator checks.
- NaN and infinities: ordinary paste, paste_at, duplicate and tagged paste/duplicate reject atomically.
- Existing #1219 fixtures remain; apply its CI-reported formatting-only hunks.

## Verification

Run `cargo test --locked --test clipboard_placement_contract` and `cargo test --locked --test document_clipboard`. Existing Check runs all targets on Linux and Windows. The parent had a formatting failure (run 47937835666); its two reported source/test formatting hunks are applied here. The new branch requires independent CI. Local Rust toolchain and direct Git network are unavailable in this session; no local compilation or execution is claimed. Native GUI/OS clipboard and true ordered multi-source input support are not covered by these API fixtures. No save codec, Cluster, Undo, security policy, or evaluator implementation changes.
