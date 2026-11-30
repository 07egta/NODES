# NVIDIA KERNEL EVOLUTION Ω09 — Advanced CAD Inspector

Base: 220d0c30b52ae1900881662f07766599eca42dcd. Read-only Rust/egui panel in the existing data viewer.
No new crates, Python GUI, graph schema or persistence changes.

## Upstream inspection
- NVIDIA usd-brep: [inspection.py](https://github.com/NVIDIA-Omniverse/usd-brep/blob/main/tools/smlib_gui/inspection.py) (blob 20e41e8c32c9cdbd7e0a1f46f65240f47e1af060), [topology_stats.py](https://github.com/NVIDIA-Omniverse/usd-brep/blob/main/tools/smlib_gui/topology_stats.py) (blob b302dc9341a39281ff5b98a2bc181bcd20fc2794), Apache-2.0 SPDX. Design: separate topology and mesh counts, make missing displays explicit.
- solidcore [diagnostics report](https://github.com/tangency-labs/solidcore/blob/main/crates/diagnostics/src/report.rs) (blob 6aacbf629786f809df9a9734eb55e73fa5d48116); root Apache-2.0 license inspected. Design: per-face refusal/missing status and structured report.
- Independent implementation using NODES' existing checked native adapter and tessellation metadata; no upstream source copied or new dependency.

## Implemented
- Explicit worker-backed B-rep inspection with one worker across viewers and weak Arc identity checks. No re-tessellation per frame.
- Shell-local topology, face and edge selection, edge orientation and boundary-loop records, paged vertices, knot and control point details, analytic parameter ranges, intersection curve metadata.
- Simple summary, expanded developer section, incidence warnings (not a geometric validity certificate), reference missing-face indices, boundary tolerance where declared, chord policy, wall-clock time and JSON summary to clipboard.
- Face budget 512 and edge-use budget 16384; existing portable adapter validates structural geometry. Reference tessellation only for <=256 faces and <=100000 preview triangles. This gate does not strictly bound reference tessellation runtime.

## Gaps and verification
- No actual viewport highlight or pick mapping yet. Shell-local IDs are distinct from global mesh face IDs. No measured per-edge/face tolerances, true UV trims, curvature overlay, original failed operation provenance or before/after comparison, nor true CPU time.
- Unsupported or invalid native adapter geometry is explicitly reported, not silently approximated.
- Related PRs #284, #252, #250, #248, #240, #218 should be assessed independently; do not merge unchecked.
- Local rustc, cargo and network unavailable; connector code inspection only. Tests added but not run. Draft requires formatting, compilation, clippy, tests, and GUI verification before merge.
