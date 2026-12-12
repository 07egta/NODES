# Dynamic output retirement (#1403)

This is a stacked native-model increment on #1117 at
`09673247367e890f9c847fe44fa79cb33782da09`, not a replacement graph, a production canvas, or
a file codec. Current main inspected: `29305e2b9b9015ac1143966cab004438eed03623`.
Do not close #1403 or merge automatically.

## Contract

- Built-in primary/XYZ/Dispatch IDs and fixed extra descriptors stay intact.
  New identities created through `edit_dynamic_outputs` are explicitly dynamic.
  Existing extras remain fixed unless a future owner implements an explicit,
  versioned migration; do not infer ownership from the label or index.
- Compare the full old declaration sequence; addition/reordering and removal
  commit only after validation of the final graph. Unaffected wires remain
  byte-for-byte equivalent and in their authored order. Connected removals
  require the exact current outgoing Wire sequence (stale confirmation
  reports the actual wires and changes nothing). There is no fallback to a
  neighboring port or primary port.
- A removed ID is retired, including unwired removal. It cannot be reused
  through either the new method or the existing declaration/rewire APIs.
  Re-adding a similarly named slot requires a fresh ID and manual connection.
  The successful edit returns the retired endpoints and disconnected wires
  for UI diagnostics; later use of an invalidated endpoint returns
  RetiredOutput. Unknown IDs are still UnknownOutput.
- Active extra declarations plus retired IDs share the 65,536 global model
  budget; deletion does not reset the lifetime budget. Removing the owning
  node clears its ledger; the existing node allocator never reuses node IDs.
- The lossless in-memory PortGraphParts handoff now has a required
  dynamic_outputs map (Active/Retired per PortRef). Its raw constructor
  rejects inconsistent entries, collisions and live retired wires.
  Legacy downgrade rejects even an otherwise empty retired ledger.
  This additive public struct field requires updating downstream struct
  literals; it does not alter PortRef, OutputPort or built-in IDs.
  Snapshot restoration demonstrates historical identity, not actual editor
  Undo/Redo integration. A history owner must prevent stale out-of-history
  references from surviving branch changes; never restore a snapshot into
  an unrelated graph or treat a retired reference as a fresh connection.

## Parallel ownership and remaining gates

- #1237 uses deterministic signed-offset IDs. It must map semantic offsets
  to fresh identities before allowing delete/re-add, rather than changing
  the existing offset meanings or blindly recycling them. #1235 implements
  Sift slot values/limits; #1119 grouped fixed outputs. No node kernels changed.
- #1118/#1045 must version and persist both active/retired ledger and ordered
  descriptors (including explicit loss refusal). Existing tagged/v1 readers,
  native .morph/GHX, normal canvas, actual undo/redo and evaluator integration
  remain unchanged and unverified. Do not claim these gates pass; the legacy
  metadata alone is not a lossless save. GHX must explicitly reject unsupported
  dynamic declarations, not emit a misleading projection.
- GH1/2 runtime compatibility is not claimed. Lifetime identity and bounds
  are NODES safety policies; node-local semantics belong to #1237/#1235.
- #1117 CI run 47938361373 failed at rustfmt (one input_spec signature hunk);
  applied that exact correction in the touched file. Other quality steps and
  Windows were skipped. #1237 47939077812 failed, #1235 47939001332 failed,
  #1119 47938938045 failed. No inherited pass assumed.

## Tests

Independent fixture uses sparse IDs 7/42/u32::MAX, removal of a connected
middle slot, ordered fan-in and fan-out, confirmation races, duplicate/type
and fixed-ID errors, non-reuse via all declaration APIs, exact part handoff,
malformed handoff, legacy downgrade refusal and lifetime resource limit.
Run `cargo test --locked --test dynamic_output_retirement_1403` plus the
existing full fmt/check/strict Clippy/test gates. Local Rust toolchain and
direct GitHub DNS are unavailable; authored tests are not local test results.
CI must be recorded against the exact new SHA (not merely a merge ref).
