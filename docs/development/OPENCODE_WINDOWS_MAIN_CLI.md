# Windows: OpenCode と現行 main の NODES の利用境界

基準 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`（2026-12-09 確認）。本書はソースの静的照合と利用者の手動確認用。**OpenCode 実機接続の合格記録ではない。** NODES のネイティブ MCP 接続はこの基準では未統合。

## 1. 対応状況

| 経路 | 現行ソースの対応 | 本書の扱い |
|---|---|---|
| Windows コンソール nodes-cli.exe | JSON/終了コードによる catalog、validate、evaluate、diagnose、diff、diff-content、build、apply、export-stl 等 | OpenCode の shell から一回ずつ呼ぶ手動試験候補 |
| MCP stdio | 専用サーバー入口なし | 接続設定を作らない |
| GUI ライブ編集、Undo/Redo | OpenCode からの連携未確認 | 対象外 |

根拠: [README](../../README.md)、[CLI 公開契約](../CLI.md)、[CLI 実装](../../src/bin/nodes-cli.rs)、[Graph API](../../src/graph_api.rs)、[Cargo 設定](../../Cargo.toml)。CLI が一回の JSON を返して終了することは MCP セッションの実装と異なる。NODES.exe や nodes-cli.exe catalog を MCP サーバーに指定しない。

## 2. 最小構成（OpenCode V2、MCP 登録なし）

公式配布元から導入した OpenCode V2、PowerShell、対象ソースからビルドした NODES CLI を用意する。実作品、他の MCP、個人の認証情報を持たない使い捨て Windows アカウント/VMを推奨する。モデル利用には別途本人の承認と必要な認証があり、CLI 自体のオフライン性は OpenCode のオフライン性を意味しない。

NODES ソースルートから PowerShell で実行する。対象 SHA とバイナリのハッシュを記録する。以下の作業フォルダーは新規作成し、既存設定を置換しない。

```powershell
git rev-parse HEAD
cargo build --release --locked --bin nodes-cli
if ($LASTEXITCODE -ne 0) { throw 'CLI build failed' }
$cli = (Resolve-Path .\target\release\nodes-cli.exe).Path
Get-FileHash -LiteralPath $cli -Algorithm SHA256
$fixture = (Resolve-Path .\docs\development\fixtures\opencode-main-cli).Path
$work = Join-Path $env:TEMP ('NODES OpenCode ' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work -ErrorAction Stop | Out-Null
Copy-Item -LiteralPath (Join-Path $fixture 'opencode.json') -Destination $work
Copy-Item -LiteralPath $cli -Destination (Join-Path $work 'nodes-cli.exe')
$cli = (Resolve-Path (Join-Path $work 'nodes-cli.exe')).Path
```

[opencode.json](fixtures/opencode-main-cli/opencode.json) は V2 の公式 permissions 形式で shell 実行時の確認と直接 edit ツールの拒否を指定するだけ。MCP、モデル、トークン、実行ファイルパスの登録はない。V1 の設定とは異なるため V1 にコピーしない。親フォルダー、.opencode、global、system、agent 設定と合成されるため実効権限を本人が確認する。意図しない既存 MCP や自動許可があれば中止。OS の隔離や全ての書込みの禁止を保証する設定ではない。shell 自体は書込み可能なので承認するコマンドは catalog のみに限定する。

## 3. CLI 到達性の確認（MCP 接続とは別）

先に PowerShell で直接 CLI を検査する。[catalog-expectation.json](fixtures/opencode-main-cli/catalog-expectation.json) は解析した契約の期待値であり、実測ログではない。全ノード件数は固定しない。

```powershell
$expected = Get-Content -LiteralPath (Join-Path $fixture 'catalog-expectation.json') -Raw | ConvertFrom-Json
foreach ($case in $expected.cases) {
    $cliArgs = @($case.args)
    $raw = & $cli @cliArgs
    $exit = $LASTEXITCODE
    if ($exit -ne $case.exit_code) { throw 'unexpected exit code' }
    $j = ($raw -join "`n") | ConvertFrom-Json -ErrorAction Stop
    if ($j.cli_version -ne $case.cli_version -or
        $j.api_version -ne $case.api_version -or
        $j.command -ne $case.command -or
        $j.ok -isnot [bool] -or $j.ok -ne $case.ok) {
        throw 'unexpected CLI response'
    }
    if ($case.ok) {
        if ($j.result.catalog.api_version -ne $case.catalog_api_version) {
            throw 'unexpected catalog version'
        }
        foreach ($node in $case.required_nodes) {
            $found = @($j.result.catalog.nodes | Where-Object { $_.kind -ceq $node.kind })
            if ($found.Count -ne 1) { throw 'missing or duplicate node' }
            foreach ($key in $node.inputs) {
                if ($found[0].inputs.key -cnotcontains $key) { throw 'missing input' }
            }
        }
    } elseif ($j.error.code -cne $case.error_code) {
        throw 'unexpected error code'
    }
}
'CLI catalog checks passed (not MCP)'
```

PowerShell 7 の native-command error 設定により非ゼロ終了が例外になる場合は、専用セッションでその設定を確認し、負の対照の終了コードを記録する。CLI 失敗と OpenCode 失敗を混同しない。

新規作業フォルダーで OpenCode の版を確認して起動する。既存設定に未知のサーバーがある場合は起動しない。opencode mcp list は既知の MCP 設定の状態確認用であって CLI 到達性のテストではない。

```powershell
Push-Location -LiteralPath $work
opencode --version
opencode
# 終了後
Pop-Location
```

対話画面で「作業フォルダー内の nodes-cli.exe の catalog だけを実行し、終了コード、cli_version、api_version、command、ok、number/value と add/a,b の有無を報告。作品や設定を変更しない」と指示する。実際の shell コマンドを確認して一回だけ許可する。PowerShell なら & '.\nodes-cli.exe' catalog。別の shell ならその引用規則で同じファイルを指定する。出力が長い場合は必要な項目だけを shell 内で JSON から抽出する。会話の要約だけでなく実ツール実行記録と終了コードを照合する。承認が出ない、実行されない、結果が確認できない場合は未確認とする。

成功しても「OpenCode から CLI を一回呼べた」とだけ記録する。MCP connected、ツール発見、GUI IPC、モデルによる設計成功は証明しない。

## 4. 終了・切断

CLI はコマンド終了後にセッションを残さない。処理中はクライアントの中止操作を使い、処理終了を確認して OpenCode を閉じる。新規作業フォルダーは本人が確認して不要なら削除する。元のリポジトリ、global 設定、他のプロジェクトや資格情報は変更しない。

別の実験で NODES 用 MCP を既に登録している場合、V2 の mcp.servers.<name> にある既存オブジェクトへ "disabled": true を設定するか、自分が追加した登録だけを取り除く。設定をバックアップし、継承元や同名上書きも確認して再起動後に接続状態を確認する。V2 は enabled でなく disabled。ローカル設定から消しただけでは継承された同名サーバーが再有効化される可能性がある。OAuth logout はローカル stdio の停止手段ではない。本 fixture は最初から MCP を登録しないので通常は不要。

## 5. 利用可能な CLI と未確認の範囲

catalog は制限付き Graph API の許可ノード/ポートを返す（全 GUI ノードではない）。validate は評価なし、evaluate/diagnose は読み取りと計算、diff/diff-content は比較。build/apply は API v1 の許可された編集を評価成功後に保存する。export-stl は明示的な有効 Output の Mesh に限定される。その他の CLI コマンドと制約は [CLI.md](../CLI.md) と実際の --help に従う。書込み系は今回の確認対象外であり、別の新規コピーと明示承認が必要。スクリプト・任意インポート・外部プラグイン等は制限付き Graph API では利用できない。

現行 main 用 MCP 最小設定は対応済みサーバーがないため提示できない。V2 ローカル接続は mcp.servers 配下の type: local と実サーバーの command 配列が前提。候補 PR [#1112](https://github.com/07egta/NODES/pull/1112) は設定生成、[#1431](https://github.com/07egta/NODES/pull/1431) は設定保持と引用、[#1162](https://github.com/07egta/NODES/pull/1162) は transport、[#1467](https://github.com/07egta/NODES/pull/1467) は合成接続スモーク、[#1113](https://github.com/07egta/NODES/pull/1113) は設計 E2E。確認時 open。実装・設定生成・合成通信・設計試験を複製しない。サーバー統合後に既存担当の実クライアント検証で接続・発見・切断を確認する。

## 6. 検証記録

ソース SHA、CLI の SHA256、OS/PowerShell 版、OpenCode 版、直接 CLI の2ケースの結果、クライアントの実行/承認/照合結果、終了確認を記録する。ローカルパス、資格情報、作品内容は公開しない。CLI ビルド/実行、Windows 実機、OpenCode 実クライアントの実行は本 PR 作成環境では未実施。公式仕様と基準ソースの静的照合のみ。CI 結果は PR に対象 SHA を明記する。未実行を合格扱いしない。

公開仕様（2026-12-09 確認）: [OpenCode V2 config](https://opencode.ai/docs/config/)、[permissions](https://opencode.ai/docs/permissions/)、[MCP servers](https://opencode.ai/docs/mcp-servers/)、[CLI commands](https://opencode.ai/docs/cli/commands/)。
