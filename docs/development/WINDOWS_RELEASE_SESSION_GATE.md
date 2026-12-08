# Windows 完成版の最小リリース合格基準 / Release session gate

基準 main: `b6e148016e1a7a6c5827b76f21647addb8bc2685` (2026-12-08)。本書は公開判定の最小ゲートであり、実装の完成宣言・PR 統合順序・署名/インストーラー仕様ではない。未統合 Draft、過去の SHA、CLI の成功を対話 GUI の成功に数えない。

## 実行対象と判定

公開候補の ZIP を信頼済み GitHub Actions から取得し、既存の release_archive 検証を用いて source SHA、ZIP SHA256、BUILD-INFO、NODES.exe と nodes-cli.exe の SHA256 を記録する。実行する二つの exe は同じ検証済み package から取得する。CI の source SHA と実 checkout/tree、公開予定 artifact の一致を確認する。別 SHA は再試験。Windows 11 x64 の標準ユーザー、一般的な Intel 内蔵 GPU（機種/ドライバー記録）、日本語・空白を含むテスト作業先、空の専用プロファイルを使う。実作品ではなく破棄可能な QA 用作品だけを使用。ネット切断・クリーン OS と配布条件は別の既存担当試験を参照する。

各ゲートは PASS / FAIL / BLOCKED / NOT_RUN のいずれかを記録する。機能未実装は BLOCKED、結果なしは NOT_RUN、エラー・ハング・データ破損は FAIL。全必須ゲートの同一候補 PASS、同一 SHA の必須 Check、実機証拠、別担当の配布・ライセンス等のゲートがそろうまで **HOLD**。試験を飛ばしたり過去の成功を代入したりしない。開発版 ZIP と stable 公開は異なる判定とする。

| ID / 必須 | 操作 | 合格条件・証拠 |
|---|---|---|
| R01 起動 | 展開した NODES.exe を通常起動（診断/スクリーンショット強制終了モードではない） | 30 秒以内に応答可能な GUI、クラッシュ・エラーなし。起動時刻と画面。30 秒はハング検出上限であり起動1秒という性能目標の達成ではない |
| R02 基本CAD | 空の作品で基本形状の作成、選択、寸法変更、視点回転・ズーム、Undo/Redo、取消。通常 CAD モードで独立オブジェクトを作成し 20×10×12 mm → 24×10×12 mm | 独立形状の寸法、選択と履歴が一致し操作が取消可能。ノードを生成しただけでは通常 CAD 合格にしない。main で独立 CAD が利用できなければ BLOCKED、対応機能を完成と広告しない |
| R03 ノード編集 | 別の空作品で Box (width=20, depth=10, height=12) → Output を配置・接続。width を24に変更、Undo/Redo、配線解除・再接続 | 形状と接続が一致、切断時に古い評価を正常結果扱いしない。再接続後に 24×10×12 mm。実際の GUI 操作を記録 |
| R04 保存 | R02・R03 の作品をそれぞれ別名で日本語・空白を含む .morph へ保存し、元作品を保持。保存ダイアログを取消し、誤った出力先でも確認 | 成功時のファイルが存在、取消・失敗で元作品や既存ファイルを破壊しない。新規ファイル・更新時刻・hash |
| R05 終了・再読込 | 保存済み作品の通常終了、再起動して両作品を開き直す | 値・配線・寸法・表示/独立オブジェクトが保持される。終了と再起動の PID/時刻、再読込画面。未保存変更は取消と破棄、保存を各別の使い捨て作品で試す |
| R06 エクスポート | R03 再読込後に Binary STL、倍率1、位置保持、分割なし、明示 Output を指定。R02 の独立 CAD も対応する STL/STEP 経路から出す | ノード箱は12三角形、24×10×12 mm、体積2880 mm³、外部の読取で確認。独立 CAD も同寸法、意図しない形状なし。出力不能は BLOCKED/FAIL。実機印刷保証ではない |
| R07 最終終了 | 編集済み保存後に GUI を通常の閉じる操作で終了。未保存変更のキャンセル後に作品保持を確認し、保存して再度終了 | 30秒以内に同じ PID が自然終了、必要な保存確認、強制 kill 不要、次回起動可能。強制終了は合格としない |
| R08 自動 smoke | 下記の独立テストを実行。実候補バイナリでも同じ試験を再実行 | GUI 実行ファイルの headless 入口から新規保存→CLI で再読込/編集→GUI 実行ファイルで再検査→STL の独立検証→異常編集による元作品保持。通常 GUI は R01–R07 でのみ判定 |

### 自動 smoke

`cargo test --locked --test windows_release_session_smoke -- --nocapture`

通常 Check の all-targets に含まれる新規 Rust 統合テスト。既存 workflow を変更しない。Cargo がビルドした NODES と nodes-cli の headless 入口を呼ぶため、CI の実行はその checkout のソースレベル smoke であり配布 ZIP、通常 GUI、実 GPU の合格ではない。実際の配布候補を別途検証する場合は、同じリビジョンの QA checkout で二つの環境変数を同時に指定する（両方のバイナリは同一検証済み package を使用し、事前に hash を別記）。

```powershell
$env:NODES_RELEASE_SMOKE_APP = 'C:\QA\candidate\NODES.exe'
$env:NODES_RELEASE_SMOKE_CLI = 'C:\QA\candidate\nodes-cli.exe'
try {
    cargo test --locked --test windows_release_session_smoke -- --nocapture
} finally {
    Remove-Item Env:NODES_RELEASE_SMOKE_APP,Env:NODES_RELEASE_SMOKE_CLI -ErrorAction SilentlyContinue
}
```

CLI が作成した作品を GUI で作成したと主張しない。通常 GUI で保存された R03 の作品を追加で CLI validate/evaluate/export-stl で読戻し、R06 の GUI 出力と寸法・体積を照合することは補助証拠にできる。純粋な独立 CAD 作品をノード CLI が読めない場合は別の外部 CAD reader で確認する。

### 記録用テンプレート（空欄は NOT_RUN）

- candidate source SHA / actual checkout SHA / tree / Check run URL:
- artifact ID / ZIP SHA256 / NODES.exe SHA256 / nodes-cli.exe SHA256:
- OS build / GPU・driver / DPI・解像度 / RAM / 標準ユーザー / 日時 / 担当者:
- R01: NOT_RUN; evidence:
- R02: NOT_RUN; evidence:
- R03: NOT_RUN; evidence:
- R04: NOT_RUN; evidence:
- R05: NOT_RUN; evidence:
- R06: NOT_RUN; evidence:
- R07: NOT_RUN; evidence:
- R08: NOT_RUN; evidence:
- 失敗再現手順・関連Issue/PR・未確認事項:
- 判定: HOLD（全必須 PASS と署名・配布・セキュリティ等の別ゲート確認まで）

## 境界・重複確認

- [#1103](https://github.com/07egta/NODES/pull/1103) / [#1459](https://github.com/07egta/NODES/pull/1459): PR 統合監査と queue/一覧。本書は個々の PR の採否や merge を行わない。
- [#1178](https://github.com/07egta/NODES/pull/1178): 統合 workflow と GUI screenshot。[#1174](https://github.com/07egta/NODES/pull/1174) / [#1479](https://github.com/07egta/NODES/pull/1479): 多段 CAD/AI E2E・実画面証拠。本変更は小さな公開判定と二つの配布実行ファイル間の headless セッション契約に限定、これらの harness を再実装しない。
- [#1116](https://github.com/07egta/NODES/pull/1116) / [#870](https://github.com/07egta/NODES/pull/870) / [#1446](https://github.com/07egta/NODES/pull/1446) / [#1588](https://github.com/07egta/NODES/pull/1588): 配布/起動/インストール/オフライン加算 smoke。既存担当は変更せず、配布・真のオフライン試験を再実装しない。
- main の [CLI 契約](../../CLI.md) と [既存 CLI fixture](../../../tests/cli_workflows.rs) を根拠とする。既存 CLI-only test に対し、NODES.exe の headless build-graph/validate と別の CLI の双方で保存内容の往復を確認する。独立した STL oracle は製品 reader を使わない。

基準 SHA 取得時の push Check はキャンセル済み3件と queued 1件で、成功を確認できていない。Windows 実機および公開候補の実行結果は未確認。Draft はマージせず、対象 HEAD の CI を別途記録する。
