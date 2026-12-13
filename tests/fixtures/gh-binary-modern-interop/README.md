# GH binary and modern GHX supplemental import corpus

Base: `29305e2b9b9015ac1143966cab004438eed03623`. Refs #261, #1048 (partial, do not close); #1045 native persistence is out of scope.

## Provenance and redistribution

- `upstream/simple_def.gh`: unmodified 2817-byte **actual binary GH document** from [McNeel Rhino developer samples](https://github.com/mcneel/rhino-developer-samples/blob/49b52d4590ea445cfc4d245986d8f736e64b029d/rhino.inside/dotnet/SampleRunGrasshopper/simple_def.gh). Upstream commit `49b52d4590ea445cfc4d245986d8f736e64b029d`, Git blob `433a552ae30f821aaf61bbdc5fe0ffebc0c14565`. The copied blob SHA matches exactly. [Root license](https://github.com/mcneel/rhino-developer-samples/blob/49b52d4590ea445cfc4d245986d8f736e64b029d/License.md) explicitly permits redistribution; the unchanged text is included as `upstream/License.md`. [Upstream Program.cs](https://github.com/mcneel/rhino-developer-samples/blob/49b52d4590ea445cfc4d245986d8f736e64b029d/rhino.inside/dotnet/SampleRunGrasshopper/Program.cs) opens this sample with GH_DocumentIO. NODES does not execute it or claim its nodes are mapped. No actual GH runtime is available here.
- The five XML fixtures (including the reproduction) are independently authored synthetic archives licensed under the NODES repository's MIT OR Apache-2.0 terms. The known Number Slider, Addition and numeric ParameterData type GUIDs are from the audited `src/ghx.rs`; all GUIDs prefixed `d08b0000` are synthetic, not registry candidates. Physical XML ordering is deliberately reversed/shuffled. These are not GH_IO-generated archives or Rhino evaluation recordings.

## Explicit expected results (source-reviewed, pending execution)

| Input | Independent oracle |
| --- | --- |
| modern-scalar.ghx | Sliders 8 and 3.5 feed A and B despite reverse XML object/port order. Three native nodes, two resolved wires, output 11.5. |
| modern-b-fanin.ghx | A=3, B source indices [0: 6.5, 1: -1.5] physically reversed; ordered native MergeTree on B, result [9.5, 1.5]. |
| modern-opaque.ghx | Unknown external component; two output parameters share a type ID but have distinct instance IDs and indices, output 2 unused. Three resolved edges including output 1 to A and output 0 to B; inspection retains full source, strict conversion refuses. |
| missing-output-type.ghx | Valid endpoint references and port count, absent OutputId for output 0; inspection succeeds, strict conversion refuses inconsistent OutputCount. |
| upstream/simple_def.gh | Explicit refusal of actual binary path and the same bytes renamed .ghx; both prior report and native destination unchanged. **No GH binary parsing or evaluation.** |

The strict reproduction in `codec-repros/unknown-input-type.ghx` differs from modern-scalar only in InputId[1] (unreviewed synthetic type). A modern Addition with one source per input is allowed by main even though only count/contiguity of InputId/OutputId are checked; the special two-slider fan-in has a separate exact-type check. The desired behavior is refusal, not an inferred mapping. The ignored test is expected to fail at the pinned base; it is **not** counted as a successful compatibility check. No codec implementation changed. Related #1123 explicit endpoint migration and #1453 typed default work are separate; this is a type-GUID check, not scalar typed-value parsing.

## Run / status

From the repository root:

    python3 scripts/verify_gh_binary_modern_fixtures.py
    cargo test --locked --test gh_binary_modern_interop
    cargo test --locked --test ghx_modern_type_id_repro -- --ignored --nocapture
    git hash-object tests/fixtures/gh-binary-modern-interop/upstream/simple_def.gh

Expected hash: `433a552ae30f821aaf61bbdc5fe0ffebc0c14565`.

The isolated GH binary and modern GHX fixture checks workflow checks out the exact PR head SHA, verifies it with git rev-parse, and runs independent Python layout/provenance verification and focused Rust fmt/check/strict Clippy/test. The explicit ignored known-gap diagnostic is separate and non-blocking. The existing Check workflow still runs unchanged; its push run can be cancelled by the PR merge-candidate run, which is why the dedicated workflow exists. Local Rust execution is unavailable (cargo/rustc absent, direct Git clone failed DNS); this is not an executed compatibility claim. Actual Grasshopper import, native GH binary support, GHX exporter, real GH multi-output numerical equivalence, and editing semantics remain unverified.

## Coordination

Complementary to the parallel `develop/ghx-fixture-compat-dec08` legacy chain/opaque/missing scalar/slider-range audit (which had no real binary sample). Related #857 (port identity), #1123 (endpoint migration), #1100 (reporting), #1159 (multi-port E2E), #1201 (load perf), #1234 (export golden), #1453 (typed defaults), #1225/#1045 (.morph). No shared source, native codec, manifest, registry, evaluator or existing workflow files changed. Added a dedicated CI workflow and independent Python verifier only. Keep Draft; do not merge.
