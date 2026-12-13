# GH/GHX import compatibility fixtures (Dec 8, 2026)

Audit base: `29305e2b9b9015ac1143966cab004438eed03623`. Refs #1048, #261, #1045 (partial, do not close).

## Provenance and redistribution

All three GHX XML archives are original synthetic test data authored for this repository, distributed under the repository's MIT OR Apache-2.0 terms. No copied Grasshopper documents, binaries, plugins or executable payloads. Standard component GUIDs come from the existing NODES mapping in src/ghx.rs; other GUIDs beginning d08c0000 are invented for the tests. Parameter layouts are deliberately minimal structural examples, not GH_IO-produced exports. XML chunk counts are populated; physical ordering is intentionally different from index order. No Rhino or Grasshopper runtime verification was performed.

## Independent expected contracts

| Fixture | Oracle | Expected on the audited main (source review, not runtime evidence) |
| --- | --- | --- |
| legacy-chain.ghx | Nested DefinitionProperties; six objects, three standalone sliders (-2.5, 4, 3), legacy Subtraction and Multiplication, Construct Point; shuffled objects and port chunks, seven resolved wires, fan-out, nickname and hidden flag; 4-(-2.5)=6.5; 6.5*3=19.5; point (19.5,-2.5,4) | Inspect + strict scalar import + native evaluation; slider editing metadata is not losslessly imported |
| opaque-endpoints.ghx | Unknown synthetic component deliberately named Addition; nonzero library GUID; three distinct output instances; five consumer edges plus one slider edge; slots 1 and 2 of A are respectively missing and an input GUID (not an output); A slots 0/3 resolve to output 2/0, B resolves to output 1 | Inspection preserves slots, endpoint identity, opaque payload and diagnostics; strict conversion refuses |
| missing-scalar.ghx | Two known candidates, one resolved wire, Subtraction B has no source/default | Inspect succeeds, strict conversion refuses rather than using a NODES default |

File boundary checks also exercise native save/load of the supported graph, exact source preservation, refusal without overwriting an existing valid destination, and .gh extension refusal. XML renamed to .gh and non-XML bytes are **negative controls only**, not valid binary GH fixtures. Native GH binary loading and GHX export are not established by these tests. No actual GH binary fixture could be sourced/validated within this task.

## Separate codec reproduction

Run `cargo test --locked --test ghx_slider_range_repro -- --ignored --nocapture`. The desired contract is to preserve authored slider bounds or explicitly refuse unsupported conversion. Main statically accepts Min/Max/Digits/Interval, validates value against Min/Max, then stores only the numeric value. Native Number uses fixed [-1e6, 1e6] bounds. The ignored regression is expected to fail at this base; it must not be counted as a passing compatibility check. Digits/Interval retention is likewise unverified in native conversion; this reproduction targets range only. No codec fix is included.

## Run and evidence

`cargo test --locked --test ghx_compat_dec08`

Existing Check workflow (cargo fmt, check, strict Clippy, all-target tests) runs for PRs and pushes to develop/**. Use the push run's exact head SHA, not the PR merge candidate SHA, for exact-head evidence. Local Rust execution was unavailable (no toolchain; Git clone DNS failed). Record CI status separately; do not infer pass from static review.

## Non-overlap

#1045 and #1225 own native persistence; #857 and #1123 own GHX parser/endpoint migration; #1100 migration reports; #1159 multi-port integration; #1201 load performance; #1234 export golden and licensed sample; #1453 typed defaults/opaque cluster. Their existing changed-file lists were reviewed. These new fixtures cover nested legacy layouts with noncommutative arithmetic, name spoofing and input-as-output references, missing scalar fallback, and slider-range loss independently. No src/, shared tests, codec, dependency, registry, evaluator or workflow changes. Do not merge into main.
