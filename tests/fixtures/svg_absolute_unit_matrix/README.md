# Absolute unit cross-product (independent SVG fixture)

Base main: b6e148016e1a7a6c5827b76f21647addb8bc2685. The recursive tree has no SVG codec and src/import.rs does not dispatch SVG. The candidate implementation is unmerged Draft #936 (7325505beff3e7e2a9072879e833ad6552b16abf). #1430 (9c0697b0ab3aa1d4b8d0e33efc9ad7d07f190a8a) already owns the broader curve, closure, transform, alignment and native export fixtures; this matrix is a complementary unit-only handoff, not a replacement. No production, workflow, nesting, Hatch or curve kernel changes.

## Oracle and coverage

CSS absolute lengths: 1in = 96px = 25.4mm = 2.54cm = 72pt = 6pc = 101.6Q. SVG unitless lengths denote user units. The table uses equivalent 192 x 96 viewport sizes and 48 x 24 endpoint coordinates. All eight root representations are crossed with all eight line-attribute representations and two scales (no viewBox, or 0 0 96 48). A unitless path is a ninth reference in each document. 16 documents, 128 root/primitive combinations, 16 path controls. All endpoints are independently specified; in CAD mm, mapping is (x,y) -> (s*x*25.4/96,25.4-s*y*25.4/96), with s=1 or 2. Expected native viewport is 50.8 x 25.4 mm. A physical unit in a shape is converted to user units BEFORE the viewBox transform, not exempt from it.

References: https://www.w3.org/TR/css-values/#absolute-lengths and https://www.w3.org/TR/SVG2/coords.html#Units.

## Reproduce

Reference only (install Playwright and Chromium; set CHROMIUM_EXECUTABLE if using system Chromium):
    python -m pip install playwright
    python -m playwright install chromium
    python tests/fixtures/svg_absolute_unit_matrix/check_units.py

On a disposable checkout of #936 or its integrated successor, copy this fixture directory, then:
    cargo build --locked --bin nodes-svg
    python tests/fixtures/svg_absolute_unit_matrix/check_units.py --codec target/debug/nodes-svg
On Windows use target/debug/nodes-svg.exe. The optional argument executes the real CLI in a temporary directory and independently checks XML IDs, browser viewport size and both endpoints of every exported path. Any CLI error fails the checker. Do not run with untrusted SVG or an untrusted executable.

For native CAD coordinates, copy svg_absolute_unit_matrix.rs to tests/svg_absolute_unit_matrix.rs and run:
    cargo test --locked --test svg_absolute_unit_matrix -- --nocapture
The Rust driver is intentionally outside auto-discovered integration tests on main, since the SVG API is absent. It checks all lines' degree, closure, native coordinates at 5 samples, and unit attribute retention after encode/reimport. Native tolerance: 1e-7 mm; browser tolerance: 0.005 mm (layout quantization, not a CAD accuracy guarantee).

## Observed results

Local Chromium 144.0.7559.96, Python Playwright: 16 documents, 144 paths, maximum size error 0 mm, maximum endpoint error 0 mm. Python syntax check passed. This is reference input verification only. No local Cargo/rustc; no actual NODES output or native coordinate measurements, no Windows codec execution. The optional CLI and Rust paths remain unexecuted.

Candidate #936 Check https://github.com/07egta/NODES/actions/runs/47715815167 failed at Linux formatting; build, tests and Windows skipped. #1430 Check https://github.com/07egta/NODES/actions/runs/48013380085 succeeded on Linux and Windows, but does not execute the unintegrated SVG driver. This fixture's own SHA and CI status must be recorded on the PR separately. General CI success is not SVG compatibility success. Keep Draft, do not merge.
