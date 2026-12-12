# Independent W3C SVG geometry fixtures (fixture-only handoff)

Related: #261 and existing SVG implementation Draft #936. The latter owns src/svg_io*, src/bin/nodes-svg.rs and tests/svg_exchange.rs. No production code, common curves, planar regions, DXF or CI changes are included here.

## Exact snapshots and status

- Inspected main: `29305e2b9b9015ac1143966cab004438eed03623`. No SVG-specific implementation file on this tree; do not claim the codec is integrated.
- Audited SVG candidate: `7325505beff3e7e2a9072879e833ad6552b16abf` ([PR #936](https://github.com/07egta/NODES/pull/936)).
- Candidate [Check run 47715815167](https://github.com/07egta/NODES/actions/runs/47715815167): Linux formatting failed, cargo check/Clippy/tests skipped, Windows skipped. The run is associated with the exact candidate head; pull-request checkout may use a synthetic merge commit. It is not a passing test report.
- Rust toolchain unavailable in the authoring runtime. The new Rust driver has not been compiled or executed. Browser reference is independent of NODES; no actual NODES coordinate-error measurements, external CAD roundtrip, or Windows execution are claimed.

## Run the fixture

On a disposable checkout of #936 (or the eventual integrated SVG implementation), copy this entire directory into tests/fixtures/svg_w3c_independent and copy svg_w3c_independent.rs to tests/svg_w3c_independent.rs. This deliberate opt-in avoids compiling against absent APIs on main and avoids modifying the existing PR branch.

PowerShell:
```powershell
Copy-Item tests/fixtures/svg_w3c_independent/svg_w3c_independent.rs tests/svg_w3c_independent.rs
cargo test --locked --test svg_w3c_independent -- --nocapture
```
Record git rev-parse HEAD, command, exit code, and errors; do not mark the fixture passed on a build failure. Rust tests use 1e-7 mm absolute point tolerance (an audit threshold, not a guarantee or model-wide kernel tolerance). Angular and normalized radial thresholds are 1e-7. The arc tests sample 33 points per span, not a certified Hausdorff bound.

Optional browser-only reference: install Python Playwright and Chromium (python -m playwright install chromium), then run python tests/fixtures/svg_w3c_independent/check_browser.py. Set CHROMIUM_EXECUTABLE to a local executable if needed. Run only against the trusted local fixture files. A local equivalent checker ran with Chromium 144.0.7559.96: 10 path/viewport cases, max endpoint difference 0.0045128976 mm, max normalized ellipse residual 0.00054510599, max sweep difference 1.7484555e-7 rad. Browser tolerance (0.005 mm, 0.002 residual/rad) allows browser CSS layout/path sampling approximations; these numbers do not measure the Rust codec. Browser checker compares endpoints and arc loci/directions; the analytic Rust driver separately covers interior Bézier samples and closure.

## Independent expected geometry

- meet-nested.svg: root default xMidYMid meet maps (x,y) to (40+x,60-y) CAD mm. Nested group mapping is (u,v) -> (45-2v,43+u), including transform order, rotation, reflection, and Y-up conversion.
- Q/T/C/S polynomial controls are specified independently; 33 parameter samples per span including endpoints. Closepath adds an edge; a separate open path returns to its start but remains open.
- Rotated ellipse center (10,10), axes 6 and 4 at 90 degrees. Short sweep +pi/2 and long sweep -3pi/2, same endpoints but different locus. Radius correction expands (2,1) to (4,2) when endpoints are (0,0)/(8,0). Zero radius becomes a line and equal endpoints omit the arc.
- nonuniform.svg: none maps to (5(x-10),50-2.5(y-20)); xMaxYMin meet maps to (50+2.5(x-10),50-2.5(y-20)). Native cubic export explicitly tests Y inversion in SVG commands then compares reimported shape.
- Rejected slice and nested SVG viewport cases test the current documented unsupported subset (not SVG-spec invalidity). Do not conflate nested SVG viewport with supported nested group transforms. Native rational NURBS export and filled-region generation are outside this fixture.

Input SHA256:
- meet-nested.svg: b558037f8374613de92544ed5b60c0e4b1df879e2e8c39896bfa65cbb716fbad
- nonuniform.svg: 4835cea6b3887ed4048ad6ddeed7f743874e10665c9f1e2bf63c5c4f4cefa29f

References: [SVG 2 coordinates §§8.2, 8.4–8.8](https://www.w3.org/TR/SVG2/coords.html), [paths §§9.3.4–9.3.8 and 9.5](https://www.w3.org/TR/SVG2/paths.html), [ellipse parameterization appendix B.2](https://www.w3.org/TR/SVG2/implnote.html#ArcImplementationNotes). Original hand-authored fixtures, not copied W3C tests.
