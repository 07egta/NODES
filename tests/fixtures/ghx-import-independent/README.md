# GH/GHX independent import fixtures

SPDX-License-Identifier: MIT OR Apache-2.0

Baseline: `29305e2b9b9015ac1143966cab004438eed03623`. All six XML archives are self-authored for this repository, under its dual MIT/Apache-2.0 license (see root LICENSE-MIT and LICENSE-APACHE); no third-party archive, proprietary component payload, Rhino SDK, or generated NODES export is redistributed. Standard component and parameter-type GUIDs are factual format identifiers taken from the baseline's src/ghx.rs and examples/interop. All b019... instance IDs and vendor data are invented. The fictional vendor type deliberately collides with the display name Addition but has a different GUID. These are small, GHX-shaped synthetic archives, NOT captures or Rhino/Grasshopper runtime-certified files.

| Fixture | Independent oracle / expected boundary |
|---|---|
| mixed-forward-graph.ghx | Six objects; physical XML object/port order is not index order; forward refs; legacy Point/Subtract/Multiply plus modern Addition and two sliders. 9 - 2 = 7, 7 * 2 = 14, 9 + 14 = 23, Point(7,14,23). Nine resolved wires; scalar output index 0 versus standalone slider's absent index. |
| unknown-ordered-outputs.ghx | Three objects, five resolved wires, one unknown object/library. Port X on Point receives Y, slider, X in source-index order (XML order reversed); Y output is reused; unused vendor Z retains its GUID. Strict conversion must refuse. |
| unknown-dangling-output.ghx | Same graph with absent GUID replacing the Point Z source; 4 resolved / 1 unresolved; preserve both unknown and unresolved diagnostics; no partial native project. |
| missing-scalar-default.ghx | Connected X omits SourceCount (index suffices), Y has explicit persistent scalar 3, Z is unconnected with no persistent data. Inspect succeeds; conversion refuses missing default. |
| slider-range-a.ghx / slider-range-b.ghx | Same slider GUID/name/value 5 but different min/max/digits (-4,19,2 vs 0,100,4). Current conversion collapses both to identical native Project; this is a separately named reproducer of metadata loss, NOT a compatibility pass. |

GH binary: baseline read_ghx rejects all non-.ghx extensions before parsing. The Rust test creates deliberately invalid binary bytes and a valid synthetic GHX payload under .gh names to exercise extension refusal and destination preservation. It does not claim a real binary GH fixture or decoder. No native GHX writer exists at the inspected baseline, so native .morph save/load is only a scalar conversion check, not GHX export or a GH round trip.

Run `cargo test --locked --test ghx_import_independent` (including current-gap reproducer). Main CI Check also runs all targets. The exact-head fixture workflow checks out the PR head explicitly. Positive conversion, structural inspection, strict refusal, and known loss are distinct outcomes. Rhino/Grasshopper execution and genuine licensed binary GH samples remain unverified.

Coordination: #1045 is untouched. #857 owns missing-output/identity-modifier decoder changes; #1123 owns reviewed archive endpoints; #1234 owns export golden and licensed sample; #1100 owns migration report; #1453 owns typed defaults and opaque Cluster. This branch adds import-only mixed arithmetic, ordered unknown-name collision, missing-default and destination-preservation fixtures; no shared codec, model, registry, native persistence, or evaluator edits. Do not close #1045/#1048/#261.
