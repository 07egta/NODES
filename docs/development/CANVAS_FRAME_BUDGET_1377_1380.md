# Canvas and interactive preview budget (#1377, #1380)

Initial base: `29305e2b9b9015ac1143966cab004438eed03623`.
Partial independent increment; no issue auto-close and no merge.

## Coordination
- #1194 owns cached card layout/overview; #1200 owns wire samples/control bounds.
  Both were open and unmerged at review. Do not duplicate their caches.
- #1196 owns latest-only asynchronous scene preparation; #1192 owns
  sample-exact projection LOD; #1175 owns mesh sampling/chunks.
- #1510/#1444 edit canvas folding/wire menus; #1507/#1419 edit viewport input.
  #1519 also touches preview sampling. Shared files require integration review.
  In particular, the source-index loop must retain #1200's control bounds and
  #1192's sample-exact LOD when integrated.

## Implemented independent increment
- Count every edge from an existing source (including hidden, offscreen and
  unrecognized target ports) in a reused dense scratch array indexed by the
  existing node index. No allocation by serialized ID. Counts reset each
  frame; scratch can retain up to the graph cap (16,384 entries, about 128 KiB
  on 64-bit); a mostly disconnected graph may use more memory than before.
- Keep existing card/wire culling and selection logic unchanged. Card spatial
  indices and sample caches remain dependencies; the full wire scan is still
  O(E). Do not claim complete canvas virtualization from this increment.
- Measure full-quality CPU projection and texture update time. Above 16.667 ms,
  during camera motion, dragging or pending evaluation, rebuilds may use
  flat-face lighting without specular highlights. All retained triangles,
  positions, raster dimensions, depth keys, owner IDs, overhang/selection tint,
  and hit geometry are unchanged. A currently cached full-quality view is not
  redrawn solely to downgrade. After 150 ms idle, schedule full-quality recovery
  if needed, with a Japanese indication while a reduced projection is shown.
  This is an adaptive presentation budget, not a hard deadline: scene build,
  rasterization, input processing and platform presentation can still overrun.
  Precise CAD values, evaluation, file formats and exports are untouched.

## Regression and measurement
- Dense fanout vs HashMap reference, sparse/reordered IDs and missing source.
- Headless egui 10k nodes / exactly 10k edges: click at three zoom levels,
  pan to distant cards, drag one and check unaffected cards/connections.
- Full/reduced raster owner buffers, fallback hit geometry, sampled actual
  picks, restored image pixels; debounce and pending evaluation, unchanged
  cached full projection.
- Paired release headless canvas draw plus tessellation, 100/1,000/10,000
  nodes and edges: synthetic pan/zoom transforms and real click/drag events.
  100+ measured frames per mode, p50/p95/p99 nearest rank; mean paint shapes
  and tessellated primitives. Selection and drag timings measure CPU handling
  through tessellation, not physical input-to-display.
- Isolated 20k retained triangles, paired full and reduced CPU projection,
  alternating 110 measured samples each; not native GUI FPS. No wall-clock
  pass threshold on shared CI. Existing Check gates remain authoritative.

## Reproduction
```sh
cargo fmt --all -- --check
cargo test --release --locked --bin NODES frame_budget -- --test-threads=1
cargo test --release --locked --bin NODES benchmark_canvas_frame_budget_100_1000_10000 -- --ignored --nocapture --test-threads=1
cargo test --release --locked --bin NODES benchmark_adaptive_shading_projection -- --ignored --nocapture --test-threads=1
```

Exact-head workflow checks out base and PR head by SHA on each Linux/Windows
runner. The base receives ONLY the candidate's canvas measurement fixture
and its test module declaration (recorded in results); product code remains
the baseline. The Python development helper compiles two release test
executables, runs correctness checks, alternates trial ordering, isolates
each graph size in a child, captures logs and JSON. Linux peak RSS via GNU
time; Windows sampled PeakWorkingSetSize is explicitly a lower bound;
unavailable data remains null. Preview compares full/reduced on the head.
Evidence artifacts are tagged with the head SHA. A partial run is marked
incomplete; no timings are fabricated.

Native Windows/Intel Arc: repeat on the same device at fixed 1280×800 and
DPI, graphics settings and power mode; record native frame presentation
timestamps, input-to-display latency, peak working set and GPU memory for
100/1000/10000 nodes, repeated slider edit and camera gestures. Compare
base/head selection and export outcomes and check full quality after idle.
The headless tests cannot certify 60 FPS or native input latency.

## Current limits
No local Rust/Cargo toolchain or GitHub DNS in this execution environment.
No native build, CI result, hardware FPS, memory or speedup may be claimed
until actual evidence is available. #1194/#1200 and #1196/#1192/#1175 require
separate integration and remeasurement. This is not full closure of either issue.
