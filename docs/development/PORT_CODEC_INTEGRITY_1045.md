# Shared native port-codec integrity (#1045, stacked increment)

This increment depends on draft #1118 at `59c122ca2f9e369cba930c8f72325eecccfe0a84`; it does not compete with its manual save/copy bridge or #1163's lossless read-only diagnostics. Main at initial inspection was `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.

- Move the existing duplicate JSON member visitor into a shared private persistence module. All existing PortProject byte/file readers now reject ambiguous nested object members before typed deserialization. The manual PortFile path uses that same guard rather than parsing twice.
- Tagged-only loading still rejects legacy input, preserves the existing cancellation checks around the bounded parsing phases, and never rewrites the source.
- Sparse node IDs, three ordered XYZ wires (including two consumers of the same Z port), an unused Y port, and independent arithmetic expected values are covered by a literal .morph fixture.
- Legacy migration, escaped duplicate keys, invalid data retention and strict downgrade rejection are covered. No changes to the ordinary v1 reader/writer, schema, graph model, evaluator, UI, GHX, autosave, recovery or I/O publication.

This is **partial** #1045. #1117's native ordered fan-in and owned dynamic declaration contract remain prerequisites; unknown node kinds cannot yet be edited and resaved, and #1163 preserves rejected source bytes as read-only. The current tagged v2 format does not serialize custom output descriptors, and this increment does not invent a competing format. Normal editor integration is not complete. Do not close #1045 or auto-merge.

CI: existing Check workflow; the develop branch push is intended to test the actual head SHA, in addition to PR merge-ref testing. No local Rust toolchain or direct Git DNS is available. Run `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, and `cargo test --all-targets --locked`. No test success is claimed until observed.
