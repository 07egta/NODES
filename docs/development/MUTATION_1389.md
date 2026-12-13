# Mutation testing pilot — #1389

## Scope and safety

Pinned original main: `29305e2b9b9015ac1143966cab004438eed03623`.
Refs #1389, #1350, #1353. This is a seeded, finite mutation campaign, not
exhaustive AST mutation coverage. No changes to production Rust, Cargo
dependencies, normal Check workflow or persistence format. Other campaigns
(property, fuzz, differential and metamorphic tests) are separate; no new
geometry implementations. Existing tests are included as the old test set.

The project is Rust-first, MIT OR Apache-2.0. The development-only runner is
original Python 3 standard-library code, using already required Git and
Cargo; Python is already used for audit/fixture scripts, not shipped as
a NODES runtime. No third-party mutation crate or extra registry package is
installed. cargo-mutants is not adopted in this pilot (its version, transitive
licenses and toolchain compatibility would need a separate audit). The small
Python adapter orchestrates subprocesses and JSON reports; Rust owns all
product and witness behavior. CI uses the existing pinned Rust 1.100.0
toolchain/action revisions and Linux system packages. Manifest MSRV is 1.88;
MSRV and actual Windows mutation execution remain unverified.

## Reproduce

From the checked-out candidate, with Cargo/Rust and existing desktop build
libraries installed, choose a **new output directory outside the repo**.

```sh
python3 scripts/mutation_1389.py --self-test
cargo test --locked --test mutation_1389_contract
python3 scripts/mutation_1389.py --sha "$(git rev-parse HEAD)" \
  --out /tmp/nodes-mutation-1389-results --seconds 3300
# A narrower retry must use a fresh output directory.
python3 scripts/mutation_1389.py --sha "$(git rev-parse HEAD)" \
  --out /tmp/nodes-mutation-numeric --case numeric-sticky --seconds 1800
```

Windows PowerShell (same script, Python 3 and matching Rust required):

```powershell
python scripts/mutation_1389.py --self-test
$sha = git rev-parse HEAD
$out = Join-Path $env:TEMP ("nodes-mut-" + [guid]::NewGuid())
python scripts/mutation_1389.py --sha $sha --out $out --seconds 3300
```

The script checks the actual HEAD, creates a detached temporary Git worktree
and private target directory, runs the existing and added clean baselines
before any mutation, then replaces exactly one unique byte anchor at a time.
Original source bytes are restored even when a mutant fails. No mutations
are committed, pushed, applied to the caller's checkout or main. Each
mutated build uses locked dependencies and captures its executable paths.
Test binaries run singly with one test thread; no ignored tests. The
selected witness runs independently even if the old tests already kill
the mutant. The output includes the exact SHA, platform, compiler/Cargo
logs, commands' stages and durations, before/added results, and incremental
JSON checkpoints with all unrun cases explicit. Per-build/test and total
budgets prevent an open-ended campaign (cleanup has separate bounded time).
A stale source anchor is an invalid/inconclusive case rather than a silently
different mutant.

## Manifest (static audit, not measured outcomes)

| ID | Change | Added independent witness |
|---|---|---|
| numeric-sticky | Drop nonzero division remainder from rounding sticky bit | Exact rational mean of four binary64 values on both signs, just above an even tie |
| path-depth | 32-depth inclusive boundary becomes exclusive | Depth 0, 1, 32, 33 |
| path-index | Max signed 32-bit path index becomes exclusive | 2147483647 accepted, 2147483648 rejected |
| matching-budget | Exact remaining budget rejected | Ordered 2×3 Cartesian rows, budget 6/5, empty with budget 0 |
| boolean-cancel | Cancel after native Boolean reported as numerical failure | Third cancellation poll, no body, explicit Cancelled status |
| port-axis | Y projection routed to X | Distinct signed XYZ, Y wire, tagged roundtrip, repeated request and Y edit |
| save-name-limit | 1024 UTF-8 bytes rejected | Exact byte boundary, 1025 rejection, current and backup preserved |
| save-backup-bytes | Backup write replaced with empty bytes | Exact first-save bytes, successful reload, failed-save preservation |
| equivalent-depth-control | `path.len() > MAX_DEPTH` → `MAX_DEPTH < path.len()` | Pure usize comparison equivalence, no side effects |

Old suites are explicitly listed in the runner: sum rounding/aggregate,
Data Tree contracts/tests, strict and checked kernel Boolean, vector XYZ
and named/multi-output tests, and filtered existing manual/invalid/replacement
save tests. **This is a scoped before/after comparison on the same production
source and mutation set**, not a full-repository mutation score or comparison
of arbitrary different commits. Source anchors were each statically verified
against original main. Existing broad regression fixtures remain unchanged.

## Classification and reporting

- Baseline must pass both old and added tests for that case; otherwise no
  mutation result is counted. Zero selected tests are not a pass.
- Killed means a compiled mutant produced a real failing Rust test result.
  Survived means all selected tests passed. Added tests can only extend
  the old detection set; `newly_killed` records actual observed transitions.
- Compilation errors, missing test executables, timeouts, abnormal process
  exits, stale anchors, budget exhaustion and unrun cases are inconclusive;
  never label them killed or equivalent. Inspect the raw logs.
- Only the deliberate reversed-comparison control is classified equivalent
  by proof. A killed control contradicts the proof or harness assumptions
  and fails the campaign. Other survivors require manual semantic analysis:
  find a legal distinguishing input and add an oracle; document a proof
  for genuine equivalence; otherwise leave unresolved. Passing this
  finite test set does not prove equivalence.
- Compare paired non-equivalent cases only. Denominator excludes
  inconclusive and the equivalent control; no arbitrary percentage gate.
  Require a passing clean baseline, a detected seeded defect, no
  inconclusive case or contradiction for a complete pilot. Survivors
  are recorded even when the pilot executes successfully.

## Evidence at authoring

- The GitHub connector returned all eight unique original mutation
  anchors (plus the repeated anchor for the equivalent control) at the
  pinned main SHA; source-level inspection only.
- Executed an independent Python Fraction/binary64 oracle: both signed
  rounding witnesses round to the next representable magnitude; removing
  the tiny remainder leaves the even midpoint rounding to 1 in magnitude.
  Also checked UTF-8 byte lengths 1024/1025, the ordered Cartesian 2×3
  fixture, and the reversed comparison on 0..64. These are independent
  expected-value checks, not executed Rust tests or mutant kills.
- Local environment: no cargo/rustc/rustfmt on PATH; direct Git clone
  failed DNS. Native baseline, mutation outcomes, compilation, fmt/Clippy,
  CI and Windows results **not measured locally**.
- Exact candidate-head `Mutation pilot 1389` workflow is branch-scoped,
  read-only, and uploads report/log artifacts even on non-successful
  completion. Separate normal Check remains mandatory and untouched.
  CI job timeout 80 minutes, runner campaign budget 3300 seconds, 2 build
  jobs, no shared target cache; actual build cost and complete mutation
  throughput remain unknown. Do not enable this expensive pilot on every
  unrelated PR. The workflow can be manually dispatched once on the
  default branch if integrated in future.

Do not report a score before actual results. A queued/running CI is not a
successful baseline. Record the exact-head artifact and review surviving
non-equivalent mutants before claiming #1389 complete. Keep Draft; no
main merge or automatic issue closure.
