# B-rep Boolean face broad phase (NODES-only change)

Refs #259, #407; initial base main f19b5ba7308be052fc06a8657c065667c6e0b027.
Updated against task-start main b6e148016e1a7a6c5827b76f21647addb8bc2685. No dependency on pending PRs.
The existing truck-shapeops loops store visits every face pair, clones the analytic surfaces and polygon
meshes, and calls intersection_curves. That function first calls truck-meshalgo's extract_interference;
its triangle broad phase already rejects strictly separated triangle AABBs. A box enclosing all positions
of a face encloses every triangle in that face, so strictly disjoint face boxes cannot yield a seed
that the existing search would have kept. This is **not** a certification of native surface intersections
missed by triangulation in the preexisting solver. Neither the tessellation nor the intersection,
projection, trim, face splitting, classification, history, shell folding, or topology is changed.
In particular, a shell-pair with no intersecting faces still goes through the existing classification;
containment, inward shells, and disconnected solids must not be returned as empty by broad-phase logic.

The index is local to each loops-store invocation. Finite input coordinates only, inclusive boundaries.
The query-side bounds are expanded by the existing Boolean tol with one outward representable step
for positive tol. The indexed side stays finite and unchanged. This retains exact touching and
near-contact candidates (even though the current triangle broad phase uses strict separation),
without changing the downstream tolerance or making contact a new interference result.
Invalid tolerance, missing, empty or nonfinite meshes and small inputs (<=64 pairs) use exhaustive calls. Use longest box axis, median split, leaf size 8;
keep original face order and per-row scratch so no quadratic candidate list is retained.
Dense cases may not prune anything. Mesh cloning and indexing can add cost; threshold is provisional.
No changes to dependencies or public APIs. The vendored Apache-2.0 source is retained.

## Validation

An independent JavaScript model of the same inclusive box selection (median tree, sorted rows) was run
against brute force. 300 fixed-seed randomized cases, 448,694 brute-force pair checks: candidate counts
and order hashes agreed. On synthetic boxes, the old all-pairs intersection-call count and retained
face candidates were:

| fixture | old calls | retained candidates |
|---|---:|---:|
| 10,000 x 10,000 sparse repeated grid | 100,000,000 | 10,000 |
| 1,000 x 1,000 separated grids | 1,000,000 | 0 |
| 500 x 500 coincident dense boxes | 250,000 | 250,000 |

These are model counts, not measured Rust speedups, not timings, and not counts from real CAD.
The Rust workspace regression uses the actual private source via a path module, includes exact ordered
brute-force comparisons, touching, extremes, fallback, repeated grids and an exhaustive comparison
of real triangle-interference lines on tessellated cubes. The separate ignored benchmark uses the same
full-operation fixture on main and the PR, with independent expected planar-hole volume.
No Rust toolchain or checkout network was available in this session. Rust compile, fmt, Clippy, tests,
CI and actual wall-clock measurements are pending. Do not merge before validation.

Run at the same machine, compiler/profile and clean checkout:
- cargo test -p solidcraft-kernel --test boolean_face_pair_broad_phase
- cargo test -p solidcraft-kernel --release --test boolean_face_pair_broad_phase measure_candidate_selection -- --ignored --nocapture
- cargo test -p solidcraft-kernel --release --test boolean_face_pair_bench -- --ignored --nocapture
- cargo fmt --all -- --check
- cargo clippy -p solidcraft-kernel --all-targets -- -D warnings
- cargo test -p solidcraft-kernel

For the full-operation before/after benchmark, copy only boolean_face_pair_bench.rs to the baseline
checkout, run the identical command several times (warm up and report median and range), compare
volumes and face counts as well as elapsed time, and record the two tested SHAs and CPU. Candidate
selection timings measure the broad phase including tree construction; the brute AABB timing is
not the old intersection kernel runtime. Preserve the baseline fixture failure if an operation fails.

## 2026-12-08 follow-up

- Historical Check 47782397148 / Linux job 146504279662 stopped at rustfmt; Windows was skipped.
  Applied all 14 reported formatting hunks; new changes still need CI verification.
- Added ordered boundary-gap, reversed operands, shell-level early-out, invalid tolerance,
  ULP and extreme finite-coordinate regression cases. Zero-padding tests preserve the original exact oracle.
- Existing main loops_store/mod.rs blob 3d3ef3753caa36ed53f58462e0e3a29e9c54f7ad is identical
  to the initial base; other four PR paths were absent from task-start main.
- No actual Rust timing or full Boolean execution is available locally. The candidate-count
  estimates above are for the zero-padding model, not end-to-end runtime.


## Exact-head qualification follow-up

The dedicated path-filtered Boolean qualification workflow tests the actual PR head, checks the
kernel test explicitly (the root default-member job is insufficient), and executes the identical
release-mode full-operation fixture on event base and head. It checks both checkout SHAs and records
CPU/compiler, three samples per revision with alternating run order, actual and expected volume,
face count, median/range and ratios. The event base can advance beyond task-start main, so use the
recorded SHA pair; a failed baseline or incomplete run is not a performance result. Candidate grid,
real-mesh interference comparison, and selection benchmark now also exercise positive tolerance
0.05; the exact reference fixture remains valid for those deliberately separated grid spacings.
The original zero-tolerance randomized reference stays unchanged. No product-code changes in this
qualification-only follow-up.
