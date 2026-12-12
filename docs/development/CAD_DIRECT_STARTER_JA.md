# 通常CAD 入門作例「段違いブロック」 — 公開前準備（BLOCKED）

> **これは現行 main で操作できる完成作例ではありません。** 2026-12-09 JST、`ce63f51c848f4d91eea199396165a292f2e11f2d` のソース監査により、通常CADモードと独立オブジェクトの直接作図・編集・保存を一貫して実行できる状態を確認できませんでした。以下の形状・手順は統合後の教材候補と検証契約です。存在しないコマンド、メニュー、実ファイル、実機結果を案内しません。

## 1. 現行 main で実際に確認した範囲

| 操作 | 現行 main の状態 | 根拠 |
| --- | --- | --- |
| ワークスペース切替 | 12種類のレイアウト/用途。独立CADモードなし | [app.rs:123–176](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L123-L176) |
| 3Dプレビュー、形状選択 | 実装あり。ただし評価結果のノードIDに対応する選択 | [viewport.rs:53–82](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/viewport.rs#L53-L82)、[app.rs:1459–1475](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L1459-L1475) |
| Rhino風の直接作図・変換 | 独立CADとして未統合。コマンド検索に直接Box/Move/Rotateの項目なし | [command_palette.rs:27–58](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/command_palette.rs#L27-L58)、[lib.rs](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/lib.rs) |
| 作品保存 | .morph の Project はグラフ・表示・操作盤を保存。独立CADシーンを持たない | [persistence.rs:26–44](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/persistence.rs#L26-L44)、[app.rs:788–822](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L788-L822) |
| Bake | 「値として固定」はノード自身の保存データ。Rhinoの独立オブジェクトへのBakeと同一ではない | [baked.rs:1–14](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/baked.rs#L1-L14) |

既存の操作ガイド（[USER_GUIDE_JA.md](../USER_GUIDE_JA.md)）のプレビュー回転、ズーム、全体表示、保存は現在のノード作品に対して使えます。通常CADを学ぶために、ノードを裏で生成したり、既存作例をCAD作品と称して配布したりしません。現時点では本教材の手順を開始せず、統合を待ってください。

## 2. 完成形の設計（統合後の教材候補）

Rhino利用者が Box / 選択 / Move / Rotate / Save の概念を順番に理解できる、2個の独立した直方体です。コマンド名はRhinoとの概念対応であり、NODESで入力可能な文字列を意味しません。穴、Boolean、フィレット、Gumball、レイヤー、寸法拘束は要求しません。

- 台座：世界XYZの (0,0,0) から (60,40,8) mm。60 × 40 × 8 mm。
- 上段：世界XYZの (10,10,8) から (30,22,28) mm。20 × 12 × 20 mm。
- 上段だけを +X に25 mm移動し、その後、移動後の角 (35,10,8) を通る +Z 軸まわりに右手系で +90° 回転。
- 完成時は2個の独立物体が面で接するだけで、一体化したソリッドとは主張しない。台座の体積19,200 mm³、上段4,800 mm³は変換前後で不変。全体包囲箱は 60 × 40 × 28 mm。3Dプリント用完成品ではありません。

## 3. 日本語の実習手順案（実機未実行）

以下は統合後に実際の日本語UIラベルと入力方式を照合して確定する手順です。すべて未実行。各操作が利用可能と確認できなければそこで停止します。

| 順番 | 学ぶこと（Rhinoの概念） | 操作意図と確認ポイント |
| --- | --- | --- |
| 1 | New / 通常CAD | 新規の通常CAD文書。グラフを編集しない。独立物体0、ノード0。旧作品は上書きしない。 |
| 2 | Box | 台座と上段を上記座標で直接作る。独立物体2、ノード0。各包囲箱と寸法を確認。 |
| 3 | Select | 上段だけを選ぶ。台座を選択しない。選択対象が独立オブジェクトであることを確認。 |
| 4 | Move | 上段だけを (25,0,0) 移動。範囲 X=35..55, Y=10..22, Z=8..28。台座不変、2物体のまま。 |
| 5 | Rotate | 上段だけを指定の軸・角度で回転。範囲 X=23..35, Y=10..30, Z=8..28。体積・物体数・台座が不変。 |
| 6 | Save / Open | 別名 stepped-blocks.morph（候補）で保存し、閉じて再度開く。2物体、各寸法と世界座標、台座不変、ノード0を確認。選択状態の永続化は要求しない。 |

入力UIが対応しない操作をノードで代用して完了扱いしない。回転角の符号、座標系、保存拡張子は実際の統合版の仕様に従って検証し、必要なら教材を修正する。表示だけで寸法一致を断定せず、利用可能な形状検査または保存再読込後の値を照合する。保存に失敗した場合は原本の上書きを避ける。

## 4. 既存PRと責任分界

取得時点ですべて open / Draft / merged=false。

- [#1128](https://github.com/07egta/NODES/pull/1128)（`50d699bd93458db5ba3a139f1dc3dcf7feff859d`）：通常CADワークスペース。変更3ファイル（app.rs / app/cad_workspace.rs / 専用文書）。
- [#1134](https://github.com/07egta/NODES/pull/1134)（`99aa98472eab0354d94b3a14da100149f8d5b67a`）：独立シーン、永続ID、配置、保存。7ファイル、既存persistence等を担当。
- [#1106](https://github.com/07egta/NODES/pull/1106)（`243369a0e4d61282fd1090e0f62daaa1196d6d43`）：段階的コマンド。グラフベースの経路だけを独立CADと取り違えない。
- [#1133](https://github.com/07egta/NODES/pull/1133)（`5b4299eb22932dde0de4a59d30713fb66f1e5d05`）：直接作成アダプター。4ファイル。GUI接続が必要。
- [#1137](https://github.com/07egta/NODES/pull/1137)（`0caa7d1e3c7871b680a73eaaf6f4053b95d1d710`）：直接編集アダプター。5ファイル。GUI・履歴・シーン統合が必要。
- [#1174](https://github.com/07egta/NODES/pull/1174)（`6d5643408b1cf521e0f9c06b1c887e1847f94683`）：CAD/ノード/AI E2Eの証拠ゲートとWindows QA。5ファイル。既存検証基盤を再利用し、新しいランナー・CI・証拠形式は追加しない。

検索語 CAD sample / CAD tutorial / node-free / sample / CAD beginner / CAD runbook 等でopen PRを確認。上記担当の実装、E2Eゲートと競合させず、本PRは初心者向け教材候補と独立した解析期待値のみ。検索は全PRの完全監査ではない。

## 5. 検証記録と完成条件

解析値は [stepped-blocks.expected.json](../../tests/fixtures/cad-direct-starter/stepped-blocks.expected.json) に格納。これは教材用の期待値JSONであって、NODESで開ける作品ファイルではありません。8頂点を整数座標で独立に移動・90°回転して軸別最小最大を再計算し、上段の全64順序付き頂点対の距離二乗が変換前後で一致することを確認（合格）。NODES実行やGUI検証の代替ではありません。

- ソース監査：実施。基準SHAの通常CAD機能が欠けているため教材実行は blocked。
- main の push Check #48285624337：取得時 pending。旧SHAの成功は流用しない。
- NODES GUI・Windows実機、形状選択と変換、実際の保存・再読込：未実行。
- ネイティブサンプル作品：未生成。偽の .morph を追加しない。
- PR headのCI：PR本文で別途確認する。文書差分のCI成功だけでは教材の動作証明にならない。

**再開条件**：通常CADモード、独立オブジェクト、直接作成・編集・選択・保存が main に統合されたことを最新SHAの実装で確認する。新規文書から手順1〜6を実際に実行し、#1174 の既存証拠ゲートと整合する実機記録、対象SHA、実際のGUI操作名、保存作品、再読込した形状検査結果を残す。すべて確認するまで公開用ガイドへリンクせず、Draftを維持する。mainへのマージ、Issue自動クローズは禁止。

