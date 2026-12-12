# Integrated performance regression evidence (#1049 / #202 / #210 / #276 / #409)

Partial, test-only. Base inspected: 1daf5712ac431d53aad5bdc8fa8db1e64cde10f5. No product source, Cargo, or shared CI changes. Existing #982 and #983 propose wider native benchmark suites; #1153 owns the GH numeric oracle; #1159 owns native multi-port E2E. This PR deliberately reuses the already integrated coverage_perf example instead of adding another Rust benchmark, and supplies an independent same-fixture evidence gate. None of those PRs is assumed merged. No issue is closed.

## Reproduce

Use two clean checkouts/worktrees of full commits, the same computer/compiler, AC power and stable thermal state. Separate temporary build targets are automatically created. The runner checks the exact fixture source hash and runtime/compile SHA, refuses differing fixtures, builds release --locked, discards one complete warmup per side, then alternates AB/BA seven times. Build time is excluded. Example from the candidate checkout:

    python scripts/integrated_perf_regression.py --self-test
    python scripts/integrated_perf_regression.py --base ../baseline --candidate . --output ../integrated-perf.json

The output must be a new file outside both worktrees. A regression returns 1, inconclusive returns 2; PASS_MEASURED_SUBSET_ONLY is NOT all product targets passed. Raw coverage JSON and all extracted samples remain in the report. A failed workload or missing numeric metric fails rather than silently skipping. The existing main example has arithmetic and topology/serialization invariants; these are not independent GH runtime output. See #1153 for Shift List/Cull Pattern and #1159 for the native migration gates; both remain unverified here.

## Fixed comparisons

- 100/1,000/10,000 scalar-chain nodes: initial evaluator, warm cached evaluator, and source-edit p50/p95/max (50 edits inside each existing sample).
- Existing 2,000-node native project: serialize, decode, new save/load and overwrite/reload. This does not measure save at 10,000 nodes; #983 covers that candidate fixture.
- Data Tree and mesh representative operations with existing correctness invariants.
- Whole benchmark child peak RSS on Linux (fresh Python worker, RUSAGE_CHILDREN), excluding Cargo and preceding samples. This is not per-operation memory or VRAM. Windows RSS is UNMEASURED by this wrapper; #983 proposes a native PeakWorkingSetSize collector. Never compare Linux and Windows memory numbers.
- 100,000 nodes exceeds the inspected main MAX_NODES=16,384; no attempt or success claim.

Provisional regression threshold: median degradation > max(25%, 0.5ms) and at least 5 of 7 paired degradations above threshold; disagreement is INCONCLUSIVE. RSS uses 20% / 8 MiB. Startup proxy uses 25% / 50ms. Quantiles are nearest-rank over seven runs, not pooled inner samples; p95/p99 at n=7 are maxima and not robust tails. The 10x result is explicitly relative to the selected baseline per metric, not a general product or GH speedup. For long-term comparison pin the historical baseline and keep it unchanged; a same-code A/A run is a noise check, not a speedup claim. Hosted CI is not the target laptop.

## Windows real desktop

Record Windows build, CPU/RAM, GPU/driver, power plan, AC/battery, thermal state, display resolution/refresh/DPI, project hash and tool versions in the evidence. With the same laptop, append --startup --conditions "machine; Windows build; GPU/driver; AC; power plan; thermal state" to the command above. This runs the existing screenshot-verified compact startup probe, timing from external spawn until the frame-rendered marker with 5ms polling. It records seven paired warm-cache launches; not cold OS startup and not first normal input-ready frame. A proxy below 1s does NOT certify the 1s product target. Cold and input-ready measures remain explicitly unmeasured until separately captured.

For FPS use real PresentMon legacy CSV captures, restricted to the active interaction interval, with Application, ProcessID, SwapChainAddress, MsBetweenDisplayChange columns. On identical hardware and identical fixed .morph file, alternate baseline/candidate captures AB/BA, seven per side, e.g. 10 seconds of pan or viewport rotation per capture, with the same setup and no idle frames. Separate scenarios require separate reports. Provide --gui manifest.json alongside the command (paths relative to manifest). Shape:

    {
      "base": {
        "sha": "<40 character base SHA>",
        "conditions": {
          "machine": "...", "gpu_driver": "...", "os": "...",
          "power": "...", "resolution": "...", "refresh_hz": "...",
          "dpi": "...", "scenario": "...", "fixture_sha256": "<64 hex>",
          "capture_version": "..."
        },
        "traces": [{"csv":"base-1.csv","pid":123,"swapchain":"0x1"}]
      },
      "candidate": {
        "sha": "<40 character candidate SHA>",
        "conditions": {"same keys and values as base": "..."},
        "traces": [{"csv":"candidate-1.csv","pid":456,"swapchain":"0x2"}]
      }
    }

Expand each traces list to seven distinct captures and copy the exact same conditions object. The operator must verify PID, swapchain, executable, active capture interval and project hash; the script validates required metadata equality, exact revisions, trace uniqueness and positive displayed intervals (>=100 each), not the truth of operator assertions. The raw traces and manifest should accompany the JSON artifact. Display FPS = 1000*n/sum(interval_ms); target met only if every candidate trace reaches 60 FPS and p95 <= 1000/60ms. CPU update frequency is not display FPS. Without actual trace, the FPS target is UNMEASURED.

## Validation state at submission

No actual product timing, Windows laptop startup/FPS, Windows memory, GH1/2 oracle, native multi-output or long-term 10x claim. The dedicated workflow checks the exact head and runs synthetic contract tests on Linux/Windows plus paired release measurement on Linux. Repository Check remains separate for fmt/check/strict Clippy/test. No existing workflow or product algorithm is changed. Record the latest head SHA and actual workflow result before interpreting any numbers.
