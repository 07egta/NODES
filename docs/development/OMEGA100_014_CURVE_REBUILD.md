# Ω014 — 曲線再構築・近似

## 着手記録 (2026-11-29 JST)
- base: `e0ba6a0db6947954963824bd88fcb2312ec690fe` (main)
- 担当: Ω014 / ChatGPT。サブエージェントなし。既存ノード `ExactRebuildCurve` の計算を優先し、NodeKind・port key・保存形式・共通型を変えない。
- AGENTS.md / CONTRIBUTING.md / Cargo.toml / NODE_COVERAGE.md / ROADMAP.md / STATUS.md / ARCHITECTURE.md を確認。main の Check 46223150981 は着手時に実行中。#48 統合済み。#142 は曲面 fairing の別担当。#26 / #210 は関連する既存課題。検索時点で同一の再構築 PR は見つからない。
- `curve_geometry.rs` は最大128点の弦長補間と周期制御点曲線を既に提供する。現在の `kernel_bridge::rebuild_curve` は粗い点列を使い、閉曲線では標本をそのまま制御点にするため縮小・シーム移動の問題がある。精密基底から評価し、近似曲線の位置誤差と制御点数を区別する。
- SolidCraft 0.26.0 の `fair_curve` と `local_basis` が vendored MIT OR Apache-2.0 で利用可能（#48、docs/SOLIDCRAFT_CHANGES.md、melt3D 7f18150）。既存コードを再利用し、GPL等や商用コードは参照しない。

## 公開仕様（独立実装の比較条件）
- Rhino 8 Rebuild: https://docs.mcneel.com/rhino/8/help/en-us/commands/rebuild.htm — 指定次数と制御点数、偏差の確認、端部接線保持オプション。
- Rhino 9 Rebuild: https://docs.mcneel.com/rhino/9/help/en-us/commands/rebuild.htm — 点数指定に加え、最小/最大点数と許容差、対称性・折れ点保持。https://www.rhino3d.com/9/new/
- Rhino 8 Fair: https://docs.mcneel.com/rhino/8mac/help/en-us/commands/fair.htm — 指定偏差内で曲率変化を緩和。端部の位置/接線/曲率保持を区別。
- 今回の初期実装は固定点数の近似。Rhino 9 適応点数探索、任意曲線の最大偏差保証、折れ点保持、Hermite/指定接線、Fair のノード化は別段階。GH 数値一致は実機独立oracleがない限り未検証。

## 検証計画
- 解析円の半径誤差、閉曲線の継ぎ目、開曲線の端点、反転/平行移動/退化/キャンセルを既存 tests/nurbs_kernel.rs で検証。
- cargo fmt/check/clippy/test/build の現行 Linux/Windows CI。現在のローカル環境に Rust がないため CI が必要。実GUI・計測・GH比較は未実施として記録する。
