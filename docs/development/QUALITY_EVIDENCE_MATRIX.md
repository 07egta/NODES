# Quality evidence matrix — #276 / #210 / #409

Audit baseline: `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd`. No product code or optimization changes. All results below distinguish historical NODES measurements, testable independent expectations, and actual Rhino/Grasshopper measurements (none obtained in this audit).

## Existing benchmark and CI audit

| Evidence | Scope | State at audit |
|---|---|---|
| [Existing coverage_perf](../../examples/coverage_perf.rs), [protocol](PERFORMANCE_PROTOCOL.md), [historical JSON](performance.json) | Cold/warm graph evaluation, 50 slider edits, mesh/geometry, native project persistence | Historical headless Linux measurements; not current main, no target-machine equivalence |
| [#982](https://github.com/07egta/NODES/pull/982) | Paired product performance campaign | [Comparison job](https://github.com/07egta/NODES/actions/runs/47782900591) succeeded, [ordinary check](https://github.com/07egta/NODES/actions/runs/47782828011) failed; artifact values not inspected |
| [#983](https://github.com/07egta/NODES/pull/983) | Cross-domain release measurement | [Comparison job](https://github.com/07egta/NODES/actions/runs/47783449220) failed; [ordinary check](https://github.com/07egta/NODES/actions/runs/47783352518) failed |
| [#1015](https://github.com/07egta/NODES/pull/1015) | Windows desktop CPU and memory sessions, active/idle and canvas interactions | Check and session contract workflow succeeded at inspected head `3c77799f5fbda59faa229140be0eda80a69ac0fe`; not evidence of physical-device timing |

Do not duplicate those pending implementations or infer that a green harness contract is a measured product speed. Keep their existing workflows separate. Recheck exact head/base SHAs and artifact contents before using measurements. A failed compare job is not a zero-duration sample.

### Historical graph data (ms, rounded)

From `docs/development/performance.json`, source `b26d246341d359a6284a7b1036d1369a02e59a72`, Linux, 50 edits per size. Not measured at the audit SHA. Compiler version was missing. Cold/warm are individual measurements, not percentile distributions.

| Nodes | Cold | Warm | Edit p50 | Edit p95 |
|---:|---:|---:|---:|---:|
| 100 | 0.211 | 0.120 | 0.143 | 0.163 |
| 1,000 | 2.218 | 1.270 | 1.841 | 1.884 |
| 10,000 | 16.363 | 12.604 | 23.632 | 24.151 |

No startup, process memory, FPS, Rhino speed or current-main speedup can be inferred from these values.

### Reproduction and remaining coverage

Use a clean checkout, record `git rev-parse HEAD`, OS/build, CPU/GPU/driver, RAM, power plan, compiler, Cargo.lock SHA-256, and fixture hashes. Build release separately from measurement. Use the actual Windows application for desktop metrics. Do not combine hosted CI and physical workstation results. Preserve raw samples and exit status; report median/p95/p99 only when the underlying sampling supports them.

| Metric | Existing measurement path | Audit status |
|---|---|---|
| Startup, cold/warm process | #982 / #983 campaign; record process-to-ready marker definition separately | Current-main target hardware not measured |
| Idle/active CPU, working set/private commit | #1015 session collector | Physical Windows device not measured |
| Display FPS, active frame times | #983 viewport protocol / PresentMon | Actual display capture not obtained; CPU update time is not FPS |
| Graph evaluation + edits at 100/1k/10k | coverage_perf, #982/#983 | Historical Linux only here; current-main and paired Rhino run absent |
| Geometry, Data Tree, I/O | coverage_perf, geometry_numeric_benchmark, mesh_topology_benchmark, #982/#983 | Historical/pending; cold I/O and paired comparison not verified |
| Canvas pan/zoom and viewport operations | #1015 fixtures + #982/#983 GUI campaign | Physical desktop operation samples absent |
| Rhino/GH equivalent workloads | Same fixture, actual application/build, same units/tolerances and machine; separate raw captures | NOT_RUN |

Run the existing headless path from the audit checkout (PowerShell):

```powershell
$env:NODES_SOURCE_SHA = (git rev-parse HEAD).Trim()
cargo run --locked --release --example coverage_perf
cargo run --locked --release --example geometry_numeric_benchmark
cargo run --locked --release --example mesh_topology_benchmark
```

Use #982/#983 for independent process repeats and AB/BA paired comparisons when integrated; use #1015 for physical resource sessions. For future Rhino/GH runs record equivalent task/output, exact product versions, same hardware, units, tolerance, caching, solver mode and repeat count. An unsupported workload is NOT_COMPARABLE, not zero time.

## GH1 reference matrix

`tests/fixtures/gh_reference_matrix_v1.json`: 29 cases / 20 distinct NODES node kinds. Explicit numeric inputs and literal independently calculated expected values; absolute tolerance per case. Bounds is normalized to interval endpoints; Sort List checks only sorted numeric keys. GH native type, other outputs, branches, null handling, and multi-output behavior are outside this first matrix. The fixture is not a GH capture. Existing `tests/grasshopper_coverage.rs` remains untouched.

```powershell
$env:NODES_SOURCE_SHA = (git rev-parse HEAD).Trim()
cargo test --locked --example gh_reference_matrix
cargo run --locked --release --example gh_reference_matrix > gh-nodes-report.json
```

The JSON report records each actual numeric output, primary comparison and alternate public expectation. It exits nonzero on a primary mismatch and prints discrepancies. The primary for directional conflicts is a test of a documented community interpretation, not a claim of official GH equivalence. Any change after real capture must update the fixture with its provenance, not silently change expected values to match NODES.

### #409: Shift List and Cull Pattern

- The [Grasshopper Primer component index](https://modelab.gitbooks.io/grasshopper-primer/content/appendix/A-1/0_index-of-components.html) describes positive shifts toward the end.
- [McNeel forum user explanation](https://discourse.mcneel.com/t/how-can-i-place-points-on-a-grid-in-a-specific-location/115289/29) and [published concrete examples](https://www.grasshopper3d.com/forum/topics/troubles-in-sorting-list?commentId=2985220%3AComment%3A321933) describe positive shifts toward the start. Neither constitutes a versioned executable reference; the published directional descriptions require direct verification. The matrix retains both opposite candidate directions for six discriminating inputs.
- The primary convention in this fixture is positive offset starting at later input index (left rotation), matching the current source, with no-wrap dropping head items for positive offsets and tail items for negative offsets. The alternative represents the other published direction. Zero/full rotation, shifts beyond length and exact membership are tested separately.
- Cull Pattern uses the explicit Boolean mask interpretation (true retains, false removes), consistent with the [public teaching material](https://jmedinaib.github.io/Teaching_Materials_CD/03_grasshopper/6_data_operations/); complementary masks are fixed, not derived by re-running implementation.

Example on [2,7,11,19]: positive +1 wrap primary [7,11,19,2], alternate [19,2,7,11]; no-wrap primary [7,11,19], alternate [2,7,11]. This is not an observed Grasshopper result.

### Actual oracle capture checklist

Run the exact same fixture manually or via a real Grasshopper harness, not a NODES reimplementation. Record Rhino and GH exact builds, GH1 family, component GUID, graph/definition or raw output export plus hash, input access settings, paths, outputs and units. Explicitly identify normalized output selection and any transformation (e.g., interval endpoints). Retain signed offsets, mask and wrap settings. If a case is unsupported or outputs cannot be normalized, mark it NOT_COMPARABLE, with reason. Compare actual normalized outputs only; preserve order and cardinality.

- NODES independent expectation pass rate = primary matches / executed matrix cases (not all node kinds).
- Actual GH agreement = matching comparable GH captures / comparable GH captures, with attempted/captured/unsupported/failed counts and exact version. No GH captures here: denominator 0, rate null.
- Overall product compatibility coverage cannot be inferred from this matrix, registrations, or nominal node counts.
- This audit environment lacked a Rust toolchain, network clone and Rhino/GH, so no local compilation, new benchmark execution, or captured GH values are claimed. CI is required before accepting this PR; product targets and all three issue closures remain pending.

### Machine-readable comparison

Run `python scripts/gh_reference_report.py --nodes gh-nodes-report.json --output gh-agreement.json` without a GH capture to obtain an explicit null actual agreement rate. After recording actual GH results, add `--capture path/to/manifest.json`. The manifest schema is:

- schema_version: 1; family: GH1; fixture_sha256: SHA-256 of the checked-in matrix.
- rhino_build, grasshopper_build, capture_date, operator: exact nonempty provenance strings.
- cases: entries with matrix id and status CAPTURED, NOT_COMPARABLE or FAILED. For CAPTURED specify component_guid, output_selection, input_access, normalization, observed (normalized finite numeric array), evidence_file (relative path below manifest directory), evidence_sha256. For NOT_COMPARABLE/FAILED provide reason.
- Missing cases remain NOT_RUN. Preserve real raw exports, including full data tree and output metadata where applicable. The script validates hashes and compares numeric outputs, but cannot authenticate the operator's claim or verify normalization by itself.
- Report includes actual NODES / GH values, cardinality differences, per-element absolute differences and separate denominators. Nonzero exit for mismatches or failed attempts. No existing report is overwritten. Python 3.10+ is a developer-only tool, not an app dependency.

## Coverage snapshot audit (2026-12-07)

The three tracked inventory files at the audit main SHA were parsed independently.
The compiled registry artifact has source_revision=null; it is historical, not a
count of the current executable. The curated catalog baseline is
df77c542473a5c637f3353dec48e367dd67db027.

| Scope | Count | Mapping / status claims |
|---|---:|---|
| Tracked picker registrations | 298 | 299 total IDs including definition-only Cluster |
| Curated GH1 candidates | 101 | 42 distinct mapped IDs; 14 IMPLEMENTED, 24 PARTIAL, 4 APPROXIMATE, 36 MISSING, 23 BLOCKED |
| Curated GH2 candidates | 35 | 14 distinct mapped IDs; 8 IMPLEMENTED, 5 PARTIAL, 1 APPROXIMATE, 10 MISSING, 11 BLOCKED |
| Tracked official GH2 index (9.3.26329.6001) | 1419 | all UNKNOWN, zero mapped IDs; includes parameters |
| Current public GH2 site (9.3.26340.6001; export 2026-12-06) | 1424 | newer index, not incorporated into the tracked mapping |

Source for the latest index count: https://www.rhino3d.com/docs/grasshopper2/
(accessed 2026-12-07). The 5-entry difference is a net count difference only;
do not infer that precisely five components were added without an ID diff.
Neither 42/101 nor 14/35 is a GH compatibility percentage.

Reuse the compiled registry generator, then report independent denominators and
input digests. On a clean checkout, PowerShell:

```powershell
$sha = (git rev-parse HEAD).Trim()
cargo run --locked --release --example coverage_inventory -- --source-revision $sha > registry.json
python scripts/quality_coverage_summary.py --registry registry.json --expected-sha $sha --output coverage.json
python -m unittest discover -s scripts -p test_quality_coverage_summary.py -v
```

Use PowerShell 7+ or a UTF-8 redirect. The script accepts a historical registry
without --expected-sha, but never infers the runtime-verified count, unique
semantic implementation count, full GH1 inventory, or overall GH compatibility
rate. It rejects duplicate IDs, mixed families, invalid index counts and SHA
mismatches; dangling mappings are reported and cause a nonzero exit.
The four synthetic Python tests passed locally in the authoring environment;
this is not evidence of Rust or Rhino execution. The committed Python files
should be checked again in the target checkout.

### Data Tree / #1049 coordination

The baseline already has explicit sparse/empty branch and three-port matching
oracles in tests/data_tree_contracts.rs. Reuse these and the integrated E2E
test in #1159, rather than duplicating the algorithm. The McNeel tutorial
https://developer.rhino3d.com/guides/grasshopper/gh-algorithms-and-data-structures/data-structures/
describes repeated last items for longest matching, truncation for shortest,
and Cartesian product for cross reference. The GH1 developer note
https://www.grasshopper3d.com/page/new-data-matching-in-0-9 also distinguishes
legacy per-component flags from separate matching components and specifies
master-path selection; preserve full paths and access modes in real captures.
These are specification references, not versioned captured outputs.

### Numeric agreement denominator

The report now additionally emits a conservative agreement fraction across all
successfully captured GH cases, including NODES_FAILED in the denominator.
It is null when no GH cases have been captured. The existing comparable-only
fraction remains for diagnosis and must never hide a NODES execution failure.
