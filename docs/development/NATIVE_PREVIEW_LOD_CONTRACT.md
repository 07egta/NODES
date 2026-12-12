# Native provisional preview LOD and bounded triangulation follow-up

Refs #1371, #1374, #424 (partial; do not close).

## Contract and integration

- Existing draft #1196 owns the desktop scene worker and revision adoption; #1175
  owns mesh streaming; #1192 owns raster sample LOD; #1141 owns unbounded periodic
  PCurve seams and seeded robustness ordering; #935 owns CDT refinement; #973
  owns B-rep batch scheduling. This change does not copy their patches.
- The new kernel API is opt-in. It does not yet wire the viewport camera or
  asynchronous worker. Pass a conservative world-units-per-physical-pixel scale,
  requested pixel error, prior level for the same body/view, shared triangle
  reservation and a stop callback (deadline or stale revision). Recheck the
  revision at atomic scene publication; disable edit/pick/export for provisional
  meshes. A callback cannot interrupt the interior of one third-party face call.
- Fixed powers-of-two detail levels keep shared edge sample counts aligned. The
  error is a sampled chord deviation at edge midpoints and both cell diagonals,
  not a certified bound on the actual trimmed triangles, seams, narrow features
  or unsampled NURBS curvature. Unknown and above-target errors remain explicit.
  Coarsening requires 65% of the requested error; refinement has no hysteresis.
  The current grid is body-wide, not local adaptive refinement.
- No precise tessellation setting, exact B-rep/STEP codec, STL writer or geometry
  cache is changed. The legacy native fixed-preview entry point retains its
  output and reservation behavior. Cancellation is checked during preparation,
  between face calls, after face calls, during output expansion and before return.
  A reservation is consumed on a cancelled/failed attempt after triangulation
  begins so a batch cannot reuse the same work budget indefinitely.
- Independent vendor hot spots: avoid redundant interior evaluations when
  bounded_polyline is forced to accept a segment; lazily cache shared grid
  corners in bounded_surface_division. For deterministic surface evaluation
  these retain parameters, arithmetic, caps and returned subdivision. The
  corner cache costs at most O(cap) additional storage per round; profile the
  tradeoff. The separate unbounded PCurve seam remains owned by #1141.
  No hard deadline for exact production tessellation is claimed.

## Native regression and measurement

Existing Check workflow runs the root integration fixture on Linux and Windows:

    cargo test --locked --test native_preview_lod_contract
    cargo test --locked -p solidcraft-kernel native::preview::lod::tests
    cargo test --release --locked --test native_preview_lod_contract benchmark_native_preview_lod -- --ignored --nocapture --test-threads=1

Repeat on identical hardware with fixed settings. The ignored benchmark reports
seven samples per mode/scale, p50/p95, triangles, reservation, probe count,
sampled predicted error and independent sphere triangle-centroid radial error.
It compares the fixed-detail API against adaptive on the same candidate. It
does not certify full surface error or real UI latency; timing includes planning.

For the original #424 workload, compile the same root test on base and candidate
in separate checkouts (avoid mixing target outputs):

    cargo test --release --locked --test robustness_tests --no-run --message-format=json

Use the executable from the compiler-artifact with target.name=robustness_tests
and executable non-null; run each directly:

    python scripts/measure_truck_robustness_timeout.py --binary <executable> --sha <source-sha> --repeats 5 --timeout 600 --output <new-report-dir>

Run the same command for both revisions. It preserves per-run logs, timeouts,
failures, observed Linux peak RSS, declared source SHA and binary SHA256; p50/p95
are successful samples only. A timeout is a failure, not a pass. The original
random mix is not proven to reproduce the 50-minute input on this base; its
existing exclusions remain. The timeout is test-process isolation, not a
production deadline.

## Remaining gates

Native build, fmt/clippy and exact-head CI; same-machine base/candidate release
timings, memory and exact output equivalence; original slow graph capture;
localized adaptive tessellation and seam/trim error oracles; #1196 integration
and stale adoption/Windows input-frame p95, #1141 integration and cooperative
cancel inside vendor triangulation. No speedup or issue closure without evidence.
