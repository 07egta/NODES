# OPEN SOURCE EVOLUTION Ω08 — scientific computing, initial slice

Base: 220d0c30b52ae1900881662f07766599eca42dcd

## Implemented in this PR
Seven independently registered branch-list nodes: QR least squares, polynomial fit,
COO sparse matrix-vector multiplication, non-dominated candidate indices (all
objectives minimize), box-constrained least squares and its residual history, and
sampled trapezoidal integration. Existing row-major numeric-list ports and saved
identifiers remain unchanged. List ports use branch access; scalar settings use
first-item access. No new Cargo dependencies. The QR implementation is reused
from the existing SolidCraft sketch crate; full-column-rank systems only.

Bounds: dense input <= 256 rows and 32 columns, fit degree 1–8, COO <= 4096
entries and 4096 rows/columns, Pareto <= 512 candidates and 16 objectives,
box iterations <= 256. COO duplicate positions sum; Pareto ties are retained.
Box solver uses projected gradient with a Frobenius-norm-based step; convergence
is an absolute projected-gradient test of 1e-8, not a relative error estimate
or a global nonlinear optimizer. The history node returns completed samples,
not a live UI stream. Input magnitudes may cause numerical overflow/underflow;
ill-conditioned QR and unrepresentable results are rejected where detected.
Rank-deficient QR does not yet provide a pseudoinverse.

## Upstream library shortlist (no upstream code imported here)
- [faer](https://github.com/sarah-quinones/faer-rs): MIT per GitHub metadata;
  candidate for high-performance dense/sparse decompositions.
- [nalgebra](https://github.com/dimforge/nalgebra): Apache-2.0 per GitHub metadata;
  compare for existing geometry and small matrices.
- [argmin](https://github.com/argmin-rs/argmin): Apache-2.0 per GitHub metadata;
  candidate for optimization algorithms, termination and observers.
- [ndarray](https://github.com/rust-ndarray/ndarray): Apache-2.0 per GitHub metadata;
  candidate for array views and batched computations.

No performance, license compatibility beyond the metadata, or numerical parity
claim is made. Before adding crates, check exact versions, dependency licenses,
Rust 1.88 MSRV, Windows x64, build time, and pinned lockfile. Benchmark same inputs
for 16/32/64/256 dense matrices and 1k/10k sparse entries, measure time, peak memory,
residual, backward error, and rank behavior against independent reference fixtures.
Prefer a single dense backend; avoid overlapping dependencies. Compare CPU scalar,
SIMD and parallel crossover; GPU is experimental, and f32 must not silently
replace f64 numerical decisions.

## Remaining milestones
1. LU/QR factors, SVD, eigensystems, rank-deficient least squares, PCA, CSR/CSC.
2. Adaptive quadrature, numerical/automatic derivatives, Newton and L-BFGS.
3. Generic graph objectives, design variables, constraint evaluation, bounded
   nonlinear optimization, GA/PSO and multiobjective search (not just filtering).
4. Cancellable worker sessions, graph snapshots, candidate geometry preview,
   progress/residual curves, iteration/time budgets and reproducible seeds.
5. Benchmark and license audit before adding faer/argmin or alternate backends.
6. Structural optimization examples and independent numerical oracle fixtures.

## Verification status
Tests are supplied for numerical examples, singular/invalid input, active bounds,
cancellation and registry access. The authoring environment could not run Cargo
or rustfmt, so compilation, formatting, clippy and test success are **unverified**.
Use the existing Check / candidate validation workflow; do not bypass it.
