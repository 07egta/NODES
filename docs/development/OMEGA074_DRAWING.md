# Ω074 — 2D図面（着手記録）

- Base: `ab17547975373da0faecff34fb2eb3cfb9d5b12a` (main)
- 担当: 独立メッシュ図面の正投影・可視線/隠線、斜断面の最小実用経路。
- 既存: `ProjectToZ` は形状を水平面に平坦化する。G-code の `slice_plane` は水平・閉ループ前提であり一般斜断面ではない。描画用 `raster` は画素の深度用で図面座標を保証しない。
- SolidCraft統合 [#48](https://github.com/07egta/NODES/pull/48) の橋渡し・公差方針を確認。今回の対象は入力三角形メッシュ上の独立計算。依存追加なし、厳密B-repを近似に黙って置換しない。
- 関連 [#122](https://github.com/07egta/NODES/pull/122) はビューポート選択の深度。重複変更しない。検索で専用Make2Dのopen PRは見つからなかったが検索網羅性は未保証。

## 比較資料（公開操作仕様のみ）

- [Rhino 8 Make2D](https://docs.mcneel.com/rhino/8/help/en-us/commands/make2d.htm): 投影、輪郭、接線、隠線、元オブジェクト別、第一/第三角法。Rhino 8 の仕様であり Rhino 9 / GH1 / GH2 一致とはしない。
- [Rhino 8 Section](https://docs.mcneel.com/rhino/8/help/en-us/commands/section.htm): 平面との交差、閉じた断面とハッチを区別する。
- [Rhino 8 ClippingDrawings](https://docs.mcneel.com/rhino/8/help/en-us/commands/updateclippingdrawings.htm): 断面と背景投影、入力更新と関連付け。
- [Rhino 8 Hatch](https://docs.mcneel.com/rhino/8/help/en-us/commands/hatch.htm): 閉境界と穴を含む平面パターン。

## 方針と検証

正投影のXY座標と視線方向深度を f64 で計算。候補辺を三角形の共有関係・法線角・視線向きから選択し、投影三角形の3半平面と線形深度差で区間をクリップし、隠れる区間の和集合と補集合を取る。ピクセルサンプリングではない。上限、退化、キャンセル、許容差を明示。単一出力の既存グラフ契約に従い可視/隠線は設定で切り替え、元のメッシュ接続を維持する。保存形式変更なし。

次に斜断面、ハッチ、透視投影、複数形状の隠線処理、精密B-rep輪郭、元の稜線の永続参照を順次検討。今回は完全Make2D宣言をしない。

環境制約: このチャットのコンテナは GitHub DNS と Rust/Cargo が使えない。GitHub APIで保存、GitHub Actionsの品質ゲートを利用。実GUI・計測・テストは実際の結果が取得されるまで未検証。サブエージェントなし。AI生成: ChatGPT。
