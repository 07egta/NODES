# NODES — ローカルAIエージェント操作API（試験実装）

## 担当境界・参照仕様

基準 main: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`。#1031 は #943 の隔離作業グラフを唯一の stdio サーバーとして採用し、#809 の読み取り専用 preview を同じツールレジストリに移植する。重複する catalog/inspect は agent_catalog/agent_graph に集約する。#945 の計画層、nodes-cli、Graph API、GUI、設定生成、幾何カーネル、依存関係は変更しない。既存PRは検証後に統合担当が調整する。

対象仕様: MCP 2026-07-28、旧 2025-11-25 / 2025-06-18。
基準 main: `3fcf10c7d256823d7da57dfde5fd212e77a98422`。
読み取り専用の旧MCPプレビューは Draft PR [#809](https://github.com/07egta/NODES/pull/809) が担当する。本PRは編集可能な隔離作業グラフと新世代プロトコルを担当し、同PRのファイルを変更しない。Graph API、評価器、保存・3MF APIは現行mainの公開関数を再利用する。GUI、推論、自然言語生成、幾何カーネル、共有データ型、依存関係は変更しない。

対象仕様: MCP 2026-07-28。
- [Versioning](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning)
- [Base protocol and metadata](https://modelcontextprotocol.io/specification/2026-07-28/basic)
- [Discovery](https://modelcontextprotocol.io/specification/2026-07-28/server/discover)
- [Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- [stdio](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio)
- [Cancellation](https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/cancellation)

新世代MCPのリクエスト単位メタデータ、server/discover、resultType、入力・出力JSON Schema (2020-12) を対象とする。旧仕様では initialize → notifications/initialized を実行し、通常の旧形式の応答を返す。旧 2025-06-18 は同版で応答し、その他の未対応旧版には 2025-11-25 を提示する（クライアントが対応できなければ切断）。2025-03-26 / 2024-11-05 の完全互換・バッチ要求は保証しない。新世代では server/discover は任意、各リクエストの必須メタデータを検証する。プロセス内で新旧の切替は拒否する。全体の公式conformanceスイートは未実行。
新世代MCPのリクエスト単位メタデータ、server/discover、resultType、入力・出力JSON Schema (2020-12) を対象とする。2025-11-25以前のinitializeは非対応。全体の公式conformanceスイートは未実行。

## 起動

```sh
cargo build --locked --release --bin nodes-agent
# 既定は編集・エクスポート禁止。読み取りと評価だけ
target/release/nodes-agent --empty
# 明示的に作業グラフ編集を許可
target/release/nodes-agent --empty --allow-edit
# オペレーターが選んだ既存プロジェクトを読み込む
target/release/nodes-agent PROJECT.morph --allow-edit --allow-export
```

Windowsでは target/release/nodes-agent.exe。MCPホスト側のローカルsubprocess設定の command に実行ファイルのパス、args に上の引数を指定する。[OpenCode MCP公式仕様](https://opencode.ai/docs/mcp-servers) の protocol auto（discover を試行、必要なら旧式へ移行）、legacy（initialize）、2026-07-28（現行方式）を照合した。設定生成は担当外。実クライアント接続は未確認。既存配布アーカイブに新バイナリを追加する変更は別担当。
Windowsでは target/release/nodes-agent.exe。MCPホスト側のローカルsubprocess設定の command に実行ファイルのパス、args に上の引数を指定する。ホストが2026-07-28仕様に対応することを確認する。個別製品（OpenCode等）での実機接続は未確認。既存配布アーカイブに新バイナリを追加する変更は別担当。

## 操作

すべての成功結果は structuredContent とテキストの両方を返す。エラーは isError またはJSON-RPC error。MCP引数は未知フィールドを拒否するRust型と既存Graph APIで解析する。JSON Schemaは発見・クライアント側検証用であり、汎用Schema評価器は追加していない。

| Tool | 引数 | 結果 |
|---|---|---|
| agent_catalog | offset (省略可) | 許可されたノード種類・端子一覧 |
| agent_status | {} | 作業ハンドル、リビジョン、権限、評価状態 |
| agent_graph | project, revision, offset (省略可) | ノード・パラメータ・接続のページ |
| agent_node | project, revision, node | 1ノードのパラメータ・入力接続 |
| nodes_preview | API v1 request（api_version, edits） | 一時候補の差分・診断・評価結果、コミットなし |
| agent_edit | project, revision, request | 原子的な編集と新リビジョン |
| agent_evaluate | project, revision | 既存評価器と診断サマリー |
| agent_errors | project, revision, offset (省略可) | 評価エラーのページ |
| agent_geometry | project, revision, node | 枝数、型別件数、メッシュ頂点・三角形数、点/曲線サンプル/メッシュのAABB |
| agent_export_3mf | project, revision, node | 小容量3MFのhexデータ（ファイル書き込みなし） |

編集・出力ツールは起動オプションで許可された場合だけ公開される。ノードIDは精度を失わない10進文字列。offsetページは16件。preview は現在のプロセス内グラフの複製を使い、元の graph/revision/evaluation は変更しない。#809 の catalog/inspect 名は提供せず、未リリースの旧PRのツール名互換とは区別する。preview の aliases / output node ID は文字列（差分・診断の内部IDは既存ネイティブ表現）。形状境界はサンプルまたはメッシュの座標に基づくもので、NURBS曲面やB-repの厳密な極値ではない。含まれない形状数を別に報告する。エラーのない評価も製造適性を保証しない。
編集・出力ツールは起動オプションで許可された場合だけ公開される。ノードIDは精度を失わない10進文字列。offsetページは16件。形状境界はサンプルまたはメッシュの座標に基づくもので、NURBS曲面やB-repの厳密な極値ではない。含まれない形状数を別に報告する。エラーのない評価も製造適性を保証しない。

### プロトコル利用例

1行ごとにUTF-8のJSON-RPCを送信し、応答を待つ。以下は実際のJSONの例。各リクエストのIDを変える。例中の HANDLE は agent_status の project の実値に置換する。MCPクライアントは標準メタデータを自動で付与できる。

```json
{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},"name":"agent_status","arguments":{}}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},"name":"agent_edit","arguments":{"project":"HANDLE","revision":0,"request":{"api_version":1,"edits":[{"op":"add","alias":"box","kind":"box","position":[0,0]},{"op":"set","node":"box","input":"width","value":30},{"op":"add","alias":"out","kind":"output","position":[200,0]},{"op":"connect","from":"box","to":"out","input":"geometry"}]}}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},"name":"agent_evaluate","arguments":{"project":"HANDLE","revision":1}}}
```

Add/Set/ConnectのほかDisconnect/Reset/Move/Removeを既存APIの制約内でサポート。編集が成功したときだけrevisionを進め、以前の評価を破棄する。同じ旧revisionを再送すると拒否される。再起動時はハンドルが変化するため、以前の操作をそのまま再送せず、状態を読み直す。ハンドルは認証トークンではない。

キャンセル通知の例（idは進行中のリクエストのもの）:

```json
{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":4}}
```

## 安全性・制約

- stdio専用。TCP/HTTPリスナー、外部公開、シェル、任意ファイルパス、URL、動的pluginを提供しない。
- 既定は編集・エクスポートを拒否。起動時に選んだソースは上書きしない。変更はプロセス内のグラフのみであり、永続化と稼働中のGUIへの反映は未対応。
- 現行graph_apiの許可ノード、型、値域、有限数、端子、循環・トポロジー検証を再利用する。baked、cluster、実行可能スクリプト等の非許可グラフは拒否する。新しい種類を自動で任意実行する仕組みは設けない。
- 編集は候補グラフへ適用し、失敗時は元のグラフ・revisionを保持。キャンセルとコミットの順序をatomic状態で決定する。コミットが先に成立した場合は取り消さない。複数の同時リクエストは受け付けず、busyエラー1001で再試行を求める。通知は別スレッドで処理する。
- 5秒の協調予算、改行を含む入力/出力各1MiB（上限超過または途中EOFの入力は接続終了、過大応答はエラーに縮退）、512ノード、128編集/取引、評価結果保持weight 200万（バイト数ではない）。評価器がキャンセルを確認できない演算を強制停止する機能やOSレベルのメモリ上限はない。保持制限は評価後に検査するため、ピークメモリの保証ではない。
- 5秒の協調予算、入力/出力各1MiB、512ノード、128編集/取引、評価結果保持weight 200万（バイト数ではない）。評価器がキャンセルを確認できない演算を強制停止する機能やOSレベルのメモリ上限はない。保持制限は評価後に検査するため、ピークメモリの保証ではない。
- 3MFは評価済み明示メッシュのみ。頂点数＋三角形数＋ボディ数が合計2000以下、符号化前128KiB以下。hexで返す。ファイル書き込みはホスト側の明示的な操作として分離する。STL、OBJ、STEPなどの出力ツールは未実装。
- stderrに既知ツール名、前後revision、成功/失敗、経過時間をJSONログ出力する。拒否も記録する。引数、パス、座標、リクエストIDはツールログに保存しない。起動・I/Oエラーのstderrは別。永続監査ストレージは未実装。
- ローカルホスト起動者が信頼境界。サンドボックスではなく、他プロセスの権限隔離やユーザー認証、複数ユーザーの共同編集は提供しない。

## 検証

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --bin nodes-agent
cargo test --locked --test agent_mcp_protocol
cargo test --all-targets --locked
```

追加したテスト: 権限拒否、未知引数、禁止ノード、原子的ロールバック、古いrevision拒否、取消・期限切れ、コミット順序、現行仕様メタデータ、ページ境界、評価・3MF・形状情報・revision無効化、および実stdio子プロセスの発見・通知フレーミング・パラメータ変更・接続・評価。

#943 の [Check 47715700413](https://github.com/07egta/NODES/actions/runs/47715700413) は Linux rustfmt で失敗、Windows はスキップ。ログの rustfmt 差分 42 ハンク（ソース40、テスト2）を元のファイルの行と照合して適用し、その上で双世代接続・preview統合・フレーム上限・EOF処理と追加のプロセステストを実装した。CIのチェック自体は緩和していない。新規コードのrustfmt、コンパイル、Clippy、テストは未実行（Rust toolchainと直接cloneのネットワークなし）。対象SHAのCheck成功、実OpenCode接続、公式conformanceが確認されるまで完成扱い・マージ不可。取消の強制停止とメモリピーク保証は提供しない。
この作業環境ではRust toolchainと直接GitHub cloneのネットワークが利用できず、上記コマンドは未実行。Linux/Windows CIの対象headで成功するまでマージ不可。公式conformance、ホスト実機接続、負荷試験、配布バイナリ検証は別途必要。
