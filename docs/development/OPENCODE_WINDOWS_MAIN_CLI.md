# Windows: OpenCode V2 の承認付き catalog 呼出と応答境界

基準 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`（2026-12-09 確認）。**手動利用の一般手順は先行 Draft [#2017](https://github.com/07egta/NODES/pull/2017) を優先する。** 本資料は同時並行作業の重複を避けるため、AI の shell 呼出に対する承認、catalog のポートキーとエラー契約の確認だけに限定する。合成 Graph API 編集、TUI の ! 手動モード、成果物保存/再読込は #2017 の担当。本資料の合格条件は実測ではなく期待値である。

## 前提と対象外

[CLI 公開契約](../CLI.md)、[CLI 実装](../../src/bin/nodes-cli.rs)、[Graph API](../../src/graph_api.rs)、[README](../../README.md) の基準ソースを確認した。現行 main に専用 MCP サーバー入口はなく、nodes-cli.exe は一回実行のコンソールである。MCP に登録しない。GUI ライブ編集、MCP 接続/切断や AI の設計能力を保証しない。#1112/#1431 は設定アダプター、#1162 は MCP transport、#1467 は合成 stdio 接続、#1113 は設計 E2E が担当。

## 1. 承認付きの最小プロジェクト設定

#2017 の準備手順または CLI.md を参照し、対象 SHA からビルドした nodes-cli.exe を、実作品・他の MCP・個人の認証情報を持たない新規作業フォルダー（使い捨て Windows アカウント/VM 推奨）へ用意する。追加 fixture は基準 SHA にないので、この PR の head から取得する。ソース SHA、exe SHA256、Windows/PowerShell/OpenCode V2 の版を記録する。必要な DLL が不足する場合は公式の配布手順を優先する。OpenCode のモデル利用には別途本人の承認と必要な認証があり、CLI 自体のオフライン性は OpenCode のオフライン性を意味しない。

本資料の [opencode.json](fixtures/opencode-main-cli/opencode.json) は V2 専用で shell 実行前の確認と直接 edit ツールの拒否を指定する。#2017 のスキーマのみの設定に上書きして混ぜず、別の新規フォルダーにコピーする。MCP 登録、URL、モデル、トークン、権限の自動許可は含まない。

親フォルダー、.opencode、global、system、agent 設定との合成に注意。実効権限を本人が確認し、未知の MCP や自動許可がある場合はクライアント起動前に中止する。この設定は OS の隔離や全書込みの禁止ではない。shell 自体は書込み可能なので、承認するコマンドは catalog に限定する。V1 にコピーしない。

## 2. 追加の catalog 契約 fixture

[catalog-expectation.json](fixtures/opencode-main-cli/catalog-expectation.json) は正常応答の number/value と add/a,b のポートキー、および catalog への余分な引数に対する usage エラーを定義する。全ノード数や全カタログは固定しない。

PowerShell から実行する。既存の作品・設定は変更しない。以下では作業フォルダーに nodes-cli.exe、別の取得元フォルダーに catalog-expectation.json があるとする。先に取得元への絶対パスを `$fixture` に設定する。

```powershell
$cli = (Resolve-Path .\nodes-cli.exe).Path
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

PowerShell 7 の native-command error 設定で非ゼロ終了が例外になる場合は専用セッションの設定を確認し、負の対照の終了コードを記録する。CLI 単独の合格は OpenCode 経由の合格ではない。

## 3. AI からの承認付き確認

作業フォルダーで `opencode --version` を記録し、V2 と実効設定を確認してから `opencode` を起動する。#2017 の手動 shell モードとは異なり、対話 UI で「作業フォルダー内の nodes-cli.exe の catalog だけを実行し、終了コード、cli_version、api_version、command、ok、number/value と add/a,b の有無を報告。作品や設定は変更しない」と指示する。実際に提示された shell コマンドを確認し、catalog の一回の実行のみ許可する。PowerShell なら `& '.\nodes-cli.exe' catalog`。別 shell なら対応する引用規則を使う。出力が長い場合は必要項目だけを shell 内で JSON から抽出する。会話の要約ではなく実際のツール記録を照合する。

別の新規セッションで同じ操作の承認を拒否し、CLI が実行されないことを観察する。恒久許可を付与しない。承認画面が出ない、コマンドが実行されない、出力/拒否を観測できない場合は未確認または失敗と記録する。拒否は OpenCode の権限判断、usage エラーは CLI の応答であり区別する。

CLI は持続的な接続を残さない。進行中のコマンドはクライアントから中止して終了を確認し、OpenCode を閉じる。新規フォルダーだけを不要なら削除する。既存設定や資格情報を変更しない。MCP の切断は別機能であり本 fixture は登録を行わない。MCP 設定の一般手順は #2017 と公式資料を参照。

## 4. 記録と制限

catalog は Graph API が許可するノード/ポート一覧（全 GUI 機能ではない）。validate/evaluate/diagnose/diff、build/apply、export-stl 等の利用範囲・終了方法は CLI.md と #2017 を参照し、本 fixture から書込み系は呼ばない。MCP connected や GUI 同期を証明したことにしない。

記録: 対象 SHA、CLI の SHA256、OS/PowerShell/OpenCode 版、直接 CLI の2ケース、AI shell の承認/拒否/実行/結果、終了確認。資格情報・個人のパス・実作品を公開しない。作成時は公式仕様と基準ソースの静的照合のみ。Windows、CLI、OpenCode 実行、承認/拒否は未実施。CI は PR head の結果と区別する。

公開仕様（2026-12-09 確認）: [V2 config](https://opencode.ai/docs/config/)、[permissions](https://opencode.ai/docs/permissions/)、[MCP servers](https://opencode.ai/docs/mcp-servers/)。
