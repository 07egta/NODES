# OBJ token and text-buffer optimization

Draft only. Starting main: b6e148016e1a7a6c5827b76f21647addb8bc2685.

## Scope

- OBJ ASCII lexing uses the standard library's ASCII whitespace iterator; Unicode whitespace (including vertical tab), lossy UTF-8, BOM, comments, continuation and fo remain supported. The same f64 parser and coordinate checks remain in use; no approximate decimal conversion.
- Reuse one bounded face-corner vector. Resolve signed position indices with checked subtraction and slice lookup; preserve the old diagnostics and the rule that positive/negative positions must already exist when the face is read.
- Batch exact same OBJ text into a reusable 128 KiB-class byte buffer, then feed the existing atomic BufWriter. No replacement of the float formatting algorithm, file staging, mesh audit, offsets or newline convention.
- Current main imports position geometry only; vt/vn/g/o/usemtl records and texture/normal corner fields are ignored, not retained. No new attribute support is claimed. Export still emits position-only triangulated objects.
- No other codecs, common mesh model, welding, triangulation, limits or dependencies modified.

## Coordination

PR #940 owns shared Builder.finish and export mesh reference changes; #471 owns object-local welding; #1426 and #1713 own corner-index/material audits; #1735 owns the separate prepared-body export benchmark. This change deliberately leaves their algorithms untouched. The import and persistence files are shared: resolve textual overlaps against those PRs without discarding either contract.

## Static work comparison (not wall-clock measurements)

| Fixture | Triangles | Before: face-corner vectors allocated at least once per face | After: face-corner vectors allocated at least once total |
|---|---:|---:|---:|
| 224 x 224 cells | 100,352 | 100,352 | 1 |
| 447 x 447 cells | 399,618 | 399,618 | 1 |

Independent integer algebra model: 200,170 checks across 32/64-bit usize ranges, signed i64 extremes, valid/invalid offsets and a deterministic random sequence; zero mismatches between the old and checked index formulas. This is not a native Rust test.

For the deterministic grid export, a separate line-length model yields:

| Triangles | Bytes | Previous writeln calls to the BufWriter | Candidate chunk writes to the BufWriter |
|---:|---:|---:|---:|
| 100,352 | 2,905,442 | 150,979 | 23 |
| 399,618 | 12,446,018 | 600,324 | 95 |

These are formatting-layer operation counts, not disk syscalls or measured time. The exact bytes are checked by the native regression fixture.

Both fixtures stay inside existing limits (64 MiB, 250k positions, 500k triangles). The vector is reused for every face, with no capacity growth after the first triangle on these inputs. This is an allocation-site analysis, not an allocator trace. Polygon triangulation and welding still allocate as before. Batch output adds one bounded reusable buffer, and reduces writes from the formatting adapter into the file buffer to roughly one per 128 KiB plus a final write; the previous atomic writer was already buffered, so no claim of a proportional reduction in OS writes is made.

## Reproducible native performance comparison

On the same idle machine with the same compiler, lockfile, release profile and filesystem, run the identical new test source at the pinned baseline and candidate:

1. Check out the candidate and create a separate detached git worktree at the starting main SHA above.
2. Copy only tests/obj_codec_perf.rs from the candidate into the baseline worktree. Do not copy production code. Record git rev-parse HEAD and rustc --version in each worktree.
3. In both worktrees run:
       cargo test --release --locked --test obj_codec_perf -- --ignored --nocapture --test-threads=1
4. Compare the printed median parse_ms and export_ms for each size, candidate divided by baseline, and repeat alternating baseline/candidate order. Save raw arrays, CPU, RAM, OS, compiler and both SHAs. Run cargo test --locked --test obj_codec_perf for correctness on each. Use distinct target directories to prevent stale builds.

Five measured runs after one warmup per size. Parsing is in-memory; output timing includes public export validation, topology checks, staged file writing, flush and sync. Fixture creation and full oriented-corner / exact-byte verification occur outside timed regions. The benchmark checks actual native results rather than timings of a replacement implementation.

An isolated pull-request workflow, OBJ codec exact-head paired benchmark, is scoped only to this branch and benchmark paths. It builds two test executables from the exact pinned base and PR head, runs both correctness suites, then alternates baseline/candidate and candidate/baseline. Raw samples, compiler/CPU information, fixture hash and measured median speedups are retained as a workflow artifact. Its results must be checked; an uncompleted run is not evidence of improvement.

Local environment has no rustc/cargo/rustfmt; direct GitHub clone is blocked by DNS. Native benchmarks, Rust tests, formatting and Clippy are not locally executed. No fabricated timings or speedup claims. Keep as Draft until the exact-head CI and real paired performance measurements are available.
