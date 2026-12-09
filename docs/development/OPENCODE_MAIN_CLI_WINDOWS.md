# Windows: OpenCode から現行 NODES CLI を手動利用する

対象 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`（2026-12-09 JST）。この文書は**現行mainのオフラインCLIを OpenCode のシェル機能から呼ぶ手順**。MCP接続、自動編集、起動中GUIとの双方向同期の完成を意味しない。Windows実機の OpenCode との結合実行は未確認。

## 根拠と担当範囲

- NODES の [CLI仕様](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/docs/CLI.md)、[CLI実装](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/bin/nodes-cli.rs)、[Graph API](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/src/graph_api.rs)、[既存実行ファイルテスト](https://github.com/07egta/NODES/blob/ce63f51c848f4d91eea199396165a292f2e11f2d/tests/cli_workflows.rs)。`nodes-cli` は1回のコマンドでJSONを返すプロセスであり、MCPサーバーではない。
- OpenCode 公式 [Config](https://opencode.ai/docs/config/)、[TUI/Shell](https://opencode.ai/docs/cli/tui/)、[MCP servers](https://opencode.ai/docs/mcp-servers/)（2026-12-09 閲覧）。現行V2のMCPは `mcp.servers` と `disabled` を使用する。ここではMCPを登録しないのでV1用の設定も生成しない。実際に利用するOpenCodeの版の公式説明を確認する。
- #1112/#1431 は設定アダプター・引用符、#1162/#1120/#1122/#809 はMCP候補、#1111 はGUI IPC、#1467 は外部クライアントの合成stdio確認、#1113 はAI E2E評価を担当する。本資料はそれらのサーバーやfixtureを再実装せず、mainにあるCLIを実際のOpenCode TUIから手動実行する受入手順に限定する。
- 基準SHAでは `src/bin/nodes-agent.rs` と `src/bin/nodes-mcp.rs` の取得は404。未統合PRの機能を現行配布済みと扱わない。配布ZIPにはCLIがあることを利用者自身が確認する。古いGUI単体のZIPや別のSHAのCI結果を根拠にしない。

## 1. Windows の準備（PowerShell）

信頼できるNODESのソースをこのfixtureを含むDraft PRのhead（またはマージ後の対応コミット）で別作業ツリーにチェックアウトする。上記main SHAは製品コードの調査基準であり、追加fixtureはそのSHAには存在しない。既存作品・既存OpenCodeプロジェクト・全体設定を変更しない。OpenCodeを公式手順に従って導入し、起動可能なことを確認する。プロバイダー設定やモデル選択は本手順の対象外。CLIそのものにはモデル・ネットワークは不要だが、OpenCodeの利用条件は別である。

リポジトリのルートから実行する（ソースからビルドする場合は既存Rust/Windowsビルド環境が必要）。

```powershell
git rev-parse HEAD
cargo build --release --locked --bin nodes-cli
if ($LASTEXITCODE -ne 0) { throw 'NODES build failed' }
$repo = (Get-Location).Path
$cli = Join-Path $repo 'target\release\nodes-cli.exe'
if (-not (Test-Path -LiteralPath $cli -PathType Leaf)) { throw 'CLI missing' }
Get-FileHash -Algorithm SHA256 -LiteralPath $cli
opencode --version
if ($LASTEXITCODE -ne 0) { throw 'OpenCode unavailable' }
$fixture = Join-Path $repo 'examples\interop\opencode-main-cli'
$work = Join-Path ([IO.Path]::GetTempPath()) ('NODES OpenCode ' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work -ErrorAction Stop | Out-Null
Copy-Item -LiteralPath $cli -Destination (Join-Path $work 'nodes-cli.exe') -ErrorAction Stop
Copy-Item -LiteralPath (Join-Path $fixture 'opencode.json') -Destination $work -ErrorAction Stop
Copy-Item -LiteralPath (Join-Path $fixture 'request.json') -Destination $work -ErrorAction Stop
Set-Location -LiteralPath $work
Get-FileHash -Algorithm SHA256 -LiteralPath .\nodes-cli.exe
```

2つのexeハッシュが一致すること。配布バイナリの場合は対象コミット・配布元・ハッシュを確認し、`$cli` をそのexeに置き換える。配布フォルダ内の必要なDLL/ランタイムがある場合は公式の配布手順を優先し、単独コピーで起動できなければ中止する。

## 2. 最小設定例

新規作業ディレクトリの `opencode.json` は同梱fixtureの次の内容のみ。

```json
{ "$schema": "https://opencode.ai/config.json" }
```

これは接続情報ではなく空のプロジェクト設定にスキーマ参照を付けたもの。専用プラグイン・MCP・URL・トークン・ポート・権限緩和は不要。OpenCodeは親ディレクトリやユーザー/管理設定も取り込むため、このファイルは隔離境界ではない。信頼できる設定のみが有効な環境で実行し、既存設定を上書きしない。シェルからの手動実行を使い、AIへの自動実行許可を追加しない。

## 3. CLI単独の事前確認

```powershell
$raw = & .\nodes-cli.exe catalog
if ($LASTEXITCODE -ne 0) { throw 'CLI catalog failed' }
$catalog = ($raw -join "`n") | ConvertFrom-Json -ErrorAction Stop
if ($catalog.ok -ne $true -or $catalog.cli_version -ne 1 -or $catalog.api_version -ne 1) { throw 'Unexpected CLI envelope' }
$kinds = @($catalog.result.catalog.nodes | ForEach-Object { $_.kind })
if ('number' -notin $kinds -or 'add' -notin $kinds) { throw 'Required nodes unavailable' }
Get-FileHash -Algorithm SHA256 -LiteralPath .\request.json
```

事前確認で失敗したら OpenCode の設定を変更する前に、exe/依存DLL/対象SHA/CLI版を確認する。`catalog` は現行バイナリの許可範囲であり、NODES GUIの全機能一覧ではない。

## 4. OpenCode TUI 経由の確認fixture（手動）

同じ PowerShell で `opencode` を起動する。空の入力欄の先頭で `!` を入力してシェルモードに切り替え、以下を1行ずつ手動実行する。Windows PowerShell/cmd系のシェルを想定する。別のシェルなら対応する相対exeパスに読み替え、その環境を記録する。モデルへの自然言語依頼とは区別する。OpenCodeのセッションに出力が残るため、合成fixture以外は入力しない。

```text
!.\nodes-cli.exe catalog
!.\nodes-cli.exe build request.json smoke.morph
!.\nodes-cli.exe validate smoke.morph
!.\nodes-cli.exe evaluate smoke.morph
```

`!` はモード切替キー。コマンドそのものの先頭空白は不要（`!` を押してから `.\nodes-cli.exe ...` を入力）。

| 操作 | 期待値（解析・実装由来、まだ実測ではない） |
|---|---|
| catalog | CLI/API v1, `ok: true`、`result.catalog.nodes` に number/add |
| build | `ok: true`、新しい `smoke.morph`、加算ノードの結果 -2.75 |
| validate | `ok: true`、`result.project.node_count` が3、`result.evaluation_performed` が false |
| evaluate | `ok: true`、`result.evaluation.nodes` の `node_id` 2 の `data.preview[0].value` が -2.75 |

`request.json` は基準mainの `examples/interop/ai-add.json` と同じ公開API形式を使うが、値は -3 と 0.25 に変更。両者の和 -2.75 は二進浮動小数点で厳密に表現できる。新規作業場所のため既存の `smoke.morph` を上書きしない。CLIの終了コードがTUIに表示される版では記録する。表示されない場合は不明と記録し、PowerShellによる別の確認を代用したことを明記する。

OpenCodeを終了後、同じ PowerShell の作業場所で結果を独立に確認する。

```powershell
$raw = & .\nodes-cli.exe evaluate smoke.morph
if ($LASTEXITCODE -ne 0) { throw 'Reload failed' }
$r = ($raw -join "`n") | ConvertFrom-Json -ErrorAction Stop
$n = @($r.result.evaluation.nodes | Where-Object { $_.node_id -eq 2 })
if ($r.ok -ne $true -or $n.Count -ne 1 -or $n[0].data.preview[0].value -ne -2.75) { throw 'Fixture mismatch' }
Get-FileHash -Algorithm SHA256 -LiteralPath .\request.json
Get-FileHash -Algorithm SHA256 -LiteralPath .\smoke.morph
```

入力のSHA-256を事前と比較する。PowerShellのみの成功はTUI経由の成功を証明しない。TUIで実行できなければ未確認/失敗と記録する。再試行は別の新規作業場所で行う。

## 5. 利用できる範囲と切断

| main CLIの公開機能 | 範囲 |
|---|---|
| catalog / validate | 許可ノードと構造の確認 |
| evaluate / diagnose / diff / diff-content | 保存作品の評価、診断、比較（GUIライブ状態ではない） |
| build / apply | 対応するAPI v1の編集要求を評価して指定ファイルに保存。必ず元作品と別の出力名を選ぶ |
| export-stl | 明示Outputにある対応Mesh。造形品質は保証しない |
| inspect-ghx / migration-ghx / convert-ghx | CLIの対応範囲のみ。完全GH互換を保証しない |

詳しい引数、協調的な評価時間制限、エラーコードはCLI仕様/`--help`を参照する。全GUIノード、任意スクリプト、外部プラグイン、未対応形式、ライブGUI・Undo/Redo連携はこの経路の保証外。モデルの自動ツール選択や自動操作も検証しない。

この手順には持続的なNODES接続がない。処理が終了したことを確認し、OpenCode TUIを終了する。新規作業ディレクトリから離れ、必要な合成結果だけを保管する。通常のNODES GUIや他のOpenCodeセッションは終了しない。MCPの切断は別機能で、OpenCode V2公式の `/mcps` による一時切断と設定の `disabled: true` による再接続抑止は異なる。ここでは登録していないので不要。既存MCPを勝手に削除しない。

## 6. 検証記録

実行者は次を記録する。秘密情報・トークン・個人のパス・実作品の内容は公開しない。

| 項目 | 初回記録 |
|---|---|
| 対象main | `ce63f51c848f4d91eea199396165a292f2e11f2d` |
| NODESソース・CLI契約 | GitHubで閲覧、既存テストの期待値と照合 |
| OpenCode公式仕様 | 閲覧済み、版別の実動作は未確認 |
| 同梱JSON | 作成時にJSON再parseと -2.75 の算術を確認（実CLIではない） |
| Windowsビルド・CLI実行 | 未実行 |
| OpenCodeの版・Windows版・シェル・exe SHA256 | 未取得 |
| TUI catalog/build/validate/evaluate | 全て未実行 |
| 独立再読込/ハッシュ保持/終了 | 未実行 |

既存CIの `tests/cli_workflows.rs` は実CLIを検証するが、本fixtureのTUI操作を実行しない。ここでは重複CIや合成MCPサーバーを追加しない。対象PR headのCI状態はPR本文に記載し、合格しても Windows OpenCode との結合試験済みとは扱わない。
