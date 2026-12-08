# #1068 / #208 Windows GUI operation receipt supplement

## Scope

Baseline main: 29305e2b9b9015ac1143966cab004438eed03623 (2026-12-08).
Existing Draft [#1174](https://github.com/07egta/NODES/pull/1174) owns the 23-gate acceptance fixture,
analytic expectations, video, measurement, upstream evidence and review. Its head
6d5643408b1cf521e0f9c06b1c887e1847f94683 has successful
[Check](https://github.com/07egta/NODES/actions/runs/47843247247) and
[synthetic-only evidence CI](https://github.com/07egta/NODES/actions/runs/47843247198).
Check uses PR merge checkout; neither CI proves physical Windows acceptance.
[#1015](https://github.com/07egta/NODES/pull/1015) owns Windows performance
telemetry; [#1178](https://github.com/07egta/NODES/pull/1178) owns automated
integration smoke. This supplement does not modify their files, product code,
GUI, CLI, kernel, persistence, MCP or shared Check. Reuse their reports.

This script is an **operator-assisted** screenshot/action receipt collector,
not a GUI driver or a pass/fail engine. It copies only the current visible
foreground NODES client rectangle using Windows GDI, verifies PID and package
identity, records source SHA, process lifetime and physical pixel bounds,
stores PNG and SHA256, and refuses a wrong/minimized/partly off-screen or
uniform capture. Window/foreground changes detected before/after are rejected.
No keyboard or mouse monitoring, no global desktop screenshot saved, no
automatic model editing, no secrets. The operator types action and observed
result manually. Only one operator/writer, dedicated clean desktop, no
overlaid windows/notifications, no real documents. GDI may fail or produce
stale/obscured content on GPU drivers, RDP, secure desktop, popups or unusual
display topology. A foreground check does not prove every pixel belongs to
NODES. Review each screenshot before sharing; do not publish private content.
Client-only capture does not include detached menus outside the client; use
an appropriately cropped external recording if required, document the reason.
No physical Windows run, real AI, actual screenshots, video, geometry or Rhino
measurements are supplied by this PR. Do not close #1050, #1068 or #208.

## Run on an interactive Windows QA machine

Use a build with actual matching SHA and BUILD-INFO, from the normal package.
Validate package provenance using existing release verification; this collector
does not certify a package. Start the actual GUI with a clean profile and
dedicated disposable test document. Use Python 3.11+ and PowerShell.
The following commands show **syntax only**, not observations:

~~~powershell
$sha = git rev-parse HEAD
$pkg = 'C:\nodes-qa\package'
$run = 'C:\nodes-qa\run-001'
$cap = Join-Path $run 'captures'
$exe = Join-Path $pkg 'NODES.exe'
# If #1174 is integrated, first initialize its own evidence run at $run.
python scripts/cad_gui_capture.py init $cap --source-sha $sha --exe $exe --build-info (Join-Path $pkg 'BUILD-INFO.txt')
$p = Start-Process $exe -PassThru
# Switch to the correct NODES window during the 5 second countdown.
python scripts/cad_gui_capture.py shot $cap box_create --phase before --pid $p.Id --exe $exe --action 'Box: start' --detail 'Record actual pre-operation state here'
# Perform the actual operation in the GUI; do not substitute CLI build.
python scripts/cad_gui_capture.py shot $cap box_create --phase after --pid $p.Id --exe $exe --action 'Box: finish' --detail 'Record actual observed result here'
# If an operation is unavailable, instead record the observed reason:
python scripts/cad_gui_capture.py blocked $cap ai_same_session --action 'Connect real external AI' --detail 'Replace with actual error/reason'
python scripts/cad_gui_capture.py verify $cap
~~~

Do not copy example placeholder text into actual receipts. Take before/after
images for each applicable checkpoint; for multi-step operations take extra
shots with the corresponding phase and specific action label. Capture errors
return nonzero and create no success receipt; use the blocked command to
record why. A restart requires the new PID, same package hash and new process
creation timestamp. Run verify after collection. It checks receipt structure,
sequence, screenshot hash and PNG header/dimensions, and lists missing
before/after pairs and blocked operations. Appending rechecks existing receipts
and rejects a missing before phase or an already corrupted run; this hashes
prior screenshots outside the actual GUI operation, so do not include it in
product timings. Exit 0 means recorded files passed
these structural checks only; it **does not** mean all stages ran, nor that
the image depicts the claimed operation. The journal is not signed or
tamper-proof (a party can edit both receipt and image); trailing removal is
not detectable without an external manifest. Keep the original folder
unchanged, and hash/archive it externally with the #1174 manifest/review.
If a write is interrupted, do not delete the partial receipt; preserve the
failed run and start a new folder.

## Concrete integrated scenario

Follow the authoritative #1174 fixture for full gate expectations, tolerances,
video, measurements and roles. The capture stage IDs match its 20 GUI gates,
with two additional checkpoints after real AI edits. Record actual command
names, selection IDs, revision before/after, layer, unit, errors, video
timecode, actual observed values and associated artifact filenames in the
action/detail fields; never include credentials or raw private logs.
Keep the same original document and preserve immutable copies of each saved
artifact. Do not substitute a node-generated box for independent CAD creation.

| Stage | Before/after screenshot and accompanying observation |
|---|---|
| startup | Clean normal GUI, CAD workspace, empty document, zero nodes |
| box_create / box_edit | Independent 40×30×20 mm box, then X=50 mm; 24,000→30,000 mm³; zero nodes |
| surface_create / surface_edit | Actual three-section freeform loft and changed central section, inspect exact/open surface; use #1174 oracles |
| part_hole / part_fillet | 60×40×12 mm box with through-hole radius 5; outer edge fillet radius 2; compare #1174 oracles, not just a mesh image |
| selection_layers / history | Selected ID, layer lock/visibility/color, Undo/Redo and canceled operation with unchanged state |
| save_reload / export | Save/restart/reopen exact document, compare IDs, units, geometry, layers; direct-phase STEP/STL independently reimport per #1174 |
| node_reference | Switch same CAD document to mixed mode, reference original ID and edit X=52 mm; node evaluation agrees, unrelated graph/objects unchanged |
| bake | Bake to separate ID and edit baked X=54 mm; original stays X=52 mm |
| ai_same_session | Real external AI via shared API/MCP, original X=52→56 mm, reference X=56 mm, baked X=54 mm; stale revision/read-only/failed edits rejected atomically. Use #1041 actual run and audit log, not synthetic or shell |
| mixed_save_reload | Save *after* AI edit, close GUI, restart same SHA, reopen; original/reference X=56, baked X=54, IDs/links/units/graph retained |
| mixed_export | Select original and baked individually, export separate STEP/STL without unrelated geometry. Independent reimport: original 56×30×20 (33,600 mm³), baked 54×30×20 (32,400 mm³), exact STEP dimensions ±0.001 mm/volume ±0.1 mm³; closed STL volume within 0.1% (33.6/32.4 mm³). These are analytic expected values, not results; use existing #1041 inspector and record actual errors. Do not overwrite earlier direct export |
| ui_tutorial | On a separate disposable graph: tutorial position, next/close |
| ui_reroute | Add/move/delete reroute point; downstream value unchanged |
| ui_context | Right-click node, port and canvas; clipping and action usability |
| ui_wire | Normal/faint/hidden modes; evaluation unchanged |
| ui_gallery | Gallery opens, sample opened in separate disposable document |
| ui_align | Before/after positions and selection; edges/values unchanged |

For #208, collect at native 100% and preferably 150%/200% DPI in distinct
runs; record resolution, OS version, GPU/driver, display scale and NODES
app scale in #1174 machine metadata. Include all six UI feature screenshots,
not one reused image. Capture native context menus in separate cropped
recording if client crop cannot show them. Link reproducible bugs to individual
Issues after reviewing the actual evidence; do not file issues from guesses.

## Failure isolation / handoff

- If no direct CAD command/independent scene exists, record blocked at the
  first unavailable stage (#1061–#1067); downstream mixed work is not passed.
- If reference/Bake cannot retain ID, isolate #1062/#1052. If AI cannot access
  the same running session/revision, isolate #1032/#1036/#1041 and retain
  permission error/MCP evidence; never directly edit .morph to bypass it.
- If save/reload changes values or identities, compare original/reopened
  measurements and files before attempting export (#1055/#1045).
- If export or independent reimport fails, retain both file and diagnostics
  (#261); separate exact B-rep from tessellated STL checks.
- If screenshot is missing/black, distinguish capture/desktop limitation
  from product-rendering failure; manual review and independently recorded
  video are required. No screenshot is evidence of an unsupported feature
  unless the actual feature attempt was recorded.

Use #1174's cad_native_e2e.py record with the corresponding
captures/NNNN/screen.png as screenshot role and actual video/measurement
roles. Include complete capture folder (PNG + receipt + session JSON) in
reviewed evidence archive. Additional mixed checkpoints supplement, never
replace, its ai_same_session/direct export gates. Preserve #1049/#1041
reports, operator wall time and working set via existing owners. Include
actual SHA and CI checkout SHA (different when PR merge commit), plus review
and physical Windows results in the final acceptance. The separate capture
workflow runs stdlib synthetic tests on Linux and hosted Windows at PR HEAD;
that is not actual interactive Windows testing.

~~~sh
python scripts/cad_gui_capture.py self-test
~~~
