# Spatial BVH and predicate increment (#1372 / #1373)

Base: `29305e2b9b9015ac1143966cab004438eed03623`. No main changes, new dependencies, codec or CAD tolerance changes.

## Ownership
- #990 already owns triangle SAH, inline traversal, exact candidate ordering, point nearest, refit/rebuild and its million-triangle benchmark. Read the actual bvh.rs diff: its ray slab helper is unchanged. This increment changes only that helper, not the tree layout or MeshIndex implementation. Integrate the small hunk when #990 lands.
- #986 owns vendored Boolean face-pair broad phase, #1190 owns sampled intersection cell BVH. Neither is modified.
- #619 changes squared-distance comparison; this increment leaves that function untouched. Current base contains that comparator.

## Numerical contract
The previous ray-box path treated nonzero subnormal directions with overflowing reciprocals as stationary and could reject a real candidate. Opposite extreme finite coordinates could overflow the subtraction. Enclose each subtraction and division by adjacent binary64 values. If padding/subtraction overflows, keep that axis unconstrained rather than claiming a miss. This broad phase can admit extra candidates: the existing hit callback is still authoritative. No claim of certified analytic ray/triangle intersection or exact mesh nearest.
For the orientation filters, only zero or bounded normal differences enter a cheap permanent/error-envelope evaluation. The 32-epsilon margin is conservative for up to six signed monomials, each with at most five roundings, followed by five additions. Uncertain cases use the existing outward interval and exact integer implementation. No f32 path. Existing public SignMethod values are unchanged; IntervalFilter also denotes the fast certified envelope. Strict finite AABB separation avoids four orientations in segment_contact; tangencies remain candidates.

## Reproduction (same machine, same Rust release)
```sh
cargo test -p solidcraft-geom --test spatial_query_perf
cargo test --test spatial_predicate_perf
cargo test --release -p solidcraft-geom --test spatial_query_perf spatial_query_large_benchmark -- --ignored --nocapture --test-threads=1
cargo test --release --test spatial_predicate_perf spatial_predicate_release_benchmark -- --ignored --nocapture --test-threads=1
```

For base/head comparison, copy the two new harness files unchanged to a detached worktree of each SHA and run the ignored benchmarks on the same host with identical compiler and settings. The new extreme-ray regression is expected to fail at baseline; do not treat baseline as fixed. Record OS/CPU/compiler, exact SHA, p50/p95 (batch times), candidate count and independent oracle agreement. Measure each native test executable separately with GNU time -v on Linux or equivalent peak working set measurement on Windows (do not report Cargo/compiler RSS as index memory). The two grid sizes are 100,352 and 1,002,528 triangles; repeat after deformation using rebuilt indices. The region queries are AABB candidates, not exact triangle intersections. Refit/point nearest measurement remains with #990; compare that PR in its own worktree. Predicate timings include oracle comparison and result consumption; fallback counts are exact-integer only, not a separate count for fast vs interval.
 
## Validation status
Native compiler and direct checkout networking unavailable in authoring environment. No native speed, RSS, build or CI success claims. Tests and benchmark are authored, not executed. Existing Check CI runs on PR, but sc-geom package tests should be explicitly run; see dedicated workflow if available. Keep Draft until candidate SHA passes and baseline/head performance is recorded. Both umbrella issues remain open.

## Independent arithmetic model
A separate Python model evaluated the new error-envelope formula against exact Fraction determinants for 20,000 generated binary64 inputs (both 2D and 3D, scales 2^-1000 through 2^980, duplicates and nextafter perturbations). 3,760 accepted signs, 16,240 deferred, zero incorrect accepted signs. This is not native Rust execution or a performance result. Generic nearest-AABB queries are also benchmarked against the brute scan; they are not certified nearest-triangle queries.
