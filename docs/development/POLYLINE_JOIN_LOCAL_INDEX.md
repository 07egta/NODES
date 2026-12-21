# Polyline Join local endpoint index

Base: `b6e148016e1a7a6c5827b76f21647addb8bc2685` (main at start).

## Scope and coordination

The existing CurveJoin node shares a general curve adapter with the polyline
operation. This patch dispatches valid cached polylines / degree-one NURBS
lists of at least 32 items to a private index; smooth/mixed/malformed inputs
and small lists stay on the unchanged general path. The polyline path accepts
up to the existing MAX_ITEMS (16,384) instead of 512. No shared search,
geometry kernel, graph, serialization, dependencies or workflow changes.

- Preserve pinned main's input-ordered greedy branch selection, restart
  behavior, four attachment priorities, endpoint snapping, closed-loop rule,
  preclosed-first output order and unjoined Arc identity. Not a new branch
  pairing policy and not a claim of Rhino/GH exact parity.
- #1290 owns mutually unique branch pairing and canonical orientation;
  #988/#993 own input validation/exact curve edits. These proposals overlap
  the public adapter contract, not the private index file. **Do not merge
  this unchanged beside them:** reconcile dispatch, validation, description
  and endpoint pairing if adopting their changed contract. No edits to those
  PRs. #423's unmatched exact geometry remains preserved.
- Grid buckets store live input indices in ordered sets. Remove consumed
  pieces from both endpoint cells. Probe the first eight unused indices
  directly; lazily allocate the grid only when needed. Use a conservative
  cell width and exact legacy distance predicate. A deque avoids copying
  the full chain on each prepend. Dense nonmatching buckets can still be
  quadratic; this is not a worst-case complexity guarantee.

## Native verification

```sh
cargo test --locked --lib gh_gaps2::polyline_join::tests
cargo test --release --locked --lib polyline_join_native_benchmark -- --ignored --nocapture
```

The opt-in native test compares identical outputs and wall time for three
10,000-input cases using the pinned legacy loop with only its count cap
removed. Main itself rejects 10,000 inputs. The regular tests include real
node dispatch at 10,000 inputs, the model list cap, cancellation, branch
selection, orientation, closure, negative cells, tolerance and numerical
edge cases, exact degree-one and general-curve fallback. No timing gate.

## Measured algorithm proxy (not NODES/Rust)

The execution host lacks rustc/cargo/rustfmt and cannot resolve GitHub for
a git clone. A standalone C++20 model of the two search loops, compiled
with g++ -O3, ran 1,000 random differential cases with identical outputs,
then three 10,000-input cases with identical full output sequences.
The proxy uses std::set/std::unordered_map and deque; native Rust timings
may differ. Its direct-prefix path repeats the successful direction test,
unlike the Rust implementation. Its reference also uses a deque, so it
does not measure the old full-chain prepend copy penalty.

| 10,000 segments | Legacy distance comparisons | Indexed comparisons | Legacy ms | Indexed ms |
|---|---:|---:|---:|---:|
| Disconnected | 199980000 | 319856 | 426.27 | 18.04 |
| Ordered alternating orientation | 14999 | 29998 | 0.21 | 1.06 |
| Shuffled alternating orientation | 50725843 | 448483 | 149.02 | 19.45 |

Single-run proxy numbers, not a native or Windows benchmark. Ordered
chains still incur bookkeeping overhead; the lazy index limits that
regression. Native format, build, Clippy, tests and timing remain unverified
until the exact PR SHA is checked. Draft only, no merge.
