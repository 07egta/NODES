# Deterministic nesting quality follow-up (#272)

Stacked on #1322, not a second solver. The existing Region2 transformations,
conservative boxes, rotations, gap/margin postchecks and net area contract remain
unchanged. Adaptive, vertical and horizontal guillotine split policies are tried
in fixed order, only if the preceding best leaves unplaced parts. The highest
net material utilization wins; ties prefer more parts, then the earlier policy.
This is a bounded heuristic, not an optimality certificate. It still does not
interlock irregular outlines or pack parts inside holes.

`nest_with_stop` exposes cooperative cancellation (including caller-supplied
deadlines); cancellation returns Cancelled, not a partial or clock-dependent
layout. No new dependency, format or graph registration. The existing 512-part,
16-rotation and 20,000-segment limits apply to all passes combined as input limits;
the worst case performs three sequential passes rather than caching all rotated
geometry. Cancellation is checked between bounded units, not inside the geometry
kernel. Existing valid-simple-region precondition and numerical limitations apply.

Independent quality fixture: rectangles 2x5, 3x5 and 4x5 on an 8x8 sheet.
A separate integer guillotine model predicts 35/64 (54.6875%) for the old
adaptive pass and 45/64 (70.3125%) for horizontal split. The Rust test checks
actual output lines, independent shoelace areas, containment, nonoverlap, IDs
and repeatability. This expected improvement is not yet a measured Rust result.

The 120-part 9x9 / 99x99 / 1-gap fixture expects 100 placed, 20 unplaced and
8100/9801 utilization. It records elapsed microseconds and cancellation-poll
count; no hardware-independent elapsed-time gate or speed claim.

Run:
```sh
cargo test --locked --test nesting_quality_tests -- --nocapture --test-threads=1
cargo test --locked --test laser_nesting_tests
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
```

Local authoring runtime lacks Rust tools. Check the exact commit's CI. No
physical cutting/printing validation; #272 remains open for other scopes.
