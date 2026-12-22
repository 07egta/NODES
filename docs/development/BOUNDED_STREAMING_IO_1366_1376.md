# Bounded file I/O: #1366 / #1376 (partial)

Base main: 29305e2b9b9015ac1143966cab004438eed03623. This is an opt-in
library adapter. No normal GUI import, graph storage, file version, manual
backup, renderer, GPU compute, or automatic recovery contract is replaced.

## Contract

* Ordinary v1 .morph load: one bounded source read (at most the existing
  8 MiB cap), existing Project type and normalization/validation; same
  duplicate-member guard and future-schema fallback. Full validated
  graph only, no partial Project. The source buffer avoids a second read for
  duplicate-key validation; no extra copy of the JSON bytes is retained. Reader
  decode may be slower than slice decode; do not route existing load through it
  until parity and actual timings are confirmed.
* Ordinary v1 save: existing ProjectWriter and atomic_write_after_staging;
  identical pretty JSON and newline. Byte cap, cooperative progress and cancel
  through serialization and immediately before publication. This is the
  non-backup save contract, not the manual GUI save_with_backup path.
* Raw binary STL: 84-byte header, exact count/length, 50-byte records,
  bounded coordinate validation and full-file bounding box/facet count.
  No welding, repair, topology, exact geometry or manufacturing guarantees.
  The inspection cap is distinct from normal CAD import caps.
* Raw XYZ: shared ordinary XYZ line lexer; point count and bounds over
  complete input. UTF-8, comments, blank lines, CRLF, finite coordinates,
  exactly three columns. A single line including newline is bounded by the
  configured chunk; normal in-memory 128 MiB / 1M-point cap is unchanged.
* Both raw formats offer byte-preserving atomic copy after complete scan;
  malformed bytes, I/O error or cancel before publication keep the old
  destination. No partial Mesh/point-cloud is presented as a complete model.
  Retry restarts; persistent resume/checkpoint, fields, out-of-core welding,
  external sort and arbitrary graph evaluation are not implemented.

Default logical input chunk 64 KiB; configurable 50 B..1 MiB. XYZ uses two
payload buffers (2*chunk+1), STL uses one whole-record buffer <=chunk plus a
fixed header; project reader uses one source buffer up to the existing 8 MiB
v1 cap (reads in chunk-sized steps). Existing atomic writer adds
128 KiB; allocator overhead, decoded graph, serde scratch, OS file cache and
filesystem allocations are not included. Default explicit source cap 8 GiB;
v1 stays at 8 MiB. This is NOT a hard RSS guarantee. File size and mtime of
the open handle are checked; concurrent same-size/mtime in-place edits are
not a filesystem snapshot. Do not mutate an input during processing.

Progress is phase-specific byte count, not graph/geometry completeness.
A read buffer can be filled before its contents are validated. Staged
means flush/sync completed, not committed. Cancel callbacks must not panic
or block. OS reads/writes/flush/fsync and final rename are not interruptible;
after the commit boundary a successful replacement is not rolled back.
An injected write failure after 256 KiB checks that staged raw XYZ output
is discarded and retry succeeds. A growing-file fixture checks rejection
before publication. No physical disk-full or crash/restart test is claimed.

## Coordination

#911 merged: preserve the single successful decode and header fallback.
#1199 owns tagged/ordinary project baseline benchmarks; this separate fixture
measures the new opt-in routes and process high-water memory.
#940 owns normal binary STL/OBJ import/export and welded mesh allocation;
#1175 owns preview mesh chunks; #1147 owns GPU nearest/voxel preview.
#1146/#1475 own recovery and backup; do not replace their transaction.
#1448/#1118 own tagged/multi-port integration and may add decoder guards;
integrate the opt-in v1 reader with that contract before desktop activation.
#1209 owns baked-data bounds. Point-cloud PRs #804, #1310, #1316, #1508
touch other algorithms; only the XYZ lexical loop is extracted here.
No dependency on any unmerged PR. Adjacent shared-file hunks must still
be reconciled during integration.

## Exact-head verification and measurement

cargo test --locked --test streaming_large_io
cargo test --release --locked --test streaming_large_io -- --ignored --exact benchmark_large_io --nocapture

Fixtures: stock v1 projects and 1,000/10,000 connected authored nodes;
100k/2M raw STL facets (2M = 100,000,084 bytes, above normal 64 MiB/500k
import cap) and 100k/2M XYZ points (above normal 1M-point cap).
The benchmark alternates reference and candidate nine times, each in a fresh
test process; records p50 and nearest-rank p95, input byte count, initial and
operation-end process high-water memory (Linux VmHWM; Windows
PeakWorkingSet64 when available). HWM includes test harness and project-save
setup, not per-operation heap allocation. Geometry scan reference uses full
file bytes and independent raw reductions, NOT the normal welded importer.
The project baseline uses existing production load/save in the same build;
this is algorithm-paired, not separately compiled baseline-SHA vs candidate.
Fixture creation and equality checks are outside timed operations. No OS
cache eviction: fresh process / warm or uncontrolled filesystem cache, not
guaranteed cold I/O. No claim of faster performance before real results.

The focused workflow checks out the exact PR head on both Windows/Linux,
records compiler and SHA, runs the independent tests and release benchmark.
Normal Check covers the wider repository (merge candidate SHA). At authoring,
the environment cannot execute Rust/Cargo or clone GitHub; compilation,
rustfmt, Clippy, native test results and real RSS/time remain unverified.
Keep Draft and do not automatically close either issue.
