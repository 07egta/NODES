# Independent GH/GHX fixture matrix (December 8)

Base inspected: `29305e2b9b9015ac1143966cab004438eed03623`. Related #1048 / #261; **not** a solution to #1045. All seven inputs here are newly authored synthetic text under the repository's MIT OR Apache-2.0 license. Standard GUIDs and archive layout are taken from existing NODES examples / implementation, not copied Grasshopper documents. Fake component/library/instance GUIDs and opaque payload are invented. No third-party files or Rhino SDK redistribution. These are minimal GHX-shaped test archives, not GH_IO exports; no claim Rhino can open them. `extension-only.gh` is deliberately plain text, NOT a genuine binary GH archive; it tests extension refusal only.

| Input | Independent expectation | Baseline scope |
|---|---|---|
| scalar-chain.ghx | XML child order scrambled; indexed object/port order; legacy point/subtract/multiply and modern add; 2+7=9, 9-2=7, 7*2=14, point=(14,7,-3) | strict scalar conversion and evaluation |
| ordered-fan-in.ghx | source index 0=7, 1=2, physical Source tags reversed; B=2; result [9,4] | reviewed two-slider modern Add slice only |
| opaque-multi-output.ghx | distinct output GUIDs 112/113, logical source order 113 then 112, foreign library, opaque Unicode metadata | inspection only; strict refusal |
| missing-source.ghx | source 999 absent; one unresolved edge, no conversion | refusal |
| missing-default.ghx | unconnected point Z with no persistent scalar | inspection succeeds, conversion refuses |
| mapped-extra-output.ghx | deliberately malformed known Add GUID with extra output 54 referenced by downstream node | mapped candidate != convertible; no fallback to primary |
| extension-only.gh | non-GHX extension refused | NOT real binary decode verification |

## Separated limitations / reproduction

- Slider metadata: scalar-chain has custom Min=-2.5, Max=12.5, Digits=3, Value=2. Report retains the exact XML and opaque object details, native Number stores value but uses global spec range [-1e6, 1e6]; custom bounds/digits are not migrated. The named gap probe detects this difference, and passing that probe does not indicate slider UI parity. If range migration is implemented, revisit the probe rather than preserve the gap.
- Unknown/multi-output: all endpoints can be inspected in the opaque case, but the current strict converter refuses unknown components and extra-output scalar signatures. Real XYZ/Dispatch conversion needs the endpoint work in #1123; do not infer actual Grasshopper runtime behavior from synthetic signatures. The malformed Add case specifically ensures a mapped GUID is not a conversion certificate. No real multi-output GH1 component identity is asserted here.
- Binary GH: `read_ghx` explicitly refuses .gh. No genuine, licensed GH binary fixture or GH_IO/Rhino runtime available here. Native binary decode and export remain unverified. #1234 owns export golden and licensed GHX sample; #1123 owns licensed external sample/endpoint mapping, #1453 typed defaults/opaque cluster, #857 missing output identities, #1100 migration reports, #1201 performance, #1159 cross-boundary native E2E. This matrix adds separate files and no production or common codec changes. #1045 is untouched.

Run `cargo test --locked --test ghx_fixture_matrix_dec08 -- --nocapture`. CI checks the exact PR head SHA with read-only permissions. Local checkout and compiler were unavailable at authoring; static source review is not runtime verification. CI status must be taken from the actual head workflow run; Rhino/GH_IO validation is not included.
