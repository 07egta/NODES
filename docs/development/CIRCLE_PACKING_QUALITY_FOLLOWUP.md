# Circle packing quality follow-up (#664)

Stacked on #1173 (3a00cfe8e6dfce343039c8604deb21aecd02c0af).
Only the existing ScientificCirclePacking implementation and its unit tests are
changed; no duplicate node registration, shared kernel, graph/codec changes, or
other scientific adapters. The parent already validates a closed simple XY
polyline and has cooperative cancellation and a two-second deadline.

Five fixed candidate patterns: original horizontal hexagonal lattice, alternate
row phase, transposed hexagonal lattice with both phases, and square lattice.
Highest count wins, with first pattern winning ties. Stop early at the requested
count. No random seed required. Each pass checks at most 8192 candidates (at most
40960 overall), with 512 accepted circles and at most 256 boundary segments.
An over-budget pattern is skipped; all over-budget returns an explicit error.
A cancellation or deadline discards the whole result.

Candidate containment uses ray parity on the already validated exact polygon;
minimum Euclidean distance to all segments and pairwise center separation are
checked directly. No circle tessellation or repeated generic curve query.
Axial square spacing is not inflated, so exact tangencies can fit. Strict
comparison may conservatively reject a rounded tangent. This is ordinary
floating-point checking, not certified exact arithmetic. No holes, curved
boundaries, arbitrary planes, variable radii, or optimality guarantee. The
existing node's Point output is retained; radius remains the input parameter,
not a new output slot (separate multi-port integration remains needed).

Independent rectangle lattice enumeration predicts:
- 4x2, r=1, gap=0: original 1, square 2 (exact tangency).
- 6x6, r=1, gap=0: original 6, square 9.
- 3.8x5, r=1, gap=0: original 2, transposed hex 3.
- 4.5x2, r=1, gap=0.5: square 2, exactly 2.5 center separation.
- 30x30, r=1, gap=0.25: pattern counts 188, 187, 188, 187, 169; expected best 188.
Tests independently check every pair, boundary rectangle, deterministic repeat,
count limit, too-small sheet, over-budget and mid-search cancellation. Existing
concave-notch, zero-deadline and cancellation tests remain unchanged. Performance
fixture logs the elapsed time for two runs, not a universal latency threshold.

```sh
cargo test --locked packing_ -- --nocapture --test-threads=1
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
```

These are independently computed expectations, not observed Rust results.
The parent Check run 47844662053 failed at formatting, Windows skipped.
Unrelated parent formatting/compilation is outside this narrow follow-up.
No local Cargo/rustc/rustfmt. Exact new-head CI and eventual integration are
required. Keep draft; do not merge into main or close #664.
