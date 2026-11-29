# Ω049 — 点群位置合わせ

2026-11-29 JST / base e0ba6a0db6947954963824bd88fcb2312ec690fe / ChatGPT.

## 着手時の監査
- AGENTS.md / CONTRIBUTING.md / Cargo.toml / NODE_COVERAGE.md / ROADMAP.md / STATUS.md / ARCHITECTURE.md を確認。#90 は統合済みで XYZ、ボクセル重心、KD-tree、片方向距離を提供するが、engine/model への登録は確認できない。
- #178 (KD-tree adaptive) は未マージのまま終了、#213 は平面フィット・近傍ノードを含む進行中 PR。#84 の PLY 出力は統合済み。#48 の SolidCraft 統合は確認したが、今回の剛体点群整合には新たなカーネル取り込み不要。
- #202 の複数出力と #213 の共有ファイルに干渉しないよう、まず点群の独立数値核を改善する。登録・永続型・UI/CLI は別の統合段階。既存 API と座標・点数上限を維持する。

## 数学資料（実装コードの転用なし）
- Besl & McKay, 1992, [ICP](https://doi.org/10.1109/34.121791): 最近傍対応の反復による局所剛体整合。
- Horn, 1987, [absolute orientation](https://doi.org/10.1364/JOSAA.4.000629): 中心化共分散と対称4×4行列の最大固有ベクトルによる適正回転。
- [Open3D ICP documentation](https://www.open3d.org/docs/latest/tutorial/pipelines/icp_registration.html): 対応距離・局所初期位置・inlier RMSE と重なり率の意味を参考にする。外部 runtime / ライブラリは導入しない。

## 範囲と検証
入力は座標系・単位を揃えた source/target と最大対応距離、反復上限、収束許容差。出力は剛体変換と最終対応の残差・対応率・収束状態。外れ値を距離で除外するが、大きな初期ずれ、対称性、重なり不足、誤対応は解決を保証しない。点数・探索訪問数・反復を制限しキャンセルに対応。独立既知変換、ノイズ、部分欠損、外れ値、退化、再現性を確認する。

未完: PLY入力・色属性、法線、球/円柱フィット、分割、百万点規模の実測、グラフ登録/保存/GUI/CLI。現環境には rustc/cargo および直接 GitHub 接続が見つからず、実行ゲートは CI に依存する。Rhino/GH の実機比較は未実施。
