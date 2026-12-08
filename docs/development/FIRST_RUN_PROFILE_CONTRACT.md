# Clean-profile initialization contract (2026-12-08)

Baseline: `b6e148016e1a7a6c5827b76f21647addb8bc2685` (main). This fixture uses the normal constructor and actual egui update with no open file or screenshot argument. No production setting, UI, renderer, project format or onboarding changes.

| Contract on the pinned main | Expected |
| --- | --- |
| Missing profile/settings | Normal startup, no error/recovery; settings remain absent until a change |
| Theme | Melt, dark visuals |
| Japanese UI | Bundled font glyph coverage for representative labels, Japanese menu and tutorial text in egui paint output |
| Units | Status bar mm / ° at wide layout; no new global unit selector |
| Initial workspace | Easy (かんたん), demo ねじれの花器 (Vase → Twist → Output), Vase selected, library hidden, workspace and inspector shown |
| Settings creation | First explicit Light selection creates theme=light; subsequent workspace and panel change preserves theme |
| Reload | Fresh app/context reads saved theme, mode and layout; no additional settings write |

Existing evidence: AGENTS.md (Japanese first, Melt theme), docs/USER_GUIDE_JA.md section 1 (demo, mm/degrees), src/app.rs (constructor, workspace and status bar), src/theme.rs (embedded font), src/ui_polish.rs (lazy settings I/O), src/tutorial.rs (existing first-run card). No expectation of an eagerly generated settings file or empty CAD canvas: #1128 proposes changing the latter, but is not integrated on the audited main.

## Automated fixture

```sh
cargo test --locked --bin NODES app::first_run_profile_tests::clean_profile_initialization -- --exact --nocapture
```

The parent creates an exclusive temporary directory and runs exactly one child Rust test with child-only profile variables (LOCALAPPDATA on Windows; XDG_DATA_HOME elsewhere). The child checks the computed settings path, runs the normal constructor and three egui frames, tests the actual Japanese glyphs and paint labels, saves using existing app methods, and constructs a second app with a fresh egui context. The receipt prevents a zero-tests exit from being mistaken for success; a 90-second bound kills/reaps a hung child. No real user profile is reset. This is not a native Windows GUI or GPU test; the second constructor is not a fresh OS process.

## Manual Windows 11 validation (not yet run)

1. Use a disposable Windows account or VM snapshot (never remove the real user's settings). Record source/checkout SHA, binary SHA-256, Windows language/DPI and GPU. Verify that %LOCALAPPDATA%\NODES\settings.txt and recovery data do not exist.
2. Launch the packaged NODES.exe without arguments. Check Japanese labels and glyphs, Melt dark colors, beginner workspace, demo, inspector, and the tutorial card. At a sufficiently wide window, check mm / ° in the status bar. Check for a usable 3D preview and absence of an unexpected error/recovery prompt.
3. Leave preferences unchanged, inspect the profile, then close and reopen. Existing defaults may be implicit; do not require an eagerly populated settings file. Check the card remains until explicitly dismissed.
4. Change the theme to Light, switch to Standard, hide the library, then close and reopen. Verify settings.txt was created, saved choices restore, Japanese remains legible, and no unexpected project/recovery data is written. Save/dismiss the tutorial separately if desired and verify the existing behavior.

Related PRs: #1202 handles unreadable/invalid settings and diagnostic errors, #870 handles native startup failure/reset and package probes, #1180/#1182 handle startup performance, and #1128 handles future CAD workspace defaults. This fixture deliberately exercises normal missing-file initialization through the app/egui path, not their failure, reset, measurement or new workspace contracts. Revisit the workspace-specific assertions if the owner later changes the startup specification.

Authoring environment: no local Rust/Cargo/rustfmt, direct Git DNS failed. CI and manual results must be recorded against exact SHA, not inferred from this document.
