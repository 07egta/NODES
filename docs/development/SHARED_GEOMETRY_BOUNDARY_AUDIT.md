# Shared geometry boundary audit

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`. Refs #259 (partial; do not close). The common bridge and plane constructor only. No NURBS, Boolean or fillet solver, public data type, persistence, dependency or CI workflow changes.

## Existing tolerance contract

| Quantity | Existing contract |
|---|---|
| Kernel geometry | mm, `solidcraft_geom::EPS = 1e-9` (coincidence / minimum length for normalization), `LINEAR_TOL = 1e-6` mm |
| NODES exact-model bridge | `tol::ABS = 1e-6` mm, `ANGLE = 1e-9` rad, `PLANAR = STITCH = 1e-4` mm, `CLOSE = 1e-3` mm |
| Legacy polyline | drop edges of length <= ABS; reject coordinates outside ±MAX_COORDINATE = 1e6 mm, including invalid vertices that would otherwise disappear |
| Plane constructor | retain original absolute length guards; reject axes with dimensionless sine <= 1e-9 even if raw y is enlarged. This is not the ray intersection threshold (1e-12 plus its existing fused cancellation exception). |
| Planar fit | existing max(PLANAR, local radius * 1e-7) residual and local degeneracy test; reject nonfinite inputs/hints |
| Preview mesh | chord = clamp(size * 1e-3, 0.005, 0.25) mm, weld = max(size * 1e-8, ABS); neither is exact-model coincidence |
| Common weld helper | finite nonnegative eps, inclusive distance <= eps. Invalid eps preserves every point and its identity index, rather than silently merging. |

No tolerance value or document/units policy has been changed. The additional plane axis test intentionally makes a formerly scale-dependent degeneracy decision consistent with unit-length axes. It does not relax the existing absolute transverse-length threshold.

## Static reproduction and independent fixture

- Legacy polyline with a valid segment then NaN vertices: NaN distance comparison is false, so malformed vertices vanish before the final piece validation. Validate raw vertices before removing short edges (including sampled fallback, not the exact NURBS decomposition).
- Tiny weld: two points separated by 3 * 2^-660, with eps = 2^-660; squaring the difference underflows and previously reported distance zero. Use existing stable Vec3 distance.
- Huge grid indices: ±1e20 with eps = ABS saturate the integer cell; adding a neighbour offset can panic in debug builds or wrap in release. Checked neighbours preserve the same cell and still require actual distance.
- Duplicate/zero-length points: preserve the existing short-edge rejection and duplicate merging; do not globally collapse points at EPS or use display tolerances for exact modeling.
- Plane axes (1,0,0) and (1,1e-10,0): old rejection becomes acceptance when y is multiplied by 1e12. Check the sine of the angle in scaled coordinates while retaining the original absolute cutoff.
- A finite planar point set with a NaN hint could ignore the hint and return a plane. Explicitly reject nonfinite points/hints.
- Positive controls include a far-origin planar square, nondegenerate scaled axes, and the existing coordinate boundary.

`tests/shared_geometry_boundary_regressions.rs` is a root integration test covered by the existing Check workflow (Linux/Windows). Focused commands:
```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test shared_geometry_boundary_regressions
cargo test --all-targets --locked
```

Limits: saturated cells still share buckets (possible worst-case quadratic lookup); no spatial-index redesign in this patch. This does not establish general extreme-coordinate support in individual solvers or document-relative tolerances. PR #938 owns the document policy; #1177 and #1094 own plane UI/coordinate contracts, #841 owns intersection nodes. No unmerged PR dependency. Local Rust execution and fmt/Clippy are unavailable in the chat environment; exact-head CI must confirm the Rust fixture and full suite.
