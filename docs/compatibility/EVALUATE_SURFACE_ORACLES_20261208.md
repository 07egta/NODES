# Evaluate Surface: independent analytic oracle (2026-12-08)

Base main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

## Public GH1 contract
[Evaluate Surface](https://grasshopperdocs.com/components/grasshoppersurface/evaluateSurface.html) accepts Surface (S) and a UV Point and exposes P (Point), N (Vector), U (Vector), V (Vector), F (Plane). Rhino's native UV domain need not equal [0,1] unless reparameterized. This is a **reference** contract, not a claim of complete native GH interoperability.

## Current main behavior and limitations
- `EvaluateSurface`: S, u, v => one Point (P); domain [0,1] for all public evaluation.
- `SurfaceDirection`: separate S, u, v, axis => one Point-encoded XYZ (axis 0 normal, 1 raw normalized-coordinate partial U, 2 raw partial V). These are not native GH Vector ports, nor necessarily unit tangent directions.
- No F/Plane output, combined P/N/U/V/F node or native UV Point input on this baseline. Never present a fabricated F when tangents are singular.
- Existing `Surface::normal` uses an analytic pole exception on spheres; `Sample::normal` correctly rejects degenerate U cross V. Point and available direction outputs are tested independently because the existing graph represents them as separate nodes.
- Tests do **not** alter NURBS evaluation, frame construction, node registrations, serialization, graph routing, or error isolation. General trimmed B-rep face UV/normal orientation and GH runtime behavior remain out of scope.

## Oracle fixtures
`tests/evaluate_surface_oracles_dec08.rs` covers skew and reversed planes including corners, cylinder/torus periodic seams, sphere equator/poles (distinguishing analytic surface normal and degenerate differential normal), nonunit native NURBS knot intervals mapped to normalized UV, invalid parameters and collapsed bilinear normals, plus adapter cancellation. Position and derivatives are compared to direct geometric formulas, not to another evaluator result.

To verify locally:
```sh
cargo fmt --all -- --check
cargo test --locked --test evaluate_surface_oracles_dec08
cargo clippy --all-targets --locked -- -D warnings
```
The existing `Check` pull-request workflow is the authoritative CI gate. Record its **exact head SHA** and completed result before acceptance. This draft is a fixture-only handoff and **must not be merged to main** independently of related grouped-port efforts (#1119, #1240) and native UV work (#1020).
