# Property-based quality gate (#1386)

## Scope and dependency decision

Base main: 29305e2b9b9015ac1143966cab004438eed03623. Existing tests cover exact regression oracles, including
vector angles, curve knots, surface area, translated mesh mass, Data Tree contracts
and named ports. Open PR #865 owns GH1 conformance matching/transform benchmarks;
this target adds seeded cross-domain checks and sparse persistence rather than
replacing that suite. Related issues #210, #259, #1043, #1045, #1353, #1373
remain independently scoped. No production implementation, serialized IDs,
Cargo.toml, Cargo.lock or ordinary Check gate is changed.

proptest was considered as a development-only dependency. It is not present in
the base lockfile; introducing it would require a fresh exact-version,
transitive-license/notice, lockfile, MSRV and CI audit. To keep this PR independent
of concurrent dependency work, use a small original std-only generator and
coordinate shrinker. It is not a full proptest replacement: there is no general
strategy algebra or structural shrinker. No new external license or product
runtime dependency is introduced.

## Test contract

* Seven properties, default 512 generated inputs each (3,584 total), plus seven
  authored regression cases; the exact-head workflow requests 2,048 per property
  (14,336 per OS), not an achieved count until the run succeeds. Independent
  bounded per-case SplitMix64 seed; integer fields in [-1024,1024]. Default seed
  1386; every case is individually reproducible via its seed or raw fields.
* Math: dot/cross exact i64 oracle within the representable binary64 range,
  vector norm and atan2 reference; zero direction must error. Angle tolerance
  is absolute 2e-11 rad; near-parallel integer determinants near 1e9 use a
  relative 2e-11 bound to detect tiny nonzero angles (not an ULP guarantee).
* Curve: independent polynomial Bernstein position, reverse and knot insertion;
  analytic line length 3s (legs s:2s:2s), including coincident controls,
  endpoint sampling, invalid parameter rejection. Positive dyadic scale 2^-8
  through 2^8; no rational-weight/extreme-knot coverage claimed.
* Surface: positive rectangle widths 2^-8..2^8 within PlaneSurface bounds,
  bilinear positions, derivatives' normal, UV transpose and analytic area;
  zero width, collinear axes and invalid UV are refused.
* Mesh: outward tetrahedra with exact dyadic edge differences at translations
  up to 2^26; analytic area and signed volume, reversal, open boundary and
  out-of-range indices. These are not self-intersection, nesting or arbitrary
  B-rep tests.
* Tree: bounded mixed-depth sparse branches, empty branches, independent
  ordered merge/flatten and ordinal branch matching, unflatten/reverse, bake and tagged
  persistence. GH1 ordinal-matching conformance belongs to #865.
* Types: finite number bits (including -0, subnormal and maximum finite scalar), invalid nonfinite values,
  point-vs-scalar refusal, invalid graph connection must not overwrite a valid
  connection, project encode/decode bit preservation.
* Ports: X/Y/Z independent named requests, duplicates/reorder, edit, save/reopen,
  reused evaluator versus fresh independent scalar expectations.

Numerics: comparisons require finite actual/expected; use 2e-11 times the
explicit characteristic scale (no blanket unit-sized absolute floor).
Geometry inputs stay inside the stated finite domain. Dyadic sizes and translated
vertices avoid intentional loss of coordinate representability. Signed-zero bit
identity is tested at scalar persistence/type boundaries, not imposed on every
geometry operation. Nonfinite values are explicit rejected-input fixtures, not
silently filtered. Degenerate curves are tested only for valid point evaluation;
undefined tangent/normal/volume is not required to exist.

## Reproduce and preserve

    cargo test --locked --test property_1386 -- --nocapture --test-threads=1

For a longer run in PowerShell:

    $env:NODES_PROPERTY_CASES = '2048'
    $env:NODES_PROPERTY_SEED = '1386'
    cargo test --locked --test property_1386 -- --nocapture --test-threads=1

POSIX equivalent:

    NODES_PROPERTY_CASES=2048 NODES_PROPERTY_SEED=1386 cargo test --locked --test property_1386 -- --nocapture --test-threads=1

For a specific generated failure seed, set NODES_PROPERTY_CASES=1 and
NODES_PROPERTY_SEED to the reported seed and filter to the matching generated
test. For exact original or reduced coordinates, set NODES_PROPERTY_REPLAY_FILE
to the downloaded .failures.txt file; replay runs before generated cases.
Each non-comment line is suite, seed, then exactly 16 signed decimal fields.
Copy a confirmed failing/repaired case into tests/fixtures/property_1386_cases.txt
for permanent regression coverage; its seed is provenance, coordinates are
authoritative. Authored fixture rows in this PR are not newly discovered failures.

On a failure the bounded coordinate shrinker accepts only the same error
signature, tries zero then halving, and appends both original and reduced
inputs to target/property-1386/<suite>.failures.txt. This is a local reduction,
not guaranteed globally minimal. Catch Rust unwinding panics; process aborts,
OOMs and hangs cannot be shrunk by this harness (coverage-guided fuzz work
belongs to #1385). Per-suite reports contain actual completed case counts;
an absent or incomplete report is not a pass. Reports reset at the start of each suite. Exact-head Windows/Linux CI uploads logs even
when the test command fails, retained for 30 days. A compile failure may have no
artifact. The normal Check workflow also runs this integration target at its
default budget.

## Verification

At authoring, GitHub source was inspected at the base SHA; this chat runtime
has no rustc/cargo and GitHub git transport is unavailable. Rust compilation,
format, Clippy, generated execution, runtime and exact-head CI conclusions
must be verified from Actions; do not interpret configured counts as passes.
No newly reproduced production defect or fix is claimed before execution.

The elevated workflow is restricted to changes in this test/fixture/workflow
or manual dispatch, to avoid a second desktop dependency build for every PR;
ordinary Check continues to run the default budget across all targets.
