# GOOD DESIGN Ω04 — node discovery

Base: `f6852d1e98923d9549c369d75bfdf59ab95ed8cd` (main). Scope: desktop node library, shelf, search ranking and local usage counts.

- Source of truth: `NodeKind::all()` and `NodeSpec`. The custom Cluster definition remains outside the picker. No node IDs, ports, saved projects or kernel metadata are renamed.
- The discovery taxonomy separates math, points/vectors, curves, surfaces, solids, meshes/SubD, patterns, biology, physics/mechanisms, data, transforms, analysis, fabrication/I/O and display. GPU and Other categories appear only if the registered catalog has matching nodes.
- The search index caches normalized Japanese/English keywords, English enum names, existing aliases and discovery labels. Query parsing occurs once per rank call. Existing intent and wire compatibility logic is retained.
- The frequency tab shows successful manual node additions in descending local count. Older settings have no historical counts. Counts are not sent over the network. Favorites and recent history retain their existing storage.
- Search result order is deterministic; lexical relevance is stronger than recency/frequency. This is not semantic AI search or a claim that every operation is implemented.

Validation:
- Added catalog coverage, frequency and multilingual search tests.
- Run `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets`.
- Manual timing: `cargo test --release --bin nodes discovery_search_benchmark -- --ignored --nocapture` (check actual binary name in Cargo.toml). The benchmark reports warm p50/p95/max microseconds across seven queries, 700 samples. No performance claim until measured.
- This connector session cannot clone or execute Cargo; compiler, formatter, tests, native GUI and speed measurements remain unverified. Do not merge without green CI.
