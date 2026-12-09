# Ω07 Transform expansion — first batch

Base: b7cce51949ef229eb655bd004d87ee9880d739ac. Independent Rust implementation; no new dependencies or changes to existing IDs/ports.

- OrientFrames: source and target right-handed orthonormal frames using origin + X/Y direction vectors (Point values). Reject parallel axes.
- OrientDirectionAtPoints: map source anchor to target anchor and rotate source direction onto target direction; uses existing deterministic antiparallel rule.
- ProjectPlane and ProjectAlongPlane: orthogonal/directional projection; rejects zero vectors and nearly parallel direction.
- BoxMapAxisAligned: limited axis-aligned Box Mapping using two ordered corners per box; extrapolates instead of clamping. Not arbitrary oriented boxes or twisted boxes.

These use existing item matching, weight preflight and affine mapping: point, curve (including existing exact curve basis), mesh. Degenerate mesh triangles remain errors. Surface, B-rep, Solid and Cage are not supported by this path. No transform-value output: the current model has one output per node and vectors use Point. No claim of full GH parity.

Behavior reference: https://grasshopperdocs.com/addons/grasshopper-transform.html (GH1 component inventory; GH2 not exhaustively verified).
Existing functions checked in model.rs, gh_gaps.rs, gh_gaps2.rs, generative.rs and kernel_ops.rs. Related open work includes #213 (Vector), #221 (SubD), #197 (modeling examples). No unrelated PRs merged.

Tests added: source frame mapping and invalid frame; opposite directions and zero direction; arbitrary plane and oblique projection, parallel rejection; box extrapolation and zero extent; cancellation.
Local compilation/fmt/Clippy unavailable in this execution environment; CI verification pending. No performance claim, no native GPU benchmark.

Remaining: arbitrary oriented Box Mapping, Box Morph/Twisted Box, Surface Morph, curve flow, finite-axis stretch, spiral/surface arrays, transform values and composition, exact surface/B-rep/SubD support, GH2 inventory and independent versioned parity oracles. Do not merge until required checks pass.
