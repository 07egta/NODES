# GOOD DESIGN Ω10 — design integration

Baseline: `f6852d1e98923d9549c369d75bfdf59ab95ed8cd`.

## Verified by source inspection and calculation

- Melt selection foreground RGB(230,230,230), old background RGB(34,118,82): contrast 4.45:1. New background RGB(29,99,69): 5.76:1. The same selected surface is used for custom toolbar toggles.
- Theme-specific spacing previously depended on the previous mode (e.g. menu margin, interaction width and animation time). Share layout settings across all three modes without resetting user zoom or fonts.
- Compact tools in legacy Dark/Light previously displayed the identical dot. Draw the existing tool glyph with standard button interaction instead.
- Auxiliary text 11 -> 12 logical points. No new dependencies.

These are source changes, not evidence of a successful GUI run. The contrast test covers only the specified token pairs, not the entire interface.

## Integration constraints

Open PR snapshot includes #229 (onboarding, app/help/tutorial/ui_polish), #181 (precision controls, app/parameters), #183 (file picker), #197 (15 example projects), #223 (product evidence), #216/#215/#213 (node catalog/icons). Keep their behavior; do not resolve conflicts by discarding either implementation. This change deliberately avoids app.rs, node_shelf.rs and model.rs. Recheck against current main before merging; a file-list comparison is not a full semantic review.

## Reproducible acceptance checks (not run in this environment)

1. cargo fmt --all -- --check
2. cargo clippy --all-targets --locked -- -D warnings
3. cargo test --all-targets --locked
4. cargo test --release --locked --bin NODES benchmark_canvas_pan -- --ignored --nocapture
5. On the same Windows Intel Arc machine and display scaling, compare baseline and candidate. Record exact SHA, hardware, OS, build profile, resolution, DPI, p50/p95 CPU frame time, peak RSS, idle CPU and power, and screenshot evidence. The existing canvas benchmark measures CPU draw/tessellation, not end-to-end GPU FPS.
6. Switch Melt → Dark → Light → Melt; verify no unexpected layout jumps, meaningful compact icons, selection, keyboard activation, focus and readable Japanese labels. Repeat at 100%, 125%, 150% and 200% scale. Check narrow windows and clipping of enlarged secondary text.
7. Beginner: open template, find a node in Japanese, connect it, edit a number, preview, save/reopen and export. Advanced: repeat on a dense graph, use undo/redo, reconnect a wire and inspect an error. Record clicks, time, failed attempts and graph equivalence. Repeat at least three times per version.
8. After integrating independent PRs, rerun the same tests on the exact merge candidate; verify prior features and persistence remain intact.

No GUI, FPS, power, click-count, or Rust execution results are claimed yet. The local execution environment lacks Rust and cannot clone from GitHub. CI and physical testing remain required. Do not equate static improvements with product-wide accessibility or performance certification.
