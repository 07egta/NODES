# 角型ケーブル通し枠 — 寸法変更・STL出力

机上の配線整理用の小さな貫通枠。ケーブルの先端（コネクタも含む）を穴に通して使う。固定機構なし。既存の直方体トークン・楕円シムと異なり、外寸と穴寸法を独立して変更できる一体の貫通形状。荷重支持、電気絶縁、防火、家具加工の寸法保証には使用しない。

## 操作

1. NODES3Dで `cable-pass-through.morph` を「開く」。数値ノード0〜4を編集する（表の順番）。
2. 外形箱、穴用箱（H+4）、Z=-2の移動、直交メッシュ差、出力の順に配線済み。穴用箱は上下とも2 mm突き抜ける。出力以外のプレビューはオフ。
3. 別名保存し、完成形状を確認してSTL出力。STLに単位情報はないのでmmとして扱う。

| パラメータ | 初期値 mm | 編集例 mm |
|---|---:|---:|
| 外幅 W | 50 | 64 |
| 外奥行 D | 32 | 42 |
| 厚さ H | 6 | 8 |
| 穴幅 w | 32 | 44 |
| 穴奥行 d | 16 | 24 |

設計範囲の例: W,D=20〜100、H=3〜20、w,dは正でそれぞれの外寸より最低4 mm小さくする（片側2 mm以上）。これはサンプルの推奨入力条件であり、UIの自動検証や任意寸法の造形保証ではない。テストは表と下記の整数寸法に限定。角は直角で、必要なクリアランスは実物で測定する。

## CLI再現（リポジトリルート）

```powershell
cargo build --locked --bin nodes-cli
$cli = "target/debug/nodes-cli.exe"
$sample = "examples/printable-cable-pass-through"
& $cli validate "$sample/cable-pass-through.morph"
& $cli export-stl "$sample/cable-pass-through.morph" frame-default.stl
& $cli apply "$sample/cable-pass-through.morph" "$sample/resize-64x42x8.json" frame-resized.morph
& $cli export-stl frame-resized.morph frame-resized.stl
cargo test --locked --test printable_cable_pass_through -- --nocapture
```

Linux/macOSでは `target/debug/nodes-cli` を実行する。出力先は既存作品と分離する。

## 検証結果

初期値の外接範囲 [-25,-16,0]〜[25,16,6]。穴はXY中心の32×16 mm、Z方向に貫通。解析体積は (W×D−w×d)×H。表面積は 2×(W×D−w×d)+2×(W+D+w+d)×H。

| ケース (W,D,H,w,d mm) | 解析体積 mm³ | 解析面積 mm² | 独立参照形状 |
|---|---:|---:|---|
| 50, 32, 6, 32, 16 | 6528 | 3736 | 32頂点/96辺/64面、閉、Euler=0 |
| 50, 32, 6, 36, 20 | 5280 | 3416 | 32頂点/96辺/64面、閉、Euler=0 |
| 50, 32, 10, 32, 16 | 10880 | 4776 | 32頂点/96辺/64面、閉、Euler=0 |
| 64, 42, 8, 44, 24 | 13056 | 6048 | 32頂点/96辺/64面、閉、Euler=0 |

上表は、3×3の矩形区画から中央セルを除く独立計算を実行し、境界面を三角形化して辺の逆向き2面共有・体積・面積・Euler標数を確認した結果。**実際のNODES3D出力ではない。**

専用Rustテストは実CLIで初期値、穴寸法のみ変更、厚さのみ変更、全寸法変更を適用・保存・再読込し、生成バイナリSTLをNODES3Dのimporterとは独立に解析する。閉じた辺、面方向、連結性、重複面なし、穴を塞ぐ面なし、外接範囲、内壁面積、体積、面積、出力ノードだけの形状を確認する。実行環境にCargo・Rustfmt・外部スライサーがないため、現時点ではRustテスト・GUI・実STLの動作未確認。CIはPR本文の対象headを参照。

## 外部スライサー確認（未実施）

Bambu Studio等でCLIの実出力STLをmmとして読み込む。スケール100%、底面Z=0をベッドに置き、寸法・貫通穴・モデル修復警告を確認。0.4 mmノズル、0.2 mm層高は確認の開始条件にすぎない。プレビューで全層の穴が貫通し、底面が平坦で、支持材不要と判断できるかを確認する。必要なら装置・材料・プロファイルを変更する。スライス結果・物理造形は未確認。STL生成成功のみで造形可能と判断しない。

## 現行mainでの根拠

基準 `ce63f51c848f4d91eea199396165a292f2e11f2d`。既存 `src/model.rs` (Number/Box/Add/Move/Output)、`src/mesh_fabrication.rs` (MeshOrthogonalDifference)、`src/mesh_geometry_checks/orthogonal.rs` (軸平行閉メッシュの差)、`src/graph_api.rs` (許可ノード)、`docs/CLI.md` (apply/export-stl)、`tests/cli_workflows.rs` (出力レシート)。既存codec・製造チェック・ノード実装は変更しない。#1731の箱トークン、#2015の穴なし楕円シムとは別の作品。既存examplesのファイル名とREADME、関連Open PR検索を確認（全PRの全差分を網羅したとは主張しない）。
