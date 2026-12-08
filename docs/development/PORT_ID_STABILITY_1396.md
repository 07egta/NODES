# PortId identity audit — #1396 (partial)

Audited main: `54b8034b38e25038460ccc14e0ae30952ddf6565`.

## Existing contract and bounded fix

- PortId is scoped to a node kind; PortRef is the pair of authored NodeId and PortId. Numeric equality of Dispatch A and Point X (1) is intentional. The primary remains 0.
- Current declared_outputs computes fixed descriptors: XYZ for Point-typed outputs and A/B for Dispatch (Any). No catalog duplicate was apparent in source inspection; the catalog-wide fixture checks it at runtime.
- The old lookup selected the first matching ID. If a future descriptor mistakenly repeats an ID, order could decide the chosen type. The private lookup now rejects a duplicated requested ID, including the gesture-start path. Synthetic duplicate fixtures exercise both declaration orders. This is a preventive guard, not a claim of a reproducible existing duplicate.
- Node names and positions are metadata. Actual tagged connections retain numeric source identity and stable target input key. Reopen preserves authored IDs; a newly allocated node after deletion has a new identity, and old references fail closed until explicitly repaired. There is no automatic ID reassignment, alias or migration.
- The tagged format and ordinary v1 editor remain unchanged. Port output rename/reorder in the fixture uses synthetic copies of public descriptors, not real UI customization. Native arbitrary outputs, dynamic retirement, GHX migration, GUI interactions and future schema versions are not certified.

## Independent checks

`cargo test --locked --test port_id_stability_1396` (three integration cases) and `cargo test --locked --lib output_lookup_rejects_duplicate_id_in_either_order` (one focused unit case); the standard Check workflow runs fmt, clippy and all targets on Linux and all targets on Windows. Literal IDs and asymmetric expected values cover Point, ConstructVector and Dispatch; duplicate node labels, reversed descriptor order, reversed authored node/wire order, encoded/reopened document, delete/recreate, stale gesture and atomic unknown-output refusal are covered. Do not count these tests as passed until the candidate SHA's workflow has executed them.

## Coordination

Checked #1117 (native graph; separate module declaration), #1447 (dynamic retirement), #1119 (grouped kernels), #1130 (native evaluator), #1165 (lowering cancellation/cache; distinct hunks), #1442 (preview module), #1115/#1577 (canvas), #1131 (capability catalog), #1114 (cluster), #1159 (E2E), #1565 (AI fixtures), #1554 (point coordinate kernels). No dependency on those unmerged branches. No save codec, new port schema, evaluator scheduling, dependency, workflow or UI change. Reconcile shared-file edits when merging; keep this PR in Draft and do not close #1396.

Local checkout was unavailable (container DNS cannot resolve github.com and cargo/rustfmt were not installed); Rust execution and formatting are unverified locally. CI evidence must be attached to the exact candidate HEAD.
