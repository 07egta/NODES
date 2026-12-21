# GH binary CLI boundary (not GHX compatibility)

Baseline main: `ce63f51c848f4d91eea199396165a292f2e11f2d`. Refs #261 and #1048 (partial; do not close).

## Provenance

- Unmodified [delaunay.gh](https://github.com/mcneel/rhino-developer-samples/blob/49b52d4590ea445cfc4d245986d8f736e64b029d/compute/js/SampleGHDelaunayMesh/delaunay.gh), 2,901 bytes. Upstream Git blob `03f02822068b5b15a3685d21e830d8795785f6ee`, pinned upstream commit `49b52d4590ea445cfc4d245986d8f736e64b029d`. The adjacent [script.js](https://github.com/mcneel/rhino-developer-samples/blob/49b52d4590ea445cfc4d245986d8f736e64b029d/compute/js/SampleGHDelaunayMesh/script.js) loads it as the Grasshopper definition. The [upstream license](https://github.com/mcneel/rhino-developer-samples/blob/49b52d4590ea445cfc4d245986d8f736e64b029d/License.md) permits copying and redistribution; retained unchanged in License.md.
- Do not execute the fixture in Grasshopper or Rhino as part of NODES tests. No external runtime, network at test execution, or new dependency.

## Contract and status

The public [GH_Archive SDK](https://developer.rhino3d.com/api/grasshopper/html/T_GH_IO_Serialization_GH_Archive.htm) distinguishes binary and XML deserialization. [IGH_DocumentObject](https://developer.rhino3d.com/api/grasshopper/html/Properties_T_Grasshopper_Kernel_IGH_DocumentObject.htm) distinguishes component type GUID from instance GUID. [ReadFromFile](https://developer.rhino3d.com/api/grasshopper/html/M_GH_IO_Serialization_GH_Archive_ReadFromFile.htm) documents that failure invalidates archive members. These are public API contracts, not a complete on-disk binary specification.

At the pinned main, [read_ghx](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/ghx.rs#L942-L970) accepts only .ghx and explicitly refuses .gh before reading. [The CLI](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/bin/nodes-cli.rs#L598-L634) exposes inspect-ghx, migration-ghx and convert-ghx; there is no GH binary decoder in this route. Consequently native GH object identifiers, connections, supported parameter values and ordered multiple ports are **not imported**, and unsupported objects cannot be enumerated or preserved in an inspection report. Do not claim lossless GH import or a partial success; the entire file is refused. Save as GHX in Grasshopper first; GHX conversion has its own limited coverage and is outside this change.

The independent CLI test launches the actual binary for each command, lowercase/uppercase GH suffix, absent/existing destination (12 process invocations). Expected: exit 1, structured JSON ok=false, command-specific error code, explicit binary refusal, no result, exact source bytes preserved, no new report/project/temp file, old destination preserved byte-for-byte. These are source-reviewed expectations, not executed results until CI completes.

```sh
git hash-object tests/fixtures/gh-binary-cli-boundary/delaunay.gh
git hash-object tests/fixtures/gh-binary-cli-boundary/License.md
cargo test --locked --test gh_binary_cli_boundary
```

Expected hashes: `03f02822068b5b15a3685d21e830d8795785f6ee` and `f508e32eaf1d0482335462036d3bcf3af55f1118`. CI checks the exact PR head and runs focused Rust checks.

## Coordination

#1571 and #1572 already cover actual binary refusal via library API with different licensed fixtures and separate GHX corpora. This change uses a different upstream binary and tests the user-visible CLI response, including migration reporting and absent output; no changes to their files or dependencies on their branches. #1123 covers GHX endpoints and #1159 native cross-boundary multi-port tests; neither is altered. No production GHX/GH codec, evaluator, CLI implementation, registry, saved format or dependency changes. Local cargo/rustfmt and direct git DNS were unavailable. Keep Draft; do not merge.
