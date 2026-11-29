# Ω048 — SubD → NURBS / hybrid surface

着手: 2026-11-29 JST。基準 main: `e0ba6a0db6947954963824bd88fcb2312ec690fe`。
担当: ChatGPT。既存 #48/#67 は統合済み、#139 は未マージで閉鎖、#146 は統合済み。#151/#160 の知財調査と #158 の星点研究、#218 の曲面連続性診断は別担当。新規 T-junction 実装は行わない。共有型・ノード ID・port key・保存 schema は変更しない。

## 着手時の確認
- AGENTS.md、CONTRIBUTING.md、Cargo.toml、NODE_COVERAGE.md、ROADMAP.md、STATUS.md、SOLIDCRAFT_CHANGES.md、TSPLINE_PATENTS.md、現行 src/subd.rs、src/nurbs_nodes.rs、kernel_bridge.rs、tests/nurbs_kernel.rs を確認。
- SolidCraft は MIT OR Apache-2.0、既存の橋渡しを再利用する。追加依存なし。
- 円柱格子は周期／クランプされた双三次テンソル積、一般ケージは ACC の双三次パッチ。星点の位置・形状・連続性の保証は別物。一般 ACC が折り目を無視することを発見。
- 優先: 閉じた滑らかな一般ケージの変換契約と回帰試験。折り目や不正位相を黙って滑らかにしない。G0 は境界の制御点一致、G1/G2 はサンプル／別担当の診断と区別する。

## 公開資料
- [Rhino 8 ToNURBS](https://docs.mcneel.com/rhino/8mac/help/en-us/commands/tonurbs.htm): 正則な四角形を面に変換する経路と星点の近似、パッチ集約の比較に使用。
- [Rhino 9 MatchSubD](https://docs.mcneel.com/rhino/9/help/en-us/commands/matchsubd.htm): エッジチェーンを対象境界へ合わせる操作。曲面の G2 保証とは別。現段階は未実装。
- [Loop & Schaefer, 2008](https://doi.org/10.1145/1330511.1330519)、[公開概要](https://www.microsoft.com/en-us/research/publication/approximating-catmull-clark-subdivision-surfaces-with-bicubic-patches/): 正則領域は双三次、星点を含む境界は幾何パッチ C0、別の接線パッチによる描画の滑らかさは幾何連続性と同一ではない。
- [US7274364B2](https://patents.google.com/patent/US7274364B2/en): 二次情報上 2024-03-26 に満了、各国・後発権利・公式原簿未確認。#151/#160 と重複する新規実装は保留。既存公開コードの適法性を認定しない。

## 検証条件
固定ケージで境界一致、正則領域の精密変換、星点での標本偏差、STEP 連携前提を確認する。ビルド、GUI、Rhino 比較は実施した場合のみ記録する。ローカルの cargo/rustc は見つからず、git ls-remote は DNS 失敗。GitHub API と PR CI を利用する。
