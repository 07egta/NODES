# Native port-file persistence bridge (#1045, partial)

Baseline: db4e2d07ffa13e790e50d19e52a29ba082d2fdcd (original fixtures from b6adb9e7688104acc1971ac87c617ca8b9fc0699). #312, #867, #855 and #876 were merged when inspected. #746 remains open (experimental editor/copy) and #939 remains open (native v1 integrity). This change does not depend on either unmerged PR. It shares only the backup writer and module registration in persistence.rs; the previous v1 backup behavior remains unchanged.

## Contract

- `persistence::ports::PortFile::open` accepts current v1 and tagged v2 through the existing bounded, strict PortProject codec. Keep the exact opened bytes for a stale-save check; reload replaces the in-memory value only after success.
- V1 migration never overwrites the source. `save_copy` uses the same tagged v2 format and publishes a completed, synced sibling payload without replacing any existing destination: an atomic hard link first, then an atomic no-replace rename where available (Windows, Linux, macOS), otherwise fail closed without copying into the final path or exposing a partial destination. `save_legacy_copy` uses the strict primary-only conversion; no secondary endpoint is silently translated or discarded.
- Explicit manual save of an opened v2 document retains the previous exact bytes in the ordinary backup directory. Reject stale/deleted sources and invalid edits; this check is best effort, not a lock or compare-and-swap across processes.
- Existing v2 wire order, NodeId, PortId, input keys, node state, metadata and controls are retained. Names/types of supported declared outputs are resolved through the current registry; no duplicate registry or new disk format is introduced.
- The manual PortFile reader rejects duplicate JSON object members, including nested parameter maps and escaped aliases, before typed deserialization can collapse them. Reload remains failure-atomic. The ordinary legacy decoder and tagged inspector are unchanged.
- Unsupported nodes, formats, ports and malformed data fail closed. Source bytes are never rewritten by open/reload. Unknown-node editable placeholders and arbitrary unknown JSON fields are not implemented.
- The ordinary Project save/load and recovery APIs are unchanged. Current v2 only represents one source per input; actual fan-in, persisted custom output descriptors, native canvas integration and regular-save default migration require #1042's graph contract and follow-on integration. Do not close #1045 on this PR.

## Regression evidence

Historical fixtures are verbatim copies from `examples/01.morph` and `examples/experimental/point-ports-v2.json` at the baseline. Tests cover v1 evaluation equality, tagged XYZ and Dispatch, wire-array order, exact backup bytes, duplicate copy rejection, unknown nodes/ports, malformed/oversized files, stale save, reload and strict downgrade. Two additional regressions cover duplicate nested JSON members in v1/v2 (including escaped aliases) and invalid edits before copy/save or backup publication. Existing Dispatch tests from #855/#876 are not modified.

The original PR head 1ca334e782c2097d737eb1b0979b2d628b9528a6 failed formatting in Check run 47823696288; all four reported hunks were addressed. Remaining steps were skipped. Required verification (not run in the authoring environment):

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test port_file_persistence
cargo test --locked --test dispatch_named_ports
cargo test --all-targets --locked
```

No local Rust toolchain, direct Git DNS, or physical Windows GUI verification. Review and CI are mandatory.
