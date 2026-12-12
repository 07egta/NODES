# Windows: トラックパッド / マウス実機比較手順（2026-12-09）

**検証状態: 固定 main の静的確認のみ。Windows 実機、物理入力、ドライバによるイベント変換は未検証。**
この文書と [29 ケースの JSON fixture](windows-pointer-device-fixture-20261209.json) は再現手順・観測票であり、自動 GUI テストの合格記録ではない。入力処理、座標変換、IME、キーボード基盤には変更を加えない。

## 固定条件

- 開始時 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`（[commit](https://github.com/07egta/NODES/commit/ce63f51c848f4d91eea199396165a292f2e11f2d)）。
- 使用作品: [examples/01.morph](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/examples/01.morph)。花器 0 → ねじり 1 → 出力 2。既存例をコピーし、元ファイルは上書きしない。
- Windows 11 の一般的なノート PC（Precision Touchpad を優先、非対応機はその旨記録）と、同一 PC の USB/Bluetooth 3 ボタンホイールマウス。OS ビルド、機種、ドライバ、設定、解像度、DPI、NODES の実行バイナリの出所と SHA を記録する。
- Windows 設定のタッチパッドでスクロール、ピンチ、2 本指タップによる右クリックが有効か確認。設定名は OS/機種により異なる。下部右側のクリックは利用可能な機種のみ。3/4 本指の OS ジェスチャーを NODES の機能とはみなさない。個人情報を含まないスクリーンショットのみ記録。
- NODES のビュー設定 **操作** → 「マウス（中ボタン中心）」または「トラックパッド」を明示選択。既定の「NODES 標準」は対照実験用。OS の入力機器とアプリのプリセットは独立。
- 最大化、100% 表示を基準とし、必要なら同じ条件で 125/150% も別記録にする（DPI の実測はこの PR では行わない）。自動回転を停止し、評価完了後に開始。両デバイスで同じウィンドウサイズ、プロジェクト、初期の全体表示・ビュー角度を使用。
- 毎ケース開始前に未変更のコピーを開き直し、キャンバスと 3D を全体表示にする。各入力は空白領域や指定ノード上で単独実施し、別の操作と混ぜない。スクロールは上下それぞれ 3 回程度（速度やピクセル量は同一でなくてよい）。ジェスチャー後は慣性が止まってから結果を記録する。

## プリセットの比較（ソース上の期待）

| 基本操作 | Mouse | Trackpad |
| --- | --- | --- |
| ノード選択/移動 | 左クリック / 左ドラッグ | 1 本指クリック / 押しながらドラッグ |
| キャンバス移動 | 中ボタンドラッグ | 2 本指スクロール |
| キャンバス拡縮 | ホイール | ピンチ / Ctrl+スクロール（後者の実イベントは要確認） |
| 3D 回転 | 中ボタンまたは左ドラッグ | 左ドラッグ |
| 3D 移動 | Shift+中ボタン、右ドラッグ | 2 本指スクロール、Shift+左ドラッグ |
| 3D 拡縮 | ホイール | ピンチ / Ctrl+スクロール |
| キャンバスの右クリックメニュー | 右ボタン | OS の secondary click に変換される 2 本指タップ等 |
| キャンバス移動の代替 | Space+左ドラッグ | Space+左ドラッグ |

「NODES 標準」では 3D 左ドラッグが回転、中ドラッグと Shift+左ドラッグが移動。修飾なしスクロールは拡縮。Mouse の 3D 右ドラッグは移動であり、3D 右クリックメニューの存在は保証しない。

ソース: [ui_polish.rs:736–860](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/ui_polish.rs#L736-L860)、[canvas.rs:1060–1085](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L1060-L1085)、[canvas.rs:1150–1160](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L1150-L1160)、[viewport.rs:758–782](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/viewport.rs#L758-L782)、[viewport.rs:890–909](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/viewport.rs#L890-L909)。

## 検証で見つけた注意点（静的解析）

1. キャンバスは Trackpad の通常スクロールで x/y 両方を加算する。一方、3D は `wheel_zoom` の入口で通常スクロールの y 成分に 0.01 の閾値を置き、Some の場合だけ x/y のパンを呼ぶ。したがって y=0 の純水平入力は 3D パンに届かない（[viewport.rs:1463–1501](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/viewport.rs#L1463-L1501)）。斜めスクロールや実デバイスのイベント生成を考慮し、V06 に独立記録する。純水平が動かないなら動作制限として報告し、合格扱いで隠さない。
2. 3D の Ctrl+縦ホイールはイベントの修飾キーと単位を参照して中心拡縮し、ピンチとの二重処理を避ける。一方キャンバスはフレームの command と smooth_scroll_delta を読む。Windows のピンチがどの egui イベントになるかは未観測。C07/C08/V09/V10 を独立させ、実機差を明示する。
3. 空白・見出し・通常入力ポートで secondary click/context_menu を使う（[canvas.rs:1215–1239](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L1215-L1239)、[canvas.rs:1792–1844](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L1792-L1844)、[canvas.rs:1975–2004](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L1975-L2004)）。通常入力は切断メニューを選んだ時のみ切断する。中継点の入力には別の直接切断経路があるため、この fixture は通常の twist geometry 入力に限定する。
4. プリセットは自動デバイス識別ではない。X01/X02/X05 で切替の効果を区別する。

## 実機観測と判定

JSON の cases を順に実施。device=both は Mouse/Trackpad を別々に実行し、matching は対象デバイスに合うプリセット。before/after の画像または短い動画に加えて、ポインター位置、開いたメニュー、クリック方法、スクロール方向、移動/回転/拡縮を記録。画像だけでモデル同一性を断定しない。保存できるコピーで操作前後の graph を比較（pan/zoom 等のビュー状態は graph とは別）。C02 はねじりの position のみ変化を許容、C12 は指定入力リンクのみ除去を許容。UI が別のデータを追加する場合は観測として記録し、無断で期待値を変更しない。

- pass: 目的の操作に到達し期待動作と一致し、不要なグラフ編集がないことを証拠で確認。
- fail: 期待動作と不一致、操作不能、二重ズーム、意図しないデータ編集、別ペイン移動。V06 の既知静的制限は実機で観測した場合、制限として fail/理由を記録（ソースの説明に合致するだけでは pass としない）。
- blocked: OS ジェスチャー設定、入力ドライバ、起動不能、証拠不足などで判定不能。not_applicable: 対象機器が対応しない代替クリック等のケースのみ、理由必須。not_run: 未実行。
- 全ケースの物理 status は初期値 not_run。実機で得た結果のみ physical_receipts に追記し、ケース ID と device、preset、実行 SHA、環境、操作、証拠、観測、判定、理由を記載。ケースの期待記述自体は変更しない。別 SHA の結果は混同しない。

可能なら成功例・失敗例を各 1 本以上残す。マウスとトラックパッドのピクセル量や速度は比較指標とせず、同じ目的の到達性を比べる。

## 今回の実施結果

| 項目 | 結果 |
| --- | --- |
| 固定 main のソース読取 | 完了 |
| プリセット、イベント経路の静的確認 | 7 個のソースパターン照合一致（x/y パン、secondary menu、port menu、3D y gate、pinch guard、mouse secondary pan、plain trackpad pan） |
| fixture JSON | 29 ID の一意性、期待/参照の存在、初期値 not_run、空の実機 receipt、既存例のノード ID と 2 本の接続を確認。JSON をコミットから読み戻し、参照範囲 38 件がソース内にあることも確認 |
| Windows 上の NODES 操作・物理入力 | **未実施** |
| Rust コンパイル・既存 egui 回帰のローカル実行 | 未実施 |
| CI | PR 本文の head SHA と Check run を参照。CI によるビルド/自動テストは Windows の物理トラックパッド操作証明ではない |

既存の `nav_presets_map_drags_and_scrolls`、`viewport_ctrl_horizontal_wheel_does_not_zoom`、`viewport_ctrl_vertical_wheel_survives_modifiers_clearing_in_same_frame` 等を確認したが、今回のローカル実行結果とは扱わない。

## 既存 PR との分離

調査時点で #1161（3D タッチ入力）、#1631/#1634（キャンバスズーム）、#1964（キャンバス境界モデル）、#1660（ペン/タッチ取消）、#1507（選択境界）、#617（3D release pick）、#1479（Windows GUI capture）、#1851（ワイヤ右クリック）、#1866/#1883（新しい右クリック機能）等が open 検索に現れた。特に #1161、#1631、#1634、#1964、#1660、#1507、#617、#1479 の変更ファイルを取得し、今回の独立した docs/qa の 2 ファイルと一致しないことを確認。既存の座標変換や入力実装を取り込まず、競合する修正提案は行わない。検索範囲に現れない PR が存在する可能性はあるので、新しい PR は Draft のままレビューする。
