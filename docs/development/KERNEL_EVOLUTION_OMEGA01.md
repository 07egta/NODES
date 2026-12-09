# KERNEL EVOLUTION Ω01 — Monstertruck selective port

Base: `b7cce51949ef229eb655bd004d87ee9880d739ac`. Upstream: [Monstertruck 467ac2f](https://github.com/virtualritz/monstertruck/tree/467ac2f50bdca4dd75c6f3d220909443d8853d04), derived from [truck](https://github.com/ricosjp/truck), Apache-2.0.

## Architecture decision

NODES already has SolidCraft + patched truck. Keep `src/kernel_bridge.rs` as the single application boundary, including its cancellation, error and tolerance policy. Do not add a parallel geometry representation or replace the existing SolidCraft kernel wholesale. Monstertruck 0.4.3 has renamed and reorganized crates (geometry, topology, modeling, solid, fillet, healing, meshing, step, gpu). Its workspace pulls wgpu 29 and other dependencies; importing the complete workspace would introduce avoidable dependency and compatibility risks.

## Implemented in this patch

Adapt the upstream BasisWindow idea to the vendored truck 0.5.0. Sparse offset + compact values, same knot multiplicity policy, same near-zero inverses, same recurrence order. Use it for B-spline curve and tensor-product surface position evaluation (including homogeneous NURBS) and maximum-point search. Dense basis APIs and derivative code are left unchanged; finite valid control points are required by the sparse evaluator (non-finite inactive points are not evaluated). Non-finite parameter/basis falls back to dense position evaluation. No serialized formats, API consumers, tolerance constants, dependencies or application UI changed.

For degrees p,q, position accumulation visits at most (p+1)(q+1) control points instead of the full net for valid ordinary geometry. Window storage is degree-proportional; knot search and endpoint multiplicity remain linear, so this is not a whole-operation O(p²) or measured speedup claim. Compare against dense oracle and analytic quarter-circle via six workspace integration tests. No performance measurement or Rust compilation was available in the editing environment. GitHub CI must validate before merge.

## Upstream extraction queue

| Area | Candidate | Acceptance gate |
| --- | --- | --- |
| B-spline / NURBS | geometry/nurbs/basis; derivative windows | endpoint, repeated knots, rational and finite-difference parity |
| T-spline | geometry/t_spline | patent/FTO review; independent patch continuity and conversion tests |
| B-rep / Boolean | topology; solid/transversal | manifoldness, face/edge history, volume, deterministic topology |
| Healing | healing/naked_edge_weld; split_closed_edges | preserve per-face trims and orientation; reject out-of-tolerance repair |
| Fillets | fillet | variable radius, corner and failure regressions |
| Meshing | meshing | trimmed seams, chord error, watertightness and memory limits |
| STEP | step | round trips with independent parser and original names/units |
| GPU | gpu | optional feature only; CPU reference and adapter limits; no mandatory wgpu migration |

Do not overwrite the local SolidCraft fixes recorded in vendor/README.md. Any next port must pin the source revision, retain notices and document algorithm/precision/dependency changes. T-spline support in the upstream repository is not evidence of freedom to operate.

## Parallel development and validation

Related open PRs #235 (sc-geom numeric guards), #220 (NODES tessellation), #218 (surface continuity), #217 (analytic curves), #216 (GH curve/surface), #224 (mesh Boolean), and #255 (mesh incidence) were checked by changed filenames. No overlap with these vendor files at inspection time. Other PRs were not merged here. Recheck base and all CI gates before merging. Run `cargo test -p solidcraft-kernel --test monstertruck_basis_window --locked` and repository fmt, strict Clippy and full workspace tests on Linux and Windows; benchmark paired dense and sparse paths before claiming measured acceleration.

## Integration verification (2026-11-30)

Applied this PR to `main` at `26af825db1a56be66b3b8743bd04ea445cc72b05`. The focused integration test `cargo test -p solidcraft-kernel --test monstertruck_basis_window` passed all six cases locally on Linux with Rust 1.100.0. The local workspace used recovered package sources for unavailable registry downloads. Removed the unused trait import and formatted the test. Windows CI and performance measurements are pending.
