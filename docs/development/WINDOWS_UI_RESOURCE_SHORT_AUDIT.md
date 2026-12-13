# Windows UI resource short-iteration audit

Base commit: `54b8034b38e25038460ccc14e0ae30952ddf6565`.

## Scope and ownership observations

- Panel open/close: `NodesApp::show_library`, `show_workspace`, and `show_inspector` are view flags; the fixture renders repeated left/right panels with the same egui Context. It does not automate actual clicks.
- Document switch: `NodesApp::perform` resets `Viewport::default()` and `preview_cache = None`. The fixture explicitly creates/drops a viewport every cycle; it does **not** execute the full project transition or evaluator.
- File dialog: `NodesApp::file_picker` owns `FilePicker` and sets it to `None` when a picker event closes it. The fixture opens, paints and drops the modal repeatedly.
- Thumbnails: a short fixture loads and drops 32x32 egui texture handles. NODES does not expose a distinct thumbnail renderer in this audit; this tests egui handle ownership only, **not actual product thumbnail screens**.
- GPU device loss, evaluator cache, general recovery, and 24-hour soak are out of scope.

## How to reproduce

```powershell
cargo test --locked --bin NODES ui_resource_fixture_tests -- --nocapture --test-threads=1
./scripts/ui_resource_observation.ps1 -Cycles 40 -Output "$env:TEMP/ui-resource-observation.json"
```

Windows CI checks out the exact PR head SHA, runs the two fixtures, then records process-level Private Bytes, Working Set and handle counts for repeated short-lived **Windows Notepad control processes**. This is environmental instrumentation evidence, not NODES in-process memory evidence. Do not describe these measurements as proof that NODES does or does not leak handles. The JSON artifact labels provenance and limitations.

## Evidence status

At submission, the Windows CI outcome is pending. No Windows GUI host is available in the authoring environment; actual NODES UI process counters and GPU/OS handle deltas remain **not measured**. A separate instrumented NODES interactive Windows run is necessary to establish process-level regressions. All test results must be linked to their exact head SHA.

No runtime source, renderer, evaluator, persistence codec or recovery behavior is changed.
