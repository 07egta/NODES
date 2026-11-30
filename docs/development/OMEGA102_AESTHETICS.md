# OMEGA 102 — Aesthetics

Base: `8cac838229071509156d560391c3d1ba5237d761` (main).

Scope: extend the existing native theme system, preserve Melt default and saved settings, no new dependencies. Related PRs #148 (visual evidence), #174 (canvas/data view), #86 (visual color), #118 (startup). Avoid editing canvas or geometry in this phase.

Design principles: quiet flat surfaces, clear foreground hierarchy, restrained accent, readable Japanese text, visible focus and selection, data types still labeled independently of color. Existing vector icons remain intact.

Verification gates: fmt, check, strict Clippy, tests, native screenshots on Windows/Linux at 100%, 150%, 200% scaling and compact/4K windows. Compare idle frame time and startup on the same hardware. Native visual and performance validation is pending; no measured improvement is claimed.

## 再構成（2026-11-29、元PR #189）

現在のmain（#245 テーマ統合後）に合わせて作り直した。追加内容:

- テーマに「OLED ダーク」「ハイコントラスト」を追加（`theme=oled` / `theme=high-contrast`）。既定のMeltと保存済み設定は変更なし。
- 色はすべて `theme.rs` のトークン関数経由。余白・文字サイズは main の `apply_shared_layout` を共有し、ハイコントラストだけ少し大きくする。
- 文字色と背景色のコントラスト比をテストで固定（通常文字 4.5 以上、主要文字 7 以上）。

未確認: 実機での見た目と各倍率での表示。計測による改善は主張しない。
