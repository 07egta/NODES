# Morph compatibility pre-merge gate (#1051 / #1045)

Independent, test-only proposal based on `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Fixtures are hand-authored and the shipped historical example is reused. Never regenerate expected data from the candidate codec. JSON object order/whitespace is intentionally ignored; arrays, IDs, fields, known metadata, sparse baked branches and f64 parameter bits are checked.

Run on the exact candidate merge commit, not just a PR head:

```sh
git rev-parse HEAD
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test morph_merge_gate
cargo test --locked --test persistence_tests --test experimental_point_ports_example --test dispatch_named_ports --test tagged_dispatch_curve_transforms
cargo test --all-targets --locked
```

Existing Check runs all-target tests; no workflow change. Apply these tests and unchanged fixtures independently to every candidate that changes persistence, the graph schema, node registrations, port definitions, or migration. Record base SHA, PR head SHA, tested merge SHA, OS, and individual results. Missing/failed/skipped checks are not passing. Re-run on any changed SHA. Do not enable automatic merging solely because this narrow test passes.

The legacy oracle contains sparse/out-of-order IDs, parameter bits, named inputs, fixed payload/restoration links, off state, ordered controls, group membership and notes. Tagged oracle checks reversed wire-array order, XYZ IDs, metadata, an off consumer, numeric output and lossy downgrade rejection. Unknown tagged fields, node types, ports and same-input fan-in may be rejected or preserved exactly; rejection is safe but **not** feature compatibility. Legacy unknown/invalid documents must not be silently replaced. The test currently targets existing v1 and experimental v2 APIs, not a new native format. When adding future support, add a separate positive fixture and explicit migration expectation rather than deleting a check.

Remaining: positive native same-input fan-in, persisted arbitrary output declarations, real user projects not in repository, unknown editable placeholders, nested cluster migration, normal GUI save/reopen, backup/recovery integration, Windows interactive testing. Existing regressions cover additional cases. No Rust/CI success claimed until exact candidate checks complete.
