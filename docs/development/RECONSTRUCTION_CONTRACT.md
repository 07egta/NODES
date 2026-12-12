# Ordered stroke and organized scan reconstruction
Refs #1327, #1342, #275 (partial; do not close or merge).

## Ownership / coordination
Pinned main: 29305e2b9b9015ac1143966cab004438eed03623.
- #1310 changes the existing estimate_normals fit call and adds local_normals; #1316 replaces the existing voxel_centroids body and adds downsample. Both were open drafts, exact-head Check failed at audit. This increment calls the unchanged public APIs, does not copy their code or claim their new algorithms are already on main. Revalidate after integration.
- #1089 owns plane/cylinder/sphere segmentation, analytic native support, and CLI. Do not duplicate or claim those functions are integrated. #947/#1087 own registration. #1173 owns raster mask contour extraction (including holes and diagonal ambiguity), luminance, resampling and heightfield mesh. Its actual imaging patch was reviewed; do not add a second raster extractor or heightfield node. Code search for ImageSampler on main was empty but not exhaustive.
- No node IDs, UI, codecs, dependencies, raster decoder, or existing point-cloud implementation changed. New standalone stdin/stdout binary only; the existing nodes-cli is untouched.

## New APIs (library; standalone adapter below)
- fit_ordered_stroke: ordered local pen or already-traced raster contour; explicit origin, orthogonal unit axes, units/sample, closure and model-unit tolerance. Bounded iterative RDP; retains original indices, assigned point-to-segment residuals, mean/RMS/max. Native degree-one NURBS. Explicit duplicate seam required for closed contours; refuses collapse/area-sign change, not a topology proof. Each hole/outer loop must be passed separately; no automatic constraint, circle/arc recognition, smoothing, centerline or camera calibration. No automatically inferred dimension.
- prepare_unorganized_scan: existing voxel centroid, optional statistical outlier rejection and local normal estimation. Reports input/output counts; no attributes attached to centroid points, no global orientation or registration. Normal failure is returned, not replaced with fabricated normals.
- fit_organized_grid: U-major, explicitly ordered uniform UV samples; 2..256 samples per axis, 2..32 controls per axis. Separable least squares on degree-one hat bases, tridiagonal positive definite systems, origin-relative XYZ. Produces nonperiodic editable NURBS support. Returns per-input Euclidean residual at corresponding UV (not nearest-point distance), mean/RMS/max, original indices above tolerance. A flagged candidate is not an accepted fit. Missing sample anywhere refuses the patch and lists all missing/unassigned indices; caller may choose complete subregions. No extrapolation or hidden fill. No arbitrary unordered scan parameterization, high-degree smooth fit, automatic trims, B-rep solid, topology/hole/self-intersection guarantee or heatmap UI. Native exact form is exact for the approximate model, not for the original object.

## Use and acceptance
The independent Rust fixture exercises noise on an ordered stroke, explicit rotated/scaled workplane, closed rectangle corners, collapse, cancellation, analytic planar grid and deterministic noisy freeform grid, over-tolerance samples, missing samples, preprocessing, existing bake/normal-save/reload/evaluate, manual native control edit and History undo. It prints native elapsed times and max/RMS values when run with nocapture.
Use existing #1173 contour output (append first point to each loop before passing local XY), respecting its row direction and scaling only once. For unorganized scans use #1089/#947 after integration; do not feed centroid or reordered points to an organized grid. Exporting a surface preview does not create a closed printable solid; STL workflow and actual desktop/Windows GUI validation remain open.

## Verification
Run on the actual candidate SHA:
    cargo fmt --all -- --check
    cargo check --all-targets --locked
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --locked --test reconstruction_contract -- --nocapture --test-threads=1
    cargo test --all-targets --locked
The existing Check workflow runs Linux first then Windows. Pull-request checkout may be a synthetic merge commit; inspect head SHA and checkout SHA. Do not mark success if a job is skipped or fails.
No local cargo/rustc/rustfmt; git ls-remote DNS failed. No native compilation, test timing, Windows, GUI or scanner measurement claimed. Synthetic numerical reference measurements, if recorded separately, are not Rust timings. Keep draft until exact-head native gates and coordination are satisfied.

## Standalone offline adapter
Build/run the auto-discovered binary (not yet included in the portable archive):
    cargo run --locked --bin nodes-reconstruct < request.json > new-candidate.morph 2> report.json
Build first to avoid Cargo's build messages in the stderr report:
    cargo build --locked --bin nodes-reconstruct
    target/debug/nodes-reconstruct < request.json > new-candidate.morph 2> report.json
Windows cmd.exe: target\debug\nodes-reconstruct.exe < request.json > new-candidate.morph 2> report.json
Use a new output path; shell redirection creates/truncates the file even when the process emits zero bytes. Exit 0 means reviewable candidate, not certified geometry. Exit 2 means missing samples/over tolerance (no project bytes); exit 1 means invalid input/IO/kernel error. Never treat an empty file as a successful project. The executable itself writes no filesystem paths. No automatic GUI operations.
Example request:
    {"kind":"stroke","samples":[[0,0],[1,1],[2,0]],"frame":{"origin":[0,0,0],"x":[1,0,0],"y":[0,1,0],"units_per_sample":2},"closed":false,"tolerance":0.01}
For grid requests, use kind "grid", samples as U-major XYZ triples or null, dimensions [nu,nv], controls [cu,cv], tolerance in model units. Open the emitted project in NODES; the geometry is a fixed native node value. Native API control edits can be rebaked; editing fixed control points through the desktop UI remains unverified.

## Executed independent numerical reference (NOT native Rust)
NumPy dense least squares on the same fixed piecewise-linear hat bases, using full 3D coordinates and all measured UV samples. Median of five Linux Python sampling/fitting/residual runs (includes construction of basis; excludes Rust geometry, preview, input decoding and persistence).
| Fixture | Samples | Controls | RMS | Maximum | Median reference ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Analytic plane | 1353 | 6 x 5 | 1.1123e-15 | 2.6137e-15 | 0.4071 |
| Noisy freeform | 1353 | 6 x 5 | 0.00246662 | 0.00620436 | 0.2719 |
| Underfit freeform | 81 | 2 x 2 | 0.03309529 | 0.07489198 | 0.1699 |
| Dense noisy freeform | 65536 | 32 x 32 | 0.00200024 | 0.00211477 | 6.8453 |
Noisy surface z=0.3*x^2+0.2*y^2+0.1*x*y+alternating +/-0.002. Units are the explicitly supplied model units, not scanner accuracy. Underfit case: 71/81 samples exceed 0.001. Stroke literal oracle: 21 samples, model scale 2, alternating offset 0.02, RMS 0.02760262237 and max 0.04. No Rust speedup or accuracy claim.
