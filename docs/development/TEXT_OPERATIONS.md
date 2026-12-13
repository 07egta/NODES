# Bounded text operations (Issue #400)

## Scope and coordination

Issue #405 concerns curve/surface nodes, not text. The actual text-value work is Issue #400 and draft PR #686. Current main has neither Value::Text nor src/text_nodes.rs. This PR adds an independently buildable, UI-free kernel; it intentionally does not introduce or duplicate a value type, Panel, serialization, tree implementation, or geometry kernel. Connect the existing text node proposal to these functions after the text-value work lands.

## Compatibility contract

| Operation | Behavior |
| --- | --- |
| Concatenate | Ordered concatenation without separator |
| Text Join | Ordered list plus literal separator, including empty fragments |
| Text Split | Literal delimiter (existing proposal) or independent Unicode separator characters (GH-style); empty delimiter splits into Unicode scalar values |
| Replace Text | Non-overlapping literal replacement; empty search is invalid, empty replacement deletes |
| Text Length | Unicode scalar count, explicit UTF-16 and UTF-8 byte counts available |
| Text Fragment / Substring | Zero-based scalar indices, optional negative offset, strict bounds |
| Format | Indexed and automatic fields, repeated single argument, escaped braces, F/E/G numeric subset, locale invariant |
| Match Text | Optional whole-string wildcard (*, ?, escapes) AND optional regex search; case sensitivity option |
| Text Case / Trim | Unicode default casing and whitespace trimming |

Examples are verified by expected-value tests in src/text_ops.rs. Grasshopper public descriptions:
- https://grasshopperdocs.com/components/grasshoppersets/concatenate.html
- https://grasshopperdocs.com/components/grasshoppersets/textJoin.html
- https://grasshopperdocs.com/components/grasshoppersets/textSplit.html
- https://grasshopperdocs.com/components/grasshoppersets/matchText.html
- https://grasshopperdocs.com/completeIndex.html

These are documented behavior targets, not results of running Rhino. Exact Rhino behavior for empty fragments, combining marks, wildcard escaping and formatting culture is unverified. Scalar indexing intentionally does not promise grapheme clusters; UTF-16 length is explicit. Formatting does not implement all .NET numeric or culture-dependent formats. Rust regex intentionally rejects lookaround and backreferences.

## Resource limits

20,000 UTF-8 bytes per input/output, 16,384 list elements, 2,048 UTF-8 bytes per raw pattern, regex size and DFA-cache limits of 256 KiB each, parser nesting 64, numeric precision 0..12. Bounded output construction rejects expansion without allocating an unbounded intermediate result. Unicode casing uses a bounded input and checks its output. Regex uses the non-backtracking Rust regex crate; the limits are per evaluation, not a global graph scheduling or cancellation guarantee.

## Verification

Run cargo fmt --all -- --check, cargo test --locked --lib text_ops, and cargo clippy --locked --all-targets -- -D warnings in CI. Cargo and rustfmt were unavailable in the authoring environment; no test pass or performance improvement is claimed. The lockfile adds only the regex package and three transitive packages, with existing memchr reused; the locked build must verify the manually assembled lockfile.

## Node integration

Preserve the existing TextJoin two-item ports as Concatenate semantics (do not silently reinterpret old graphs), add a separate list-access Text Join, and expose Text Fragment and Match Text. Keep the existing TextSplit literal delimiter behavior available and add an explicit separator-character mode. Wire adapters to the kernel with the existing evaluator's item/list mechanisms and preserve numerical boolean representation. Do not change Data Tree core or Panel UI.
