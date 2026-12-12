# Native port state and cache follow-up (#1397, #1398, #1043)

This is a stacked follow-up to Draft #1130, pinned at
`09ab7845f2e906ab4c988c7095732936ad80432b`. Main at inspection: `29305e2b9b9015ac1143966cab004438eed03623`.
Do not merge or close the parent issues. #1117 owns the canonical graph;
#1119 owns grouped component math; #687 owns the runtime Null/Path type;
#1258/#1264/#1243 cover input/absence and tagged-adapter boundaries.
No changes to their branches, graph types, saved formats, UI, CLI, or kernels.

## Observations

Use the same immutable Plan and explicit root set as the evaluation. A
successful result can distinguish undeclared, not demanded, disabled,
error, empty Tree, explicit empty branches, and nonempty data (including
mixed empty branches). A cancelled run has no published results; root
membership is known but dependency membership is not asserted. The
snapshot does not expose retained but undemanded cached outputs.

Null is not representable in this baseline's Value enum; Slot::Null is
not a runtime value. Do not encode it as NaN, zero, a branchless Tree, or
an error. An invalid value currently becomes Error after existing checks,
not a distinct structured diagnostic. Whole-run errors are the existing
outer Result::Err. Full #1397 requires #687 integration, structured
invalid/error provenance if needed, and UI/CLI/API consumers.

GH1 references for distinction of path, list and null:
- https://developer.rhino3d.com/en/guides/rhinopython/grasshopper-datatrees-and-python/
- https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.data.gh-structure-1/
- https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.types.igh-goo/

These are references, not a Grasshopper runtime capture. GH1/GH2 parity
and version-specific matching remain unverified.

## Cache follow-up

When the existing exact equality policy preserves an endpoint revision,
reuse the old immutable Tree Arc as well. The cache key still advances
and transient errors never reuse revisions. This avoids retaining two
equal payloads solely because a sibling or node-local revision changed.
It does not remove the initial allocation during kernel execution, and
it does not alter the conservative geometry equality policy.

The integration test uses literal sparse trees and a deliberately invalid
NaN, exact call vectors, and Arc identity. It exercises A success/B
error, B recovery to explicit empty branch, B transition to empty Tree,
A-only change, narrow/wide retained demand, cancellation after kernel
execution, recovery, and prior snapshot stability. Duplicate root
requests are included. The source receives all six executable demanded
lanes in a single invocation. The expected cold/warm/edit counts are
assertions, not measured timings:

| Phase | Kernel calls | Computed ports | Cache hits |
|---|---:|---:|---:|
| Cold | 2 | 9 | 0 |
| Warm | 0 | 0 | 9 |
| One lane changes (each of three edits) | 2 | 7 | 2 |
| Narrow (cached A sink) | 0 | 0 | 2 |
| Wide (all previously cached) | 0 | 0 | 9 |

Widening a *cold* narrow demand can still re-invoke a grouped kernel for
previously uncached lanes. Caching speculative results requires a safe
group identity and complete per-lane binding validation; the existing
demand-only kernel contract intentionally discards unrequested results.
Do not claim cross-request shared intermediate lifetime or full #1398.
Actual Curve/Surface/Area/Volume/Dispatch group integration depends on
#1119/#1117; existing #1130 and #1165 cover 10k node fixtures. No new
real geometry throughput or RSS result is claimed.

## Reproduction

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --test port_observation_1397_1398
cargo test --all-targets --locked
```

Parent Check 47938348284 failed Linux rustfmt on one long line; Windows
was skipped. This stack applies the exact suggested formatting for that
line as well. Local Rust and git network access were unavailable; check
the new commit's own Actions runs before claiming any passes.
