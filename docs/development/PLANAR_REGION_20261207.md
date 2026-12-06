# Planar region foundation — 2026-12-07

Base main: 3fcf10c7d256823d7da57dfde5fd212e77a98422. Related #272 (manufacturing, partial scope only). Existing PR #283 added point Delaunay, #193 exact planar predicates, #117 translated polygon area. Open #705 (G-code contours), #860 (NURBS trim mass), #826/#827 (native trim topology), #566 (curve orientation) are outside this work. Checked 181 open PR titles and selected relevant file diffs; #777/#778 also edit shared manifests. No claim of exclusive file lock.

Scope: new 2D region library and Rust example; minimal public module export and manifest/lock entry for existing locked clipper2-rust 1.3.0 (BSL-1.0, already present through manifold-rust), reuse existing spade 2.15.1. No modifications to 3D Booleans, offsets, NURBS or existing import triangulation. No new node IDs or graph/persistence changes.

Plan: explicit local integer grid, bounded coordinate range, caller-selected fill rules, hole-aware regularized Boolean results; exact integer containment/area/topology checks, constrained triangulation with area and boundary audits; arbitrary plane projection with explicit distance tolerance. Document quantization and distinguish valid region from laser-cut-safe boundary.

Validation pending. The connector can edit GitHub but local shell has no Rust toolchain and cannot resolve GitHub; do not claim compilation or industrial certification without checks on the target commit.
