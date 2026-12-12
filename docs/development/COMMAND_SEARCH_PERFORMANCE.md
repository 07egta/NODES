# Command search performance

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Scope: desktop command palette and the explicit `>` command search. Node search is implemented independently in #954; do not duplicate that index. #807 owns the same-frame text edit / IME activation and rendering changes; no changes to `show`, keyboard handling, command execution, IDs, aliases, catalog definitions or availability rules here.

## Design

- Build a small dense, normalized text index once for each fixed registry, from existing labels and keywords. The desktop registry has 32 commands; the explicit prefix registry has 11. A dense scan is appropriate at this scale rather than a large inverted index.
- Normalize the query once. Preserve all original weights, exact, prefix, partial, and multi-token matches, stable tie order, Japanese readings, full-width conversion and English/alias matching. No fuzzy command execution.
- Reuse the desktop's most recent raw query and ranked row indices per thread, bounded to 512 query bytes. The registry is regenerated from the current context on every call; enabled flags, disabled reasons and actions are never cached. The static registry order is invariant across contexts, verified by comparisons with the full original results over all 32 flag combinations.
- An unchanged query skips normalization, matching and sorting. A changed query performs a bounded scan of normalized fields. Empty queries preserve registry order. The prefix path has a separate index and no context-dependent state. No new dependency or background worker.

## Validation

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo test --release --locked --bin NODES command_search_benchmark -- --ignored --nocapture --test-threads=1
```

The non-ignored tests compare the complete old and new ordered command objects (including actions, enablement and reasons) on all 32 contexts; cover prefixes/suffixes, aliases, Unicode and multi-token input, cache reuse, long queries and context changes. The explicit-prefix test compares with the original ranking.

The release benchmarks report first lookup and p50/p95/max per lookup in ns, comparing the original full scan and the indexed paths; the desktop benchmark separately measures changed and repeated queries. Both assert equal results. Includes command registry/context preparation for desktop; excludes GUI event processing and rendering. It measures actual registries, not a synthetic command count. Run on Windows for end-to-end UI and IME latency; a 16 ms frame budget is a target, not a measured guarantee.

No local Rust toolchain or repository clone is available in the authoring environment. Code and fixtures have not been locally compiled or timed. Existing Check and a dedicated exact-head benchmark workflow are the intended verification; no speed claim until measured. #954's older head passed Check but must be reconciled with current main and #884/#1154 separately. Do not merge without CI.
