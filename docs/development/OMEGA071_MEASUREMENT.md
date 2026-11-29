# Ω071 幾何測定・質量特性 — 作業記録

- 基準 main: `e0ba6a0db6947954963824bd88fcb2312ec690fe`（#176 統合後）。
- 担当: MeshVolume / MeshMass の離れた複数殻に対する体積の数値安定性。既存ノード ID、ポート、保存形式を変更しない。
- 調整: #99（メッシュ位相・穴修復）、#215（GH Mesh 部品）、#153（NURBS 交差）は別担当。共有 registry やカーネル契約を変更しない。#48 の SolidCraft 橋渡しと `crates/sc-kernel/src/measure.rs`、`src/kernel_bridge.rs` を確認。B-rep 計測は複数テッセレーションの近似であり、本変更は indexed mesh の積分に限定する。
- 根拠: 現行 AGENTS.md / CONTRIBUTING.md / Cargo.toml / NODE_COVERAGE.md / ROADMAP.md / STATUS.md を確認。main の CI 46223150981 は着手時進行中。

## 公開資料（仕様・数学のみ）

- [Rhino 8 Volume](https://docs.mcneel.com/rhino/8/help/en-us/commands/volume.htm)、[Rhino 9 Volume](https://docs.mcneel.com/rhino/9/help/ja-jp/commands/volume.htm): 体積と単位指定。NODES は閉じた indexed mesh のみを受け付けるため、閉じていない複数オブジェクトの集合を扱う Rhino の仕様とは異なる。
- [Rhino 8 mass properties](https://docs.mcneel.com/rhino/8/help/en-us/information/massproperties.htm): 面積・体積重心とモーメントの違い、単位の整理。
- [Grasshopper 2 documentation](https://www.rhino3d.com/docs/grasshopper2/): 2026-11-28 export、Rhino 9.3.26332.6001。部品単位の独立実測は未実施。
- [Mirtich (1996), Fast and Accurate Computation of Polyhedral Mass Properties](https://doi.org/10.1080/10867651.1996.10487458): 一様密度多面体の体積積分と数値条件。論文の概要と数学的原理のみ参考、配布コードを使用しない。

## 反例・設計

辺長 1 mm の外向き立方体を原点と (100000000,100000000,100000000) に置き、別 index のまま一つの Mesh に連結する。解析値 2 mm³。既存の単一基準点での行列式と Kahan 加算を JS binary64 で再現した値は 66666667.666666664 mm³。殻ごとの基準点では同じ再現計算で 2 mm³。これは Rust 実行結果ではない。各閉殻の符号付き積分は平行移動不変なので、位相監査の後、連結成分ごとに基準点を選ぶ。内向き空洞は負の寄与を維持する。座標単位 mm、体積 mm³、密度 g/cm³、重量 g。

## 段階・制約

1. 体積の修正、解析解との回帰テスト。開殻、不正面、反転、空洞、遠距離の殻、未使用頂点を検証する。
2. 体積重心、慣性テンソル、断面特性、精密 B-rep、誤差推定、点包含・干渉は別の実装単位。自己交差、殻の幾何的入れ子、物理的な正しさは位相検査だけでは保証しない。
3. ローカル環境に cargo/rustc がなく、GitHub への直接 git 接続も DNS 失敗。接続済み GitHub API でドラフト PR を作成し CI で検証する。未実行ゲートは未検証。
