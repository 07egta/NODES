# ローカルLLM HTTP provider 監査（未統合）

基準 main: `29305e2b9b9015ac1143966cab004438eed03623` (2026-12-08 JST).

## 監査結果

- main の git tree（2,221 entries）、Cargo.toml、src/bin/nodes-cli.rs、src/remote_nodes.rs、GRAPH_INTEROPERABILITY.md を確認。CLI はオフライン Graph API の入出力であり、RemoteSend/Receive は同一グラフの無線入力。直接の OpenAI 互換 HTTP クライアントは確認できない。
- #945 は未統合の `PlanProvider::generate(&mut self, context_json: &str) -> Result<Vec<u8>, String>`。その仕様書は transport、timeout、cancel を adapter の責任と明示している。HTTP provider が既存という前提は成立しない。
- #1112 は外部クライアント設定・診断、#1162 は MCP、#1467 は外部クライアント接続 fixture。実差分のファイル名を確認し、変更しない。#1040 は外部クライアント経由のローカルLLM利用も選択肢とする。
- 本PRは開発用の独立した loopback HTTP fixture とその自己検証に限定する。製品コード・依存・MCP・AIグラフ生成・外部サービス課金・資格情報保存は変更しない。製品実装が存在しないため provider の合格判定は **BLOCKED / NOT RUN**。実モデルも未確認。

## 再現方法

Python 3.11+ の標準ライブラリのみを使用する開発用通信fixture。Rustの製品実装と
配布物にPython依存を追加しない。HTTPモックは標準ライブラリで簡単に起動でき、
Rustで独自HTTPサーバーやクライアントを再実装する必要がないため、この補助用途に限定する。

```sh
python scripts/local_llm_http_fixture.py
python scripts/local_llm_http_fixture.py --serve normal
python scripts/local_llm_http_fixture.py --serve stream
python scripts/local_llm_http_fixture.py --serve cancel-stream
```

`--serve CASE` は IPv4 127.0.0.1 のOS割当ポートを使用し、stdoutへ
base_url（末尾 /v1）、case、models を1行JSONで表示する。Ctrl+Cで終了。
将来のadapterはそのURLと fixture-large を設定し、架空の短いメッセージのみ送信する。
APIキー・実作品・外部接続は不要。接続先を外部APIへ自動fallbackさせないこと。
同一ポートの事前選定による競合を避けるため refused ケースは非listenのままbindする。

| ケース（--serve） | HTTP fixture の独立期待値 | 将来の製品providerの合格条件（未実行） |
|---|---|---|
| normal | GET /v1/models: 2つの架空ID、POST /v1/chat/completions: 指定IDと「設計 fixture」 | localhostと127.0.0.1でURLを正しく組み立て、選択IDを送信し、本文を一致させる |
| normal (未知ID/不正パス) | HTTP 404; unknown_model / unknown_path | エラーを示し、モデルやサービスを勝手に変更しない |
| normal (不正要求) | 400 invalid_json / unexpected_stream | 明示的なstream設定と正しいJSON要求 |
| stream | role、2つの本文delta、stop、[DONE]、CRLF | 順序維持・UTF-8復元・完了通知、空deltaを正常処理 |
| malformed-json | HTTP 200だが構文不正JSON | 成功にしない |
| wrong-shape | HTTP 200、choices空配列 | 成功にしない |
| bad-sse | SSE途中に構文不正JSON | ストリームエラー、部分本文を完成扱いしない |
| truncated-sse | stop/[DONE]なしでEOF | 不完全応答と判定 |
| http-error | HTTP 503とfixture_unavailable | サービス障害を識別、成功扱いしない |
| timeout-headers | 応答ヘッダ前1.5秒待機 | 例: 0.25秒timeoutで有限時間内に失敗 |
| timeout-stream | 最初のroleフレーム後1.5秒待機 | 読取り停止を検出し、不完全と判定 |
| refused | 非listenのローカル予約port。接続段階で拒否またはtimeout | 接続不能を明示し、グラフ/設定を変更しない |
| cancel-stream | roleフレームの後、完了を送信せずクライアント切断（EOF/reset）を観測 | 取消後に不完全応答を成功扱いせず、操作を確定しない |

正常・異常の全14 unittest は、Pythonの参照HTTPクライアントでfixture自体の
応答・失敗を確認するもの。製品providerのテストではない。SSEのUTF-8途中で
複数writeするがTCP境界は保証されない。完全なOpenAI互換仕様、HTTPS、IPv6専用、
認証、HTTP chunked、プロキシ、全体deadline、製品側のキャンセル、再試行、トークン上限、
ツール呼出、GUI、Ollama/LM Studio等の実モデルは未検証。個別クライアントの
設定/実機検証は #1040 等に委ねる。

## 検証記録

- Linux/Python 3.13.5。GitHub取得したfixture blob
  `e4f0844a8181a43df49cbd25b06bd4edd9876cca` とローカルコピーの
  `git hash-object` の完全一致を確認。直接clone/raw取得はDNS失敗のため
  ファイルを再構成して照合した。
- 12/12自己テスト合格（0.725秒の1回）。追加で10回繰返し、120/120テスト実行が合格。
  独立プロセス `--serve normal` のモデル一覧取得も合格。
- 専用CIはLinux/Windowsの両方、PR head SHAのcheckout・一致確認・自己テスト。
  通常Checkも別に確認する。最終headでの完了状態はPR本文を参照。
- Rust/Cargoはこの実行環境に存在しない。製品providerテスト、実モデル、Windows実機、
  通常のfmt/clippy/testのローカル実行は未確認。CIの成功だけで製品対応を主張しない。
- #945 の実際のtrait宣言とコメントも確認し、transport/authentication/timeout/cancellation
  が実装側の責任であることを確認した。HTTP adapterが統合されるまでは、
  上記の製品側受入をBLOCKEDのまま維持する。mainへマージしない。

## 2026-12-09 追補（同一Draft PRの継続）

- 今回の開始時 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`。固定SHAの [Cargo.toml](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/Cargo.toml)、[src/lib.rs](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/lib.rs)、[nodes-cli.rs](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/bin/nodes-cli.rs)、[remote_nodes.rs](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/remote_nodes.rs) を再確認。候補 `src/ai_plan.rs`、`src/llm.rs`、`src/bin/nodes-ai-connect.rs` はこのSHAでは取得できず、コード検索も完全な木の列挙ではない。直接HTTP providerを確認できないため製品設定/モデル/失敗/取消は引き続き BLOCKED / NOT RUN。
- #1568 に既存fixtureがあるため新規PRは作らない。#1899 は #1431 上のMCP接続先表示で、モデル処理先は不明と明記。#945 は未統合の計画層。双方の製品コードや設定基盤は変更しない。
- 旧head `a31eabe9b0db3b816c9be0aec85ace1e36033b18` の [専用CI](https://github.com/07egta/NODES/actions/runs/48026574585) は Ubuntu 成功、Windows 失敗（`test_unreachable`、非listen予約portへの接続が ConnectionRefusedError ではなく TimeoutError）。[通常Check](https://github.com/07egta/NODES/actions/runs/48026574732) は成功。これらは旧head関連の結果で、新headには転用しない。
- 接続段階の ConnectionRefusedError / TimeoutError の両方を到達不能として許容する修正。読取timeoutとは別ケースで、任意のOSErrorを許容しない。新しい設定fixtureは `--serve` と同じJSON receipt（loopback URL、case、架空model ID）を再読込し、参照HTTP clientでモデル一覧と選択IDを照合する。NODES製品の設定schemaではない。
- 取消fixtureは最初のSSE roleフレームの後で完了通知を送らず、参照clientが応答を閉じた際のEOF/resetを観測し、別接続のモデル一覧取得を確認する。これは通信切断の合成試験であり、GUI取消、モデル推論の停止、製品状態の復元は保証しない。IPv4 loopback、合成データのみ、資格情報なし、外部LLMへの送信なし。
- Linuxコンテナで同じ切断観測の最小独立再現5/5と接続拒否1件を確認した（変更済みfixture本体の実行結果ではない）。GitHub直接cloneはDNS失敗、Cargoなし。対象headの専用CI結果はPR本文で追跡する。mainへマージしない。
