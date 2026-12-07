# #1053: shared 2D constraint solver and diagnostics

Audited main: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`. The existing dependency-free-from-GUI Rust
geometry/constraint crate is `solidcraft-sketch` (`crates/sc-sketch`), already
used by ExactSketch and the text-backed sketch inspector. It supports points,
lines, circles, arcs, horizontal/vertical, parallel/perpendicular, coincident,
concentric, tangent, equal length/radius, distance, radius and angular
dimensions. Its existing constructive seed, component decomposition,
Levenberg–Marquardt, rank analysis and continuation are retained; no second
solver, work-plane implementation, command registry, or 3D editing path.

## API
- Construct geometry and constraints through Sketch model methods.
- Direct CAD can use `SketchSession::from_sketch(sketch)`; node text uses
  `SketchSession::from_text(text)`. Both use `solve` and transactional
  `edit_dimensions`. The latter uses length units (mm in NODES) and radians.
  `into_sketch` hands the retained model to its owner. It is not an untrusted
  typed-model deserializer. The caller owns document-level history and storage.
- `SolveAttempt::state()` distinguishes fully/under constrained,
  incompatible literal dimensions, orientation rejection, oversized and
  unresolved attempts. `dof()` is available only for committed full solves.
  `report.redundant` names detected redundant constraints; a redundant but
  satisfied constraint is not a contradiction. This rank check is bounded
  (400 variables per connected component in the existing solver).
- `report.max_residual`, iterations, failing/folded IDs, and per-entity
  determined flags come from the existing full solve. Residuals are solver
  equation residuals (not a uniform Euclidean distance across all constraint
  types). `diagnostic(id)` measures the retained state; failure reports
  describe the attempted state.
- `solidcraft_sketch::conflicting_dimensions` supplies conservative evidence
  for different literal driving targets of the same length/radius/diameter
  or point-distance measurement (including absolute X/Y). It skips reference,
  parameter-driven and periodic-angle dimensions. One min/max pair per
  measurement; no quadratic pair enumeration. Failure to converge without
  such evidence is unresolved, not proof of infeasibility.

## Reproduction
```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test sketch_1053
cargo test --all-targets --locked
cargo run --release --locked --example sketch_1053_benchmark
cargo run --release --locked --example constraint_benchmark
```

The three fixtures test an anchored rectangle, concentric hole plate and
semicircular-ended mechanical slot against independent coordinate/radius
expectations. Additional tests cover angle, equal-length, redundancy,
contradiction, reference dimensions, failed-edit rollback, rejected invalid
dimension batches, feasible bounded cursor motion, invalid/fixed cursor
requests and existing normal project encode/decode + history. Conflict
messages include both certified dimension source lines, even if the numerical
report lists only one. The benchmark emits per-fixture
mean parse/solve times, maximum residual and iterations; it does not claim
an unmeasured speedup. A separate CSV section measures 100 bounded cursor
frames, accepted frames, mean/worst frame time and independently measured
distance error. The text-backed visual inspector uses the same SketchSession
and displays full/under constraint, residual and detected redundancy. Failed
visual edits retain the previous script; the UI regression covers conflict
source lines and rollback. No work-plane or snapping changes.

## Scope and gaps
No new on-disk schema or dependencies; existing node source is persisted by
the normal project codec. Standalone direct-CAD document storage, its
command integration, real Windows interaction, interactive point dragging
in that UI and comprehensive contradiction certificates remain outside this
change. Numerical rank is local, not a global uniqueness
proof. Tangency follows the existing solver semantics; this does not add
finite-segment contact classification.

Local Rust toolchain and repository checkout were unavailable in the authoring
environment, so no local compile, fmt, Clippy, execution, or timing is claimed.
Use the PR's exact-SHA CI for verification. Keep #1053 open until the full
acceptance criteria (including direct CAD integration) are verified.
