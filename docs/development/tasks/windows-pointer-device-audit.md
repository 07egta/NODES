# Windows ポインターデバイス基本操作の比較・実機検証手順 (#672)

**Draft 専用。main へのマージ・自動マージは行わない。**
監査開始・ブランチ作成時 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`。
この PR は操作の到達性を評価する手順と再現データのみ。入力処理、座標変換、IME、キーボード、ジェスチャー認識、選択、履歴、描画、設定実装を変更しない。

## 1. main の静的調査

3 種類のプリセットはデバイス自動判別ではなく共通設定値。操作表と実際の呼出し経路を分ける。
参照先はすべて監査開始 SHA に固定した。実機で発生する Windows / ドライバー / winit / egui のイベント列は未観測。

|操作|トラックパッド設定|マウス設定|根拠・制約|
|---|---|---|---|
|キャンバス・選択/ノードドラッグ|1 本指タップ/押してドラッグ（primary が届く場合）|左クリック/ドラッグ|共通 primary 経路|
|キャンバス・移動|2 本指スクロール（縦横）、Space＋左ドラッグ|中ボタンドラッグ、Space＋左ドラッグ|スクロールと中ボタンは別経路|
|キャンバス・拡大縮小|ピンチ（zoom_delta が届く場合）、Ctrl＋スクロールは要確認|ホイール|現行 main は Ctrl 時に pinch 経路をスキップ|
|キャンバス・空白/ノード右クリック|2 本指タップ、右下クリック等（Windows が secondary として配信する場合）|静止右クリック|空白とノードヘッダーの別メニュー。メニュー表示と実行を区別|
|3D 回転|左ドラッグ|中ボタンまたは左ドラッグ|共通 drag_action|
|3D 移動|2 本指スクロール、Shift＋左ドラッグ|Shift＋中ボタン、右ドラッグ|水平のみのスクロールに静的な懸念|
|3D 拡大縮小|ピンチ、Ctrl＋縦スクロール|ホイール|Ctrl＋縦は画面中心、通常ホイール/ピンチはポインター基準の経路|
|3D 右クリック|オブジェクトコンテキストメニューを現行 main の契約としない|同左、右ドラッグは移動|#1883 は未マージ|

根拠：
- [操作表・設定・drag_action/scroll_action](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/ui_polish.rs#L706-L861)。
- [キャンバスのスクロール、ピンチ](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L1060-L1087)、[中ボタン移動](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L1150-L1163)、[空白の右クリックメニュー](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L1215-L1239)、[ノードのドラッグ・メニュー](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/canvas.rs#L1754-L1825)。
- [3D スクロールとピンチ](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/viewport.rs#L758-L783)、[ドラッグ割当](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/viewport.rs#L888-L909)、[wheel_zoom の入力判定](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/viewport.rs#L1465-L1503)。
- [既存割当テスト](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/ui_polish.rs#L1486-L1562)、[既存 3D modified wheel / pinch テスト](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/viewport.rs#L3653-L3694)。今回は追加実装ではなく、既存テストと物理操作の境界を確認する。

### 静的に要確認の 2 件

1. C08: 操作表は Trackpad の Ctrl＋スクロールを拡大とするが、キャンバスは通常 smooth_scroll_delta と zoom_delta を別に読む。Ctrl/command 保持中は後者を利用しない。OS が通常スクロールではなくズーム信号を渡す場合は届かない可能性。#1631/#1634 の統合と実機確認を待つ。
2. V06: 3D の通常スクロールは wheel_zoom が縦成分の絶対値 > 0.01 を満たして初めて Pan に進む。純水平入力は経路に入らない。対角・縦を対照にし、純水平が実際に送られたか不明なら未確認とする。#1161 と重複修正しない。

## 2. 再現 fixture と環境

[windows-pointer-device-fixture.json](windows-pointer-device-fixture.json) は 30 ケース（canvas 14、viewport 10、境界・設定切替 6）。
プロジェクトは現行 main に既にある [examples/03.morph](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/examples/03.morph) を固定して再利用（blob: `4009faf2c45de2d840c5c0ab4b7e6776471f6a8d`）。星形→押し出し→ねじり→出力の 4 ノード、3 接続、出力ノード ID 3 の非対称な視覚的手掛かりを持つ作品。別の codec や入力生成器は不要。プロジェクトを変更せずコピーして使用する。
JSON は人が実行する物理操作の試験データであり、OS 入力を自動注入するプログラムではない。

1. Windows 10/11 の実機ノート（Precision Touchpad を優先）とホイール付き外付けマウス。OS build、ドライバー、デバイス型番、表示倍率、ウィンドウ寸法、NODES バージョン/実際の Git SHA を記録。Windows のタッチパッド設定でタップ・2 本指スクロール・ピンチ・2 本指の右クリック等、利用可能な設定とスクロール方向を記録する。設定項目がない場合は unsupported とし、代替手段を別に評価する。
2. 専用の Windows テストユーザーを使い、通常利用中の作品・設定・復旧データを上書きしない。候補を checkout してビルドする（別の SHA のバイナリでは合格にしない）。PowerShell の例：

   ```powershell
   git rev-parse HEAD
   git hash-object examples/03.morph
   cargo build --locked --bin NODES
   if ($LASTEXITCODE -ne 0) { throw "Build failed" }
   $dir = Join-Path $env:TEMP ("nodes-input-audit-" + [guid]::NewGuid())
   New-Item -ItemType Directory -Path $dir | Out-Null
   Copy-Item examples/03.morph (Join-Path $dir "input-audit.morph")
   Get-FileHash (Join-Path $dir "input-audit.morph") -Algorithm SHA256
   Start-Process -FilePath ".\target\debug\NODES.exe" -ArgumentList ('"' + (Join-Path $dir "input-audit.morph") + '"') -Wait
   ```

   git hash-object は Git の改行設定次第で worktree の値が異なる可能性があるため、`git rev-parse HEAD:examples/03.morph` も照合する。上記起動時に復旧ダイアログが出たら、専用テストユーザーの状態を確認し、別作品のまま進めない。起動時の引数仕様は [startup.rs](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/startup.rs#L21-L60)。
3. 操作プリセットを切替できる場合は UI から選択し、表示された設定を記録する。UI から選べない場合も勝手に対応済みとはしない。テストユーザーでアプリ終了後、[設定ファイルの場所](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/ui_polish.rs#L693-L704) `%LOCALAPPDATA%\NODES\settings.txt` をバックアップし、既存の他の設定を残して `navigation_preset=trackpad` / `mouse` / `standard` を一行だけ設定、再起動する。起動時の読み込みは [app.rs](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/app.rs#L400-L412)。設定 UI の到達性は実機未検証。元設定は試験後復元する。
4. 表示倍率 100% と 125% を別セッションにし、キャンバスと 3D の両方が見えるサイズを固定。3D 自動回転を停止し、評価完了を待って形状を確認。初期作品・ポインター対象（空白、ID 0 のヘッダー、サイドバー、3D の空白）を確認し、各試行の前にコピーを再読込して必要ならビューをフィット。ノードが見えない場合はレイアウトを記録してから実行、対象が不明なら blocked。実機の表示倍率を変えるだけで座標変換を試験・変更したとは主張しない。
5. JSON の各 action を指定プリセット・デバイスで 3 回、正逆入力・代替ジェスチャーがある場合は別 trial_variant として繰り返す。主/副クリックを混同しない。スクロール試行は慣性が止まるまで待ち、意図しないノード移動・選択・グラフ変更を記録。右クリックは押した位置で静止してから離し、メニューの表示・選択・閉じることを別々に記録する。右ドラッグは別の試行。入力が途切れた場合は条件を残す。
6. C03/C04 の移動試験だけはグラフの位置変更を期待する。コピーを別名保存して前後の graph.nodes、inputs、params、preview を比較し、位置以外の差を失敗候補とする。その他の試行はグラフのデータ（選択・ビュー状態は別扱い）が変化しないことを確認する。保存/比較できなければグラフ保全は未確認。C13/C14 は選択コマンドのみ使用し、削除/複製/変更を選ばない。
7. 物理デバイスの比較: C01/C02、C03/C04、C05/C10、C07/C09、C11/C12、C13/C14、V01/V02、V03/V04、V07/V09 を対応する操作目的のペアとして評価。ジェスチャーが異なっても同じ目的に到達できれば比較可能。X01〜X06 は同じデバイスでもプリセットが結果を変えることと入力領域の分離を確認する。

## 3. 結果と証跡

fixture の receipt_template を試行ごとに複製し、case_id、trial_variant、run_number、tested_sha、環境、期待、観測、status、ローカル証跡（画面録画/前後画像の相対パスなど）を記録。画面画像のみで純水平ジェスチャーのイベント内容を断定しない。機密の作品や個人情報を含む画面は公開しない。

- pass: 指定機器で期待に一致し副作用なし。観測と SHA が必須。negative-control は記載の期待どおりなら pass、unsupported の意味ではない。
- fail: 試行を実行できたが期待と異なる。再現率（例 2/3）、どの操作で失敗したかを記録。
- blocked: 起動、対象、計測などの前提が満たせない。
- unsupported: 物理機器/OS がそのジェスチャーを提供しないと確認できた場合。未試験の代替操作と区別する。
- not_run: 実施していない。または入力信号/実行条件が不明で結果を確定できない。

3 回の一部に失敗があれば全体を pass としない。異なるデバイス・倍率・プリセットの結果を流用しない。結果は各ケースの記録に加え pass/fail/blocked/unsupported/not_run の件数（分母も明示）で集計する。合格率の算出に未実行を成功として含めない。

## 4. 今回の検証・既存 PR との境界

- 開始 main のソース確認済み。30 ケースの ID、列挙値、全 physical_status=not_run、既存 fixture の JSON 構造、4 ID・3 接続・preview と blob SHA の一致を JavaScript で検査済み（実行時 GUI、Rust、OS のテストではない）。
- Linux 実行環境は cargo/rustc 未導入、GitHub 直接 clone は DNS 解決失敗。Windows の実機、マウス、タッチパッド、スクリーンショット、ドライバー信号は利用不可。現時点では全 30 ケースの物理試験を **未実施** とし、動作合格 0 件ではなく、合否判定 0 件と扱う。
- 既存テストの再実行例（実行環境でのみ）: `cargo test --locked --bin NODES nav_presets_map_drags_and_scrolls`、`cargo test --locked --bin NODES nav_preset_round_trips_through_settings_keys`、`cargo test --locked --bin NODES viewport_ctrl_`、`cargo test --locked --bin NODES viewport_explicit_pinch_is_not_treated_as_a_modified_wheel`。これらはプリセット・egui の経路の補助確認であり、物理入力の合格ではない。
- #1631 / #1634: canvas zoom routing・アンカー修正、#1964: pan 境界、#997: 捕捉ドラッグ、#1161: 3D touch/水平 pan、#1660: pen/touch cancel、#1851: ワイヤー右クリック、#1866 / #1883: CAD 関連メニュー、#2031: compact UI 到達性。いずれも別の未マージ候補として扱い、今回はそれらの実装や fixture を変更しない。#672 は閉じない。
- この PR は文書とデータのみのため、専用 CI ワークフローを追加しない。候補 head の Actions 状況は PR に記録する。CI 成功と Windows の物理操作成功を分離する。
