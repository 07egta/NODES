# ローカルLLM設定・通信取消の受入fixture（製品未統合）

基準main: `ce63f51c848f4d91eea199396165a292f2e11f2d` (2026-12-09 JST)。製品側の結果は **BLOCKED / NOT RUN**。

## 現状と分担

- 基準mainの完全なgit tree (2,266 entries、truncated=false)、Cargo.toml、src/lib.rs、src/app.rs、src/bin/nodes-cli.rs、src/remote_nodes.rs、docs/GRAPH_INTEROPERABILITY.mdを確認。直接LLMへHTTP接続する既存provider、接続先/モデル設定、通信取消APIは確認できない。Graph API v1はオフラインJSON操作、RemoteSend/Receiveは同一グラフ内の値伝達、GUI/CLI評価の取消はLLM通信取消とは別物。
- #945 は未統合のprovider中立計画層。#1112/#1899/#1889 は外部AIクライアント設定・接続先表示・回復UI、#1467 は外部クライアントfixture。#1040 はOpenCode等経由のローカルLLMも対象とするが、これらをmainの直接providerとして扱わない。
- #1568 の既存HTTP fixtureはモデル一覧・正常/異常応答・タイムアウト・接続拒否を担当する。head a31eabe9b0db3b816c9be0aec85ace1e36033b18 は基準mainより157 commits behind、4 ahead。専用CI [48026574585](https://github.com/07egta/NODES/actions/runs/48026574585) のLinuxは成功、Windowsは test_unreachable で TimeoutError (ConnectionRefusedErrorを期待) のため失敗。他11件成功。通常Check [48026574732](https://github.com/07egta/NODES/actions/runs/48026574732) は成功だが、mock専用Windows失敗を相殺せず、製品LLMの成功も証明しない。
- このPRでは #1568 のサーバーや既存PRを編集せず、設定変更の受入ケースと、明示的なsocket shutdownをタイムアウトと区別する専用の観測自己テストを追加する。製品provider、GUI、MCP、保存、依存、既存CIは変更しない。

## fixtureと期待値

`tests/fixtures/local-llm-settings/scenarios.json` は受入データであり、実在するNODES設定キー/形式の仕様ではない。アドレスはOS割当のIPv4 loopback portのみ、架空モデル・架空入力のみ。実設定・環境変数・ユーザーファイル・資格情報は読み取らない。#1568のnormal/refusedケースを利用する将来の試験では、2つの独立peerの受信記録を照合し、外部fallbackがないことを検証する。

| ケース | 将来の製品受入条件 | 現在 |
|---|---|---|
| endpoint-switch | AからBへ変更し、それぞれの要求が選択したpeerだけに到達 | BLOCKED |
| model-switch | 小→大へ変更し、送信modelが選択と一致 | BLOCKED |
| unknown-model | 失敗表示、別モデル/接続先へ自動変更しない | BLOCKED |
| connection-failure | 拒否または有限時間のtimeout、設定/作品保持 | BLOCKED |
| cancel-before-headers | 要求受信を同期点に明示取消、未完了・作品不変 | BLOCKED |
| cancel-after-delta | 途中応答を確認して明示取消、完了扱いしない・作品不変 | BLOCKED |
| no-cancel-control | 観測timeoutを明示取消と混同しない | 観測自己テストのみ |

## ローカル再現

```sh
python scripts/test_local_llm_settings_cancellation.py
```

Python標準ライブラリの開発補助だけを使用。既存#1568と同様、Rustで新しいHTTP providerや依存を作らずに小さなloopback観測を行うための選択で、配布物/アプリにPythonを必須化しない。実行中に内部のHTTPServerが127.0.0.1:0をbind、合成JSONだけを使って1件の要求を処理する。外部HTTP、DNS名、プロキシ、APIキー、実作品、実モデルは使用しない。Authorization/Proxy-Authorizationがある要求は内容を記録せず拒否し、HTTPログを抑制する。ユーザーの実クライアントに接続するモードは提供しない。

自己テストは (1) 設定fixtureの構造/未検証状態、(2) ヘッダ前にrequestを受信してからshutdown、(3) 実際に受信した部分SSE後にshutdown、(4) shutdownしない対照でtimeoutを観測する。観測peerはEOF/resetをdisconnect、timeoutを別状態として返す。OSが接続を閉じたことのみ示し、モデル側推論停止、製品の取消UI/結果破棄/グラフ不変、HTTP互換全体を証明しない。タイムアウトは試験上の上限で製品性能基準ではない。

## 証拠

- Linux / Python 3.13.5: 初回4/4合格 (0.206 s)、追加10反復40/40合格。3つのtransport観測 + 1つのデータ検証であり、7件の製品試験を実行したとは記載しない。
- ローカルでテストしたscript blob f6977610b884e54a2b686fa39524d31fa1f6a85c、JSON blob 951909a0e8a94d276dc8afbc6950b089e9a427bb。最終headで同一blobを照合する。Rust/Cargoはローカルにない。
- 専用CIはLinux/WindowsでPR headをcheckoutしてSHAを照合後、上記自己テストのみ実行。通常Checkは別扱い。最新CI状態はPR本文参照。
- 実装されたproviderの正式設定スキーマ、接続先/モデル選択、失敗/取消APIがmainに統合された時点で、実製品経路へ同じ受入ケースを適用する。#1568 Windows失敗は親PR担当へ引き継ぎ、実モデル/外部サービスは今回の範囲外。mainへマージしない。
