# Ω064 — グラフデバッグ・値の可視化

- Base: main `ab17547975373da0faecff34fb2eb3cfb9d5b12a`
- Branch: `omega100/064-graph-debug-inspection`
- Status: 着手。AI生成: ChatGPT。

## 現状と担当分離

main の `diagnostics.rs`、`diagnostic_inputs.rs`、`diagnostics_ui.rs`、
`data_view.rs`、`engine.rs` を確認。#18/#20 の診断、#120 の依存経路、
#192 (CLARITY) の失敗入力検査は既存実装にある。#211 の app/canvas/theme
変更、#181 の入力制御を侵食しない。新しい evaluator、保存 schema、registry、
kernel、CLI schema は導入しない。SolidCraft の変更や再利用は今回の範囲外。

残る実装課題: 成功したノードの入力調査、無効化由来の空出力と正常な空ツリーの
区別、未計算の表示、原因を断定しない修正候補。既存の入力検査を一般化し、
診断の処理時間一覧から完了ノードに移動できるようにする。借用データ・既存の
枝/項目ページング・128 単位のチェック制限を維持する。

## 公開情報（2026-11-29 調査）

- https://www.rhino3d.com/jp/9/new/ — Content Viewer は Rhino 9 の GH1 側の新機能。
- https://www.rhino3d.com/jp/features/grasshopper/content-viewer/ — 特定のデータや
  形状を他の表示物から分離して確認するという目的を参考にする。
- https://discourse.mcneel.com/t/rhino-beta-feature-content-viewer-in-grasshopper-1/219586
  — 2026-06-03 の GH1 ベータ紹介。当時は他の表示物・元の preview 設定に依存する
  制約も記載。現行版での解消は未確認。
- https://www.rhino3d.com/stories/grasshopper-2/ — GH2 の並列評価、キャンセル、
  メタデータを説明。GH1 と別の設計である。
- https://www.rhino3d.com/docs/grasshopper2/specs/ — 公式一覧1419項目。
  Content Viewer という名前の項目は本文検索では確認できない。GH2 との名称・
  互換性は断定しない。
- https://developer.rhino3d.com/guides/grasshopper/ — 公開のデータ構造・型・
  ツリー照合のガイド。コードや素材は採用しない。

比較は「入力/出力を選択し、実データを他のデータから区別して調査できるか」
という機能単位のみ。Rhino 9/GH1/GH2 実機、独立 oracle、速度比較なし。

## 検証と制約

対象は欠損、型不一致、空枝、無効化、キャンセルを区別する固定グラフと
synthetic snapshot。外部ファイルの欠損と無効 geometry の構造化 provenance は
別課題。ローカル shell は cargo/rustc/rustfmt がなく GitHub の DNS 解決も失敗。
CI と実 GUI 確認前は draft のままにする。
