# E57 interoperability: independent fixture and codec handoff

2026-12-08 JST. Audited main: `29305e2b9b9015ac1143966cab004438eed03623`.
This is a fixture/design-only proposal, not an implemented codec or a claim of ASTM conformance.

## Source audit and coordination

- [src/import.rs](../../src/import.rs): Format/format_of/read_file dispatch STL, OBJ, 3MF and 3DM; no E57 route.
- [src/lib.rs](../../src/lib.rs), [Cargo.toml](../../Cargo.toml) and Cargo.lock: no exposed E57 module or E57 dependency.
- [src/point_cloud.rs](../../src/point_cloud.rs): XYZ processing is not E57 parsing.
- [#1123](https://github.com/07egta/NODES/pull/1123), head cb178c9df29889212f956597a129d229b5a8f3b9: its audit explicitly says E57 read/write routes unconfirmed. Its actual changed-file list covers GHX/interop, not E57. [#1166](https://github.com/07egta/NODES/pull/1166) owns PLY import, [#806](https://github.com/07egta/NODES/pull/806) attributed cloud/voxel, [#1316](https://github.com/07egta/NODES/pull/1316) downsampling, #804 spatial index, #947 registration. No overlapping E57-only branch was returned by branch search; code/issue search returned no results, which is not proof of exhaustive coverage.
- Preserve all those paths and their owners. No changes to production Rust, Cargo manifests, graph, UI, file boundary, or shared point-cloud types. Refs #261 and #1048 without closure.
- Baseline exact-SHA GitHub Actions queries for push and pull_request returned no runs; combined statuses empty. No baseline CI pass claimed.

## Public specification and proposed acceptance contract

ASTM E2807-11(2026), [public abstract](https://store.astm.org/standards/e2807), specifies SI units and binary/XML exchange with optional intensity/color. The full paid normative text was not inspected. See [libE57 documentation](https://e57-3d-imgfmt.sourceforge.net/documentation.html), [Autodesk public import technical notes](https://help.autodesk.com/cloudhelp/ENU/Reality-Capture/files/Creating_Scan_Projects/Importing_Scans/E57_Panorama_Images/import_e57_support.html) and [e57 point cloud descriptor](https://docs.rs/e57/0.11.13/e57/struct.PointCloud.html). ReCap-specific fallback behavior is not normative.

- Preserve each data3D entry separately (GUID, order, local records, optional pose). For local point p, file/world coordinate is R(q)p+t; absent pose is identity. Keep f64 and distinguish source metres from NODES millimetres at the adapter only: p_mm=1000*(R*p_m+t_m). Never apply pose twice or translate vectors as points. Reject malformed/nonfinite transforms; accept equivalent quaternion signs.
- Use raw coordinate records (floating, integer or scaled integer), not a display-oriented point iterator that may normalize attributes or transform coordinates implicitly. Spherical input requires range/azimuth/elevation conversion in radians when valid. Handle invalid-state fields explicitly, retain validity/provenance in codec-local data, not a silently reordered attribute array. Preserve source record index and missing-vs-zero semantics.
- Preserve raw intensity and channel values with declared intensityLimits/colorLimits and validity information where available. No forced [0,1] normalization or 8-bit narrowing in archival data; any derived display normalization is separate. Per-scan missing fields remain absent. Do not invent attributes.
- Write each scan with original local coordinates and pose, or explicitly export world positions with identity pose as a lossy mode. Preserve scan count/order and optional fields for the supported subset. Refuse unsupported or lossy conversion unless explicitly requested and diagnosed. Keep scanner origin (translation) distinct from point-cloud centroid.
- Proposed private codec module with neutral per-scan decoded DTO and streaming raw reader; no change to common point cloud. Bound file size, scan count, point count, metadata/XML sizes and cumulative allocation before decoding; use checked arithmetic, chunking, cancellation, CRC/checks and atomic writes. If existing shared APIs cannot retain scan metadata/attributes, report unsupported integration and hand off to #806 rather than edit shared types.
- Later integration must use the established safe file boundary, not bypass it with arbitrary paths. Existing API cannot be assumed to preserve intensity/pose.

## Independent fixture (source recipe)

`tests/fixtures/e57/three_scans_expected.json` is hand-authored analytic data: A identity (3 points), B +90° around Z with t=(10,-2,0.5)m (3 points), C translated identity with absent intensity and RGB (2 points). Black, zero intensity and RGB extrema occur as actual values. A point at local origin detects scanner position, and B local (2,1,-0.25)m must map to (9,0,0.25)m (9000,0,250mm). Nonzero translation and rotation detect order/axis/double-pose errors. Check exact scan boundaries, source point order, per-scan attribute presence and exact 8-bit RGB. Position tolerance 1e-6 m, pose matrix/translation 1e-8, intensity 1e-6; these are selected fixture tolerances, not a global precision claim.

The optional Python utility generates a binary using pye57/libE57Format (independent of proposed Rust e57 crate) and verifies it against literal expectations with that external reader. Use for later NODES export verification too; NODES import still needs a harness against JSON. It does not exercise NODES today and is not registered as a normal runtime dependency.

```powershell
python tests/fixtures/e57/reference_fixture.py --oracle-only
python -m venv .venv-e57
.venv-e57\Scripts\python -m pip install pye57==0.4.19
.venv-e57\Scripts\python tests/fixtures/e57/reference_fixture.py --generate three_scans.e57
.venv-e57\Scripts\python tests/fixtures/e57/reference_fixture.py --verify three_scans.e57
```

The generator does not guarantee byte-identical output (GUID/time may vary); record tool versions and SHA-256 for a generated sample. An independent analytic quaternion-matrix calculation (JavaScript, from the committed literals, not an E57 decoder) checked all 8 points with maximum coordinate-component error 8.881784197001252e-16 m. Python generator/reference execution and binary E57 creation are NOT verified: pye57 absent and pip installation unavailable in this environment. No .e57 binary is committed. No NODES E57 read/write or attribute preservation measured.

Additional real-binary fixture gates before implementation is accepted: no pose; rotation-only/translation-only where permitted; spherical-only and scaled-integer records; nontrivial raw intensity limits, 16-bit RGB, invalid/absent state fields; duplicate/empty scans as applicable; large coordinates, truncation/CRC failures, over-limit metadata/records, cancellation and Windows Unicode paths. External reader check and exact-sha NODES tests must both pass. Images2D, extensions, groups, index packets, unknown attributes and organized topology are not covered by this recipe.

## Dependency decision (investigation only)

| Candidate | Published evidence | Windows/Rust decision |
| --- | --- | --- |
| e57 0.11.13 | MIT, Rust edition 2021, no unsafe claimed by upstream; manifest has roxmltree 0.21 and optional crc32c 0.6 | First candidate, leave CRC acceleration off initially. Pure Rust avoids adding C++/Python runtime; Windows MSVC build and NODES CI still mandatory. No rust-version declared in candidate manifest; actual MSRV not established. |
| roxmltree 0.21.x | MIT OR Apache-2.0; 0.21.1 declares Rust 1.60, depends on memchr; documentation notes modified ISC code | Inspect exact resolved version, ISC notice, memchr and all transitives before acceptance; lock/audit notices. |
| libE57Format | C++14, BSL-1.0 (Boost), Xerces-C++, CMake >=3.15; upstream documents Windows | Independent reference/alternative, not a native NODES runtime dependency. Verify upstream notice and Xerces redistribution if adopted. |
| pye57 0.4.19 | MIT wrapper for libE57Format, Windows x64 wheels; requires Python >=3.10 and native dependencies | Developer-only external fixture generator; not shipped with NODES. |

References: [e57 crate manifest](https://docs.rs/crate/e57/0.11.13/source/Cargo.toml.orig), [e57 upstream README](https://github.com/cry-inc/e57), [roxmltree manifest](https://docs.rs/crate/roxmltree/0.21.1/source/Cargo.toml.orig), [roxmltree documentation](https://docs.rs/roxmltree/0.21.1/roxmltree/), [libE57Format](https://github.com/asmaloney/libE57Format), [pye57 PyPI](https://pypi.org/project/pye57/0.4.19/), [reference API example](https://github.com/davidcaron/pye57/blob/master/README.md), [pose tests](https://github.com/davidcaron/pye57/blob/master/tests/test_main.py).

Known e57 upstream limitations: point grouping ignored/unsupported, index packets ignored, string-valued point attributes unsupported. Do not label entire format supported. Source review suggests compatibility with NODES Rust-first policy, not proof of compile/link or all transitive license obligations. Candidate version pin is a proposal only. NODES declares 1.88 and documents CI Rust 1.100.0; verify actual dependency graph on Windows x86_64-pc-windows-msvc and Linux, as well as 1.88 separately if claiming MSRV. Do not change Cargo.toml/Cargo.lock here. Before adoption archive upstream MIT and all applicable notices, exact package checksum/source, and use locked cargo metadata/tree, license audit, fmt, check, strict Clippy, tests, Windows release build and external validation. Upstream Windows CI configuration/result could not be retrieved during audit.

## Handoff and CI

Local rustc/cargo absent and direct GitHub DNS unavailable. The exact baseline SHA had no returned runs or statuses. Final PR head and live Actions status are recorded in PR body, not guessed in this file. No production functionality or issue closure is asserted. Keep draft until exact-head validation and reviewer handoff.
