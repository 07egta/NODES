# Canvas and interactive preview budget (#1377, #1380)

Base: `29305e2b9b9015ac1143966cab004438eed03623`. This is a partial, independently reviewable increment;
no issue auto-close and no merge.

## Coordination
- #1194 owns cached card layout/overview; #1200 owns wire sample/control bounds.
  Both are open and not merged. Do not duplicate or replace either cache.
- #1196 owns latest-only asynchronous scene preparation; #1192 owns
  sample-exact projection LOD; #1175 owns mesh sampling/chunks. Their
  geometry and selection decisions remain unchanged.
- #1510/#1444 edit canvas folding/wire menus; #1507/#1419 edit viewport input.
  Shared file integration must be reviewed, even where hunks differ.

## Planned increment
Use a dense per-frame fanout count indexed by the existing validated node
index, including hidden and offscreen edges. Keep wire drawing, ordering,
hit tests, card LOD, graph and codec unchanged. Introduce a measured
interactive shading budget without changing geometry, raster size/depth,
ownership or selection. Add independent headless canvas interaction and
preview equivalence tests and a release performance protocol.

## Evidence
No local Rust/Cargo toolchain or GitHub DNS in the execution environment.
Native builds, CI, Windows/Intel Arc display FPS and timing measurements
are not yet verified. 60 FPS corresponds to 16.667 ms, not a measured result.
