# NODES3D 外部AI接続（試験版）

Issue [#1030](https://github.com/07egta/NODES/issues/1030) / [#1040](https://github.com/07egta/NODES/issues/1040)。基準 main: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`（2026-12-07 JST）。

## 1. 起動・登録・解除

```powershell
cargo build --locked --release --bin nodes-ai-connect
.\target\release\nodes-ai-connect.exe
```

Linux/macOS のビルド環境では実行ファイル名に .exe を付けない。既存の Rust/eframe と日本語フォントを再利用した独立ウィンドウで、NODES3D 本体のメニュー、配布 ZIP、MCP サーバーへの統合は未実施。

1. クライアント（OpenCode V2 を既定、V1 は明示選択）とプロジェクトの絶対パスを選ぶ。全プロジェクトで使う場合だけグローバル設定を選ぶ。
2. 信頼できる NODES3D MCP サーバーの実行ファイルを指定する。引数は1行につき1個。日本語・空白を含むパスを引用符で囲まない。サーバー未導入なら先に別担当のサーバーをビルドする。
3. 「登録 / 再登録のプレビュー」で対象パスと追加エントリーを確認する。同一設定は無変更。同じ名前で異なる設定の場合は変更しない。別のプロジェクトやグローバルに同名の登録がないことも手動で確認する。
4. クライアントと設定エディターを閉じ、チェック欄で明示許可してから「確認した変更を適用」。元のファイルは同じフォルダーの .nodes-ai-backup-* に保存する。これには既存設定の機密情報が含まれ得るので、共有・Gitへの追加をしない。
5. クライアントの実行ファイルを検出または指定し、実行を許可して「接続確認コマンドを実行」。他の登録済み MCP も起動され得る。接続が確定していない場合はクライアント側を確認する。
6. 解除は同じクライアント、同じ設定先、同じ実行ファイルパスと引数で「解除のプレビュー」→確認→適用。古い実行ファイルが既に存在しなくても解除可能。再登録は解除後に新しいパスを入力して登録する。変更済み・異なるエントリーは手動で解除する。

NODES3D はクライアントをインストールせず、API キー、サインイン情報、モデル設定を要求・管理しない。ローカル stdio MCP でも、クライアントがモデル提供元に作品情報を送信する可能性がある。クライアント側の信頼設定、権限、ツール承認を変更しない。OpenCode でローカル LLM の提供元を設定する方法は OpenCode 公式 providers / models の資料を参照。NODES3D 設定アダプターは LLM と直接通信しない。

## 2. 公式仕様との対応

| クライアント | 設定先・形式 | 登録/解除 | 接続確認 |
| --- | --- | --- | --- |
| OpenCode V2 | プロジェクト opencode.json(c) または .opencode/opencode.json(c)、グローバル ~/.config/opencode/opencode.json(c)。mcp.servers.nodes、type: local、command 配列 | JSON/JSONC の限定変更、手動コピー、PowerShell コマンド | opencode --version / opencode mcp list。公式例と同じ成功記号・nodes・connected の3トークンだけの行を接続報告として扱う |
| OpenCode V1 | 同じファイル候補、mcp.nodes、type: local、command 配列 | V2 と混在する構造を拒否、手動設定コピー | opencode --version / mcp list。古い表示形式は手動確認 |
| Claude Code | プロジェクト .mcp.json、mcpServers.nodes、type: stdio、command と args 配列 | プロジェクト JSON の限定変更、手動コピー、PowerShell コマンド。user/local は CLI で手動設定 | claude mcp get nodes / 対話画面の /mcp。project approval と workspace trust はクライアント側 |
| Codex | プロジェクト .codex/config.toml（trusted project）、グローバル ~/.codex/config.toml、[mcp_servers.nodes] | 構文確認済み TOML の末尾に管理用ブロックを追記。完全一致する末尾ブロック（または旧版の生成ファイル全体）だけ解除。衝突・編集済みブロックは手動統合、ユーザー設定用 CLI コマンドをコピー | codex mcp list、対話画面の /mcp。list の成功だけでは接続済みとしない |
| Cursor / Grok Build | プロジェクト .cursor/mcp.json、グローバル ~/.cursor/mcp.json、mcpServers.nodes、type: stdio、command / args | JSON の限定変更、手動設定コピー | MCP 設定画面と Available Tools / MCP Logs。自動接続判定なし |

参照した公式資料（2026-12-07、文書仕様のみ確認。クライアントのビルド番号は実機未取得）:

- [OpenCode MCP servers](https://opencode.ai/docs/mcp-servers) / [Config](https://opencode.ai/docs/config) / [V1 migration](https://opencode.ai/docs/migrate-v1) / [CLI](https://opencode.ai/docs/cli/commands/)
- [Claude Code MCP](https://code.claude.com/docs/en/mcp)
- [Codex MCP](https://developers.openai.com/codex/mcp) / [Config basics](https://learn.chatgpt.com/docs/config-file/config-basic) / [Advanced config](https://learn.chatgpt.com/docs/config-file/config-advanced)
- [Cursor MCP](https://cursor.com/docs/context/mcp)（参照時点では [Grok Build Agents Window MCP](https://docs.grok.com/build/agents-window/mcp) に転送。旧 Cursor CLI や個別旧版の実装は未確認）

OpenCode V2 は V1 の mcp 直下から mcp.servers へ移動し、enabled は disabled に変わった。生成設定では有効フラグを省略しクライアント既定値を利用する。V2 の protocol は既定 auto（2026-07-28 の server/discover を試行し旧 initialize にフォールバック）。サーバーの版をアダプターで固定しない。実際の対応プロトコルは #1031 の統合結果と実機で確認する。他クライアントにも特定版の MCP 適合を保証しない。

## 3. 手動設定とトラブル診断

例の実行ファイル・引数はユーザーの実際のサーバーに置き換える。新規ファイルの例であり、既存の設定ファイル全体をこの例で上書きしないこと。

OpenCode V2:
```json
{
  "mcp": {
    "servers": {
      "nodes": {
        "type": "local",
        "command": ["C:/設計 データ/nodes-agent.exe", "--empty"]
      }
    }
  }
}
```

V1:
```json
{
  "mcp": {
    "nodes": {
      "type": "local",
      "command": ["C:/設計 データ/nodes-mcp.exe", "--empty"]
    }
  }
}
```

Claude Code の .mcp.json:
```json
{
  "mcpServers": {
    "nodes": {
      "type": "stdio",
      "command": "C:/設計 データ/nodes-agent.exe",
      "args": ["--empty"]
    }
  }
}
```

Cursor / Grok Build の現行資料の STDIO フィールド表は type: stdio を必須としているため、Claude の例と同じ明示型で生成する。旧形式の type なしエントリーは変更・解除せず手動確認に回す。旧 Cursor の実機互換は未確認。Codex:
```toml
[mcp_servers.nodes]
command = "C:/設計 データ/nodes-agent.exe"
args = ["--empty"]
```

手動 CLI は、先に同名の登録がないことを確認してから使用する。OpenCode V2 と Claude project scope と Codex user scope は PowerShell 用登録コマンドもコピーできる。OpenCode V1 は設定断片を使用する。PowerShell 7.3 以降のネイティブ実行ファイルを推奨する。空引数、二重引用符、末尾バックスラッシュ、スマート引用符、一部の cmd メタ文字がある場合は、旧 PowerShell やラッパーで引数が変化し得るためコピー用コマンドを生成しない。JSON/TOML の設定断片を利用する。

- OpenCode: `opencode --version`、`opencode mcp list`、対話画面 `/mcps`。opencode.json と opencode.jsonc が両方ある場合、またはプロジェクト直下と .opencode の両方に設定がある場合は自動変更を拒否する。V2 で .opencode のみに既存ファイルがある場合はそのファイルを使用する。親フォルダーの設定も読み込まれ、.opencode 側が直下の設定より優先されるため、別スコープの同名登録は利用者が確認する。設定先に影響する環境変数、親ディレクトリ、管理者設定の優先順位は公式仕様を確認。
- Claude Code: `claude mcp get nodes`、`claude mcp list`。Pending approval は対話画面でユーザー自身が承認。手動で解除する場合は `claude mcp --help` で版と scope を確認。
- Codex: `codex mcp list`、`codex mcp --help`。既存 TOML の同名衝突、変更済み・末尾以外の管理ブロックは自動変更せず、該当テーブルだけの手動編集または適切な scope で native CLI を使用する。CODEX_HOME がある場合は手動確認。project trust を変更する操作は行わない。
- Cursor / Grok Build: Customize / MCP の一覧、利用可能ツールと MCP Logs を確認。旧版では表示名や UI が異なる可能性がある。
- Windows の .cmd / .bat ラッパーは検出するがアダプターから実行しない。ターミナルから手動確認。PATH の相対エントリーを無視し、実行可能ファイルは絶対パスで選ぶ。自動検出は網羅的なインストーラー探索ではない。
- 未導入、起動失敗、非0終了、タイムアウト、出力上限、版不一致は別のエラーとして表示する。接続確認は --version と一覧/取得コマンドを別々に実行。stdout の保持は64 KiB、stderr と raw 出力を保存・表示しない。子プロセスの待機上限は5秒/45秒。OS の子孫プロセスの強制終了は保証しない。
- 設定が反映されない場合はクライアントを再起動し、設定の有効スコープ、実行ファイル、引数、プロトコル、承認を確認する。

## 4. 既存データの保持・安全設計

- 設定を書き換える前にパスと追加/削除対象を表示し、明示許可後だけ保存。秘密情報を含み得る設定ファイル全体はUIの差分に表示しない。
- JSONC はバイト範囲で追加・削除し、他エントリー、コメント、空白、CRLF、文字列エスケープを保持。対象エントリー内のコメント等は自動削除せず拒否。JSON は厳格形式、重複キー・不正構文・非オブジェクト・大き過ぎるファイル（512KiB）・深過ぎる入れ子は拒否。
- 同名の異なる設定を上書き・削除しない。別 scope の有効設定はクライアント側で確認する必要がある。設定変更直前に元のバイト列を再照合し、NODES3D 内の同時変更をロックする。
- 既存ファイルは元のバイト列の別名バックアップと同じフォルダーのステージファイルを用意し、同期後に rename。新規ファイルは hard link で排他的に公開し、対応しないファイルシステムでは失敗する。設定のリンク、Windows reparse point、非通常ファイル、読み取り専用は拒否する。外部クライアントとのファイルシステム全体の CAS は保証しないため、変更前にクライアントを閉じる必要がある。
- Unix のバックアップ/新規ファイルは 0600 で作成、既存ファイル置換時は元の permission bits を保持。Windows ACL は親フォルダーからの継承であり、個別ACLの完全保持は未検証。クラッシュした場合の残存 lock / stage / backup は内容を確認してから手動処理する。
- 引数は構造化配列で渡し、シェルによる実行をしない。変数展開記号や制御文字を拒否する。ファイルの共有やモデルへの送信は行わない。

## 5. 確認計画・結果

既存 PR の実差分を監査: [#809](https://github.com/07egta/NODES/pull/809) は `src/bin/nodes-mcp.rs` の旧 MCP preview、[#943](https://github.com/07egta/NODES/pull/943) は `src/bin/nodes-agent.rs` の 2026-07-28 MCP、[#945](https://github.com/07egta/NODES/pull/945) は provider-neutral 計画層。いずれも触らない。現行 main の nodes-cli はファイル単位 CLI で stdio MCP ではない。#1031 のサーバー統合・起動契約とは分離し、利用者選択の実行ファイルと引数のみを扱う。

追加単体テスト: V1/V2 分離、JSONC コメント・CRLF・URL の保持、同名衝突、冪等性、削除位置とカンマ、異常JSON/変数展開、Codex の所有設定限定、PowerShell の引数引用、プレビュー無変更、バックアップ一致、stale/create競合、解除/再登録、symlink 拒否、接続状態の誤判定防止、版抽出。

```sh
cargo fmt --all -- --check
cargo check --all-targets --locked
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --bin nodes-ai-connect
cargo test --all-targets --locked
```

| 実クライアント | 実際の版 | Windows 起動 / 初回登録 / 解除 / 再登録 | 読み取り / 編集 |
| --- | --- | --- | --- |
| OpenCode V2 | 未取得 | 未実施 | 未実施 |
| OpenCode V1 | 未取得 | 未実施 | 未実施 |
| Claude Code | 未取得 | 未実施 | 未実施 |
| Codex | 未取得 | 未実施 | 未実施 |
| Cursor / Grok Build | 未取得 | 未実施 | 未実施 |

受入試験では実際の client --version、OS、統合 MCP server SHA とバイナリ名、サーバー protocol、設定パス・変更前後のハッシュ（秘密情報を公開しない）、初回登録 / 解除 / 再登録、既存の他MCP・コメント保持、接続結果、catalog/status 等の読み取りツール実行を記録する。編集権限を明示的に許可した隔離された空グラフでのみ小さな edit と revision を確認する。既存作品への実編集や自動保存を受入試験として行わない。

作業環境の直接 clone は DNS エラー、cargo/rustc/rustfmt と各クライアントは未導入。従ってコンパイル・fmt・strict Clippy・テスト・実機確認は未実施。Draft PR の対象 SHA に対する CI 結果と実機試験を別途確認し、成功まで Issue を完了扱いしない。配布 ZIP と NODES3D 本体メニューの統合、任意位置にある既存 TOML エントリーの編集、Cursor の自動接続確認は未実装。

### 2026-12-07 追加監査

PR #1112 の旧 SHA `56a29b0c0f132d7623aa3110f78671c245e94696` は Check [47824722478](https://github.com/07egta/NODES/actions/runs/47824722478) の rustfmt で失敗し、以降の check/Clippy/test と Windows ジョブは未実施。ログの45差分を元の行と照合して適用し、main `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` と統合したコミット `77db2b5594252a1cb7f3697d533d370fcd9879cb` を作成した。

公式 [OpenCode MCP](https://opencode.ai/docs/mcp-servers/) の成功行と [Grok Build MCP STDIO](https://docs.grok.com/build/agents-window/mcp) のフィールド表を再確認し、接続誤判定防止と明示型の回帰テストを追加。旧 Cursor の type なし設定を無断移行しない。実行環境に Rust / 実クライアントがなく、再チェックは対象コミットの GitHub Actions に委ねる。Issue は引き続き未完了。


### 追加監査: 設定候補と CI

2026-12-07、PR #1112 の head `1af555a385fd5a4f7a276199bf63e4fa18caefff` の [Check 47837828629](https://github.com/07egta/NODES/actions/runs/47837828629) を再確認。Linux は fmt / check に合格、strict Clippy は collapsible_if 3件で失敗、test はスキップ、Windows ジョブもスキップ。実際の checkout は merge SHA `de71680be519de464908bb43f9a67b29562e0dd7`。3件を let-chain に変更し、品質ゲートを緩和しない。

- OpenCode V2 の公式 Config / Locations に従い、プロジェクト内の .opencode/opencode.json(c) を検出する。直下との競合や同じ場所の JSON/JSONC 競合は拒否する。旧版の .opencode は手動確認とする。親・管理者・環境変数による設定全体の優先順位はクライアントで別途確認する。
- 同梱候補は統合予定の nodes-agent を旧 nodes-mcp より優先。サーバーや起動引数契約は変更しない。
- 独立 fixture は既存 MCP、コメント、タイムアウト、環境変数参照、架空の秘密文字列を含む。BOM/CRLF の登録・解除で意味と既存コメントを保持し、プレビューが架空の秘密情報を表示しないことをテストする。
- OpenCode の診断は同名の複数状態行や壊れた制御文字を含む行を接続成功と判定しない。実際のサーバーの同一性・読み取り・編集は実クライアントで別途確認する。
- 新しいコミットの fmt/check/strict Clippy/test と実クライアント検証は未確認。Windows ACL、任意位置の既存 TOML 編集、ネイティブ GUI 統合は未解決のため Draft を維持する。


### Codex の既存 TOML 対応

既存 Cargo.lock に含まれる `toml_edit 0.25.21` を parse-only の直接依存として固定した。既存のパーサーで入力と出力を検証し、TOML を再シリアライズしない。登録は `mcp_servers.nodes` が存在しないときだけ管理用の末尾ブロックを追加する。既存設定のバイト列、コメント、改行、他サーバー、秘密情報をそのまま保持する。解除は生成した末尾ブロックとの完全一致を要求し、元のバイト列に戻す。旧版の生成ファイル全体と完全一致する場合も解除できる。既存同名エントリー、破損 TOML、変更されたブロック、末尾以外のブロック、追加後の構文エラーは自動処理しない。パーサーの生エラーを表示しない。

テスト用 `fixtures/codex-existing.toml` は架空の秘密文字列、他の MCP、コメントを含む。登録/解除のバイト完全一致、CRLF、末尾改行なし、同名の引用キー・dotted key・inline table、壊れた構文、手動編集後の拒否を検証する。テストは CI で未確認。実クライアントのバージョン・接続・読み取り・編集は引き続き未検証。
