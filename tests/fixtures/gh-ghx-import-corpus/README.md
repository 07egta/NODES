# GH / GHX import corpus (independent)
  
Baseline: `29305e2b9b9015ac1143966cab004438eed03623`. Refs #261 and #1048 (partial; do not close).
All six GHX files here are newly authored minimal synthetic archives,
licensed under the NODES root MIT OR Apache-2.0 license. They are not
Grasshopper-generated files, nor a claim of general GH_IO schema validity.
Known component GUIDs are taken from the existing public NODES inspector;
the d8c... GUIDs are original instance IDs or deliberately fictional
component/type/library identities. No proprietary SDK or script is included.

## Reviewed independent expectations

| Fixture | Structural / numeric oracle | Scope |
| --- | --- | --- |
| scalar-chain.ghx | 3 sliders (8,2,5); 8+5=13; 13-2=11; 11*5=55; point (13,11,55); 9 wires | Legacy and modern scalar nodes; CLI save/reload |
| indexed-fan-in.ghx | Source index 0=5 and 1=2 despite reversed XML; result [15,12] with +10 | Existing terminal Addition subset only |
| unknown-outputs.ghx | 3 outputs X/Y/Z, Y then X connected, Z unused, missing source, 3 resolved/1 unresolved, opaque payload | Inspection only; fictional component with familiar name must not map |
| missing-fields.ghx | Missing pivot and missing scalar default (independent refusal after restoring pivot) | No invented placement/default; existing and absent destinations protected |
| slider-settings.ghx | value 8, bounds -2.5/12.5, digits 3, interval 0, snap count 4 | Known-loss reproduction; not a compatibility success |
| foreign-port-type.ghx | Unknown type at Addition A, known component GUID, sources 8 and 2 | Known-loss reproduction; candidate status is not verified conversion |
| gripper_export.gh | 157922 bytes; Git blob 59f5c922469d7440b7be87f93765c562b6a72fd1 | Actual external binary archive, rejected even when renamed .ghx |

The binary is copied byte-for-byte from COMPAS FAB:
https://github.com/compas-dev/compas_fab/blob/25d522bc11a3d7ab06dee1dc6098b43e3b7049ad/src/compas_fab/data/tool_library/kinematic_gripper/gripper_export.gh
Root MIT license at that revision is included verbatim as
LICENSE-compas-fab.txt. Copyright (c) 2018-2026 Gramazio Kohler Research.
No plugin is loaded; no embedded Grasshopper graph is evaluated or extracted.
The binary is a format-boundary fixture, not a validated standard-node
binary importer fixture. Do not distribute without the accompanying license.

## Reproduction and evidence
```sh
python3 scripts/verify_gh_ghx_import_corpus.py
cargo test --locked --test gh_ghx_import_corpus
cargo test --locked --test gh_ghx_import_corpus -- --ignored --nocapture
```

The second command runs positive/negative contract tests; the third
explicitly reproduces known gaps against the pinned baseline. A passing
gap reproduction means the gap exists, not that interoperability passed.
If an owning codec patch corrects the gap, revisit those reproductions.
There is no local Rhino/Grasshopper execution or binary decoding evidence.
No native GHX export or full .gh import exists at this baseline.
Inspection retains original UTF-8 XML and endpoint identities, but it
does not guarantee native conversion, unsupported payload evaluation, or
lossless round-trip. Source-derived gaps are pending Rust execution on CI.

This corpus complements, without modifying:
#1045 and #1225 (native persistence), #1123 and #857 (endpoint and
modifier migration), #1234 (export golden), #1159 (native multi-port E2E),
#1453 (typed defaults/opaque cluster). No production files or existing CI
are changed. The exact-head workflow checks the original binary Git blob,
independent XML structure, formatting, check, strict Clippy and Rust tests.
