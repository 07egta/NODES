# NVIDIA KERNEL EVOLUTION Ω05 — B-rep snapshot architecture

Status: work in progress, no benchmark or CI result yet.

Scope: immutable typed snapshot IDs and adjacency index for portable B-rep v3; shell-level sharing and transactional replacement; expose a read-only kernel snapshot without changing native serialization or existing node IDs. Coordinate with #295 (topology editing), #299 (NGK) and #286 (solid acceptance). Keep existing Body/Value Arc sharing and avoid edits to their shared files. No new dependency or C++ runtime.

Reference revisions: NVIDIA usd-brep `9701dd0cf4b8f4fe379290b3032e9407deb220df`; solidcore `70832f00054e0e17f490cace7a5cb454e4a40015`. Both root licenses are Apache-2.0. Design reference only; no upstream code copied in this phase.
