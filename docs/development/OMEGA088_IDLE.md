# Ω088 — UI idle wake budget and hardware compatibility

Base: `ab17547975373da0faecff34fb2eb3cfb9d5b12a` (main). Scope: application event scheduling and static waiting status, not renderer or GPU compute changes. Prior startup PRs [#118](https://github.com/07egta/NODES/pull/118) and [#179](https://github.com/07egta/NODES/pull/179) are closed and not merged according to PR metadata; check their diffs before revisiting startup. Coordinate with UI [#211](https://github.com/07egta/NODES/pull/211) (status text) and GPU [#163](https://github.com/07egta/NODES/issues/163), [#171](https://github.com/07egta/NODES/issues/171). No change to renderer, dependencies, graph schema or node registry.

## Plan
- Replace 40 ms evaluation polling with deadline-driven submission plus worker wake and a slow failure watchdog.
- Avoid animated waiting indicators that independently trigger continuous frames.
- Schedule toast expiry and dirty recovery-save deadlines, not arbitrary frequent polls.
- Test pure deadline policy, disconnected worker behavior and UI regressions; run current CONTRIBUTING gates where available.

## References
- [egui 0.33.3 Context](https://docs.rs/egui/0.33.3/egui/struct.Context.html): request_repaint wakes eframe from another thread, request_repaint_after requests an upper-bound delay; earliest deadline wins.
- [wgpu docs](https://docs.rs/wgpu/latest/wgpu/) and [WebGPU specification](https://gpuweb.github.io/gpuweb/): future compute adapter and device-loss reference, not the currently compiled Glow renderer. No adapter/power claim based on these docs.
- Current Cargo.toml pins eframe 0.33.3 with Glow; src/main.rs uses Glow with vsync. Do not change native renderer in this PR.

## Verification state
Local shell has neither cargo nor rustc on PATH and direct GitHub access fails DNS. Authorized GitHub connector works. CI, native GUI, cold/warm startup, power, idle CPU/RAM, frame latency, Intel Arc, DPI and sleep/resume are not verified. No performance measurement is claimed. AI: ChatGPT GPT-6.2.
