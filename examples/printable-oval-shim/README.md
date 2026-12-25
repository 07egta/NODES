# 寸法調整できる楕円スペーサー（卓上小物用）

小物の下に敷く平らな穴なしスペーサー。幅・奥行・厚さを独立して調整できる。
荷重を支える家具部品、機械部品、電気絶縁、安全に関わる用途の適合性は保証しない。
初期形状は 40 × 24 × 5 mm。円柱の半径を 0.5 mm、周方向を 64 分割に固定し、
X/Y を目標寸法で拡大する。Z は円柱の高さで直接設定する。
現行の Number、Cylinder、ScaleXyz、Output だけを使用する。新しいノードや依存関係は不要。

## GUIで編集する（目安5～10分）

1. NODES3Dを起動し、「開く」でこのフォルダの `oval-shim.morph` を開く。
2. 左側の「幅 X (mm)」「奥行 Y (mm)」「厚さ Z (mm)」の数値ノードを選択し、
   数値を変更する。最初は 40、24、5。円柱と非一様スケールの接続は保持する。
3. 例えば幅だけを 52 に変更し、奥行24、厚さ5のまま形が横方向だけ広がることを確認する。
   続けて奥行32、厚さ8にする。推奨の例示範囲は幅・奥行10～80 mm、厚さ2～12 mm。
   この範囲は作例の推奨値であり、Numberノードで範囲を強制しているわけではない。
4. 編集後は別名の `.morph` として保存する。元作品を残す。
5. 上部「書き出し」→「完成形（出力ノード）」→「STL バイナリ」を選ぶ。
   倍率1、作った位置のまま（床面Z=0）、自動修復なしで寸法と検査要約を確認し、
   「書き出す…」で保存する。STL自体には単位指定がないため、スライサー側で mm として取り込む。

## CLIで再現する（Windows PowerShell）

リポジトリのルートで実行。Linux/macOSでは実行ファイル名の .exe を外す。
既存ファイルを誤って置き換えないよう、新しい出力フォルダを用意する。

```powershell
cargo build --locked --bin nodes-cli
$cli = ".\target\debug\nodes-cli.exe"
$sample = "examples/printable-oval-shim"
New-Item -ItemType Directory -Path "oval-shim-output"
& $cli validate "$sample/oval-shim.morph"
& $cli export-stl "$sample/oval-shim.morph" "oval-shim-output/original.stl"
& $cli apply "$sample/oval-shim.morph" "$sample/resize-52x32x8.json" "oval-shim-output/resized.morph"
& $cli evaluate "oval-shim-output/resized.morph"
& $cli export-stl "oval-shim-output/resized.morph" "oval-shim-output/resized.stl"
```

各コマンドで終了コード0および JSON の `ok: true` を確認する。

## 期待値（解析値。実測結果とは区別する）

| ケース | X×Y×Z (mm) | STL境界 min → max (mm) | 多角柱体積 (mm³) |
|---|---|---|---:|
| 初期 | 40×24×5 | (-20,-12,0) → (20,12,5) | 3763.858189 |
| Xのみ | 52×24×5 | (-26,-12,0) → (26,12,5) | 4893.015645 |
| Yのみ | 40×32×5 | (-20,-16,0) → (20,16,5) | 5018.477585 |
| Zのみ | 40×24×8 | (-20,-12,0) → (20,12,8) | 6022.173102 |
| 全軸 | 52×32×8 | (-26,-16,0) → (26,16,8) | 10438.433377 |

全ケースで単一メッシュ、256三角形、130個の異なる頂点、384辺、
各辺を反対方向で2面が共有する閉じた形状を期待する。
64角柱の体積は `64 * X * Y * Z * sin(2π/64) / 8`。
理想的な楕円柱との差は周方向の多角形近似による。
バイナリSTLの期待サイズは 12,884 bytes（84 + 50 × 256）。

## 参考計算の実施結果（2026-12-09、NODES3D未実行）

登録済みの作品と編集JSONを読み直し、3つの数値入力と各接続が意図した通りかを照合した。
64角柱の参照頂点を独立に計算し、f32に丸めた座標から面・辺・符号付き体積を集計した。
5ケースすべてで境界寸法が表と一致、130頂点・384辺・256面、各辺2面（方向反対）、
解析体積との差は最大 0.000093 mm³ 未満だった。
これは期待値と公差の整合確認であり、NODES3D自身が書き出したSTLの検査結果ではない。

根拠（開始時main固定）: [ノード仕様](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/model.rs)、
[円柱と非一様スケール](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/engine.rs)、
[CLI許可ノード](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/graph_api.rs)、
[CLI出力仕様](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/docs/CLI.md)、
[GUI書き出し](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/docs/USER_GUIDE_JA.md#7-stl--obj--3mf-を書き出す)。

## 専用回帰テスト

```powershell
cargo test --locked --test printable_oval_shim -- --nocapture
```

実際の nodes-cli を起動し、元作品と単軸・全軸の編集済み作品をそれぞれ別のSTLに出力する。
既存エクスポータが返す診断に加え、生のバイナリSTLをテスト内で独立に読み、
頂点・面の数、辺の向き、面の重複、連結性、正の符号付き体積と寸法を照合する。
元作品のバイト列が変更されていないことも確認する。
通常のCheckの全ターゲットテストに含まれる。

## 外部スライサーでの確認（手動、今回未実施）

- Bambu StudioなどにSTLを読み込み、単位mm、倍率100%で寸法表示を上表と照合する。
- 平面を造形プレートに置き、モデル修復の警告がないか確認する。
- 使用するプリンター・材料に合わせたプロファイルを選び、例えば0.2 mm層厚で
  スライスし、プレビューで底面から最上面まで連続した層があることを確認する。
- スライス成功と実物の寸法・耐久性は別問題。造形する場合は実測して調整する。

外部スライサーおよび物理造形はこの作業環境では実行していない。
閉じたSTLであることは実機適合や耐荷重の証明ではない。
今回のCI結果はPR本文を参照する。既存codec・製造チェック基盤は変更しない。
