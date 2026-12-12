# Startup failure regression (2026-12-08 JST)

Base main: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.

Scope: settings read diagnostics and isolated failure regression tests, not startup latency, renderer changes or project recovery. Existing #870 owns explicit reset, Windows native launch errors and panic logging; #622/#1146 own project recovery; #1180/#1182 own startup performance. No duplicate reset or native dialog.

## Evidence

- Current `SettingsSnapshot::load` discards I/O and invalid UTF-8 errors and uses defaults. Save already rejects an unreadable existing settings file. A first-run missing file is not an error. Existing files must not be erased to recover.
- Current `startup::launch` uses Glow, records errors to the user profile, and the opt-in startup check retries software in a separate process. Do not label a headless CLI success a GUI success.
- #870 head `450852e9cd9d2e7fd55cf7198960e09d35555f4f` is 2 ahead / 223 behind this main. [Check](https://github.com/07egta/NODES/actions/runs/47617610579) and [distribution](https://github.com/07egta/NODES/actions/runs/47617610580) succeeded for historical PR merge commit `02690cfa24272408e1413a160976c1df4bc05d19` against `476946207e9988d71759a98d8a686a5d4dfe9f1d`. The two reset unit tests passed; hosted Windows GUI probe explicitly reported exit 1 / no verified rendered frame. This is not a current-main or physical GPU pass.

## Planned verification

- Missing settings directory: normal defaults; first save creates it.
- Invalid UTF-8 and settings path occupied by a directory: defaults and Japanese actionable warning; preserve all existing bytes and unrelated files.
- Invalid scalar settings: existing safe defaults.
- Process-level startup probe initialization failure: isolated profile, bounded wait, nonzero exit, diagnostic log and no overwrite of evidence.
- Existing Check Linux (fmt/check/strict Clippy/test) and Windows tests for this PR head; separately validate normal GUI startup and GPU failure on a real Windows host.

No local Rust toolchain or direct GitHub DNS in the execution environment. GUI/GPU reproduction and compilation are not yet verified. AI: ChatGPT.
