# AI edit review (stacked follow-up to #1129)

This change supplies a native egui review surface and independent synthetic
Graph API v1 fixture. It is a **trusted-host adapter**, not a second authority,
MCP transport, collaboration merge, or undo stack.

## Host contract

- Obtain the selected document's existing Session and Grant from #1129.
- Call Review::prepare with the revision the AI inspected. It delegates to the
  existing detached preview, validation and evaluation. Hold the returned Review
  unchanged; display its rows with Review::show (on the UI thread).
- The view shows before and after values for node additions/deletions, wire
  replacement/disconnection (including wires targeting a removed node), stored
  numeric parameters, group membership and downstream impact. Absent values
  are shown as absent, not zero. The rows describe the **net** candidate diff,
  not intermediate operations or effective evaluated port values.
- Only a real trusted-user click may supply Decision::Apply. Call finish on
  the same Session/Grant; it calls the existing approve and commit methods.
  All changes through this adapter require explicit user confirmation, even
  ordinary edits the underlying authority otherwise permits.
- Reject consumes the candidate through existing discard. Closing a dialog
  without a decision must drop the Review. No implicit apply. Disable Apply
  on stale revision; the existing Session still rejects stale/cross-session/
  wrong-grant requests at the authoritative boundary.
- Do not expose the adapter's finish, Decision or host approve to an LLM/MCP
  client. Route all review-mode host edits through this surface. A caller
  bypassing it retains #1129's original ordinary-edit policy.

The production desktop dispatcher does not yet own this Session, and the
MCP transports are not yet routed to it. This is a reusable panel, not a
claim of live desktop/MCP enforcement. Worker scheduling, focus/window
lifecycle, and wiring the selected document remain integration work.

## Independent fixtures

The two JSON fixtures are original, synthetic and covered by repository
MIT OR Apache-2.0. They do not contain Rhino/Grasshopper assets. Base IDs 0–5;
the batch creates IDs 6–7, removes IDs 3 and 5, replaces the input on node 2,
removes the outgoing dependency of 3 from node 4, and changes node 1 from 3
to 5. Node 5's two incoming edges must appear even though its target is removed.
Literal result oracles: node 2 = 12, node 7 = 9.

Run `cargo test --locked --test ai_edit_review_tests`. Tests also cover reject,
abandon/drop, invalid partial batches, final cancellation, stale revision after
undo ABA, and egui drawing without input. They compare serialized originals
and native revision/history behavior, not a mock transaction owner.

## Validation

Parent: #1129 head 6cf97776f1c6b63bd25865b5541037276d54debe.
Main inspected: 29305e2b9b9015ac1143966cab004438eed03623.
This PR targets the existing authority branch to isolate its own changes.
Local cargo/rustfmt/rustc and git clone are unavailable. No local Rust checks
or interactive Windows/MCP verification are claimed. The existing Check
workflow includes formatting, locked check, strict Clippy and all-target
tests. The develop/ branch push is intended to test the exact head, while
pull_request runs may test a synthetic merge SHA. Verify actual run SHA and
conclusions before accepting; do not merge this draft.
