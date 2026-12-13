# 外部AI接続の独立スモークテスト（合成サーバー）

Refs #1029 / #1030 / #1040。設定アダプター #1112、設定保持・Windows引用符回帰 #1431、MCPサーバー #1162、設計E2E #1113 の実装は変更しない。本fixtureはクライアントから **別プロセスの起動・legacy MCPハンドシェイク・ツール発見・固定応答** までを確認する。実NODES、実LLM、GUI連携、編集権限、出力を検証するものではない。

## Windowsで最短の確認（OpenCode V2優先）

Python 3.11以上は開発用fixtureにだけ必要。NODES本体と通常配布には不要。信頼できるクライアントを公式配布元から導入済みの、他のMCPや認証情報を持たない使い捨てWindowsアカウント/VMを使用する。マシン全体の管理者設定、親フォルダーの設定、クライアントによるネットワーク接続を本スクリプトは隔離しない。クライアントは自動起動しない。実作品やAPIキーを使わない。

リポジトリ直下から PowerShell で実行する。`$fixture` は存在しない新規パスとする。すべてのファイルは新規のfixtureフォルダー内に生成する。

```powershell
$script = (Resolve-Path .\scripts\ai_client_connection_fixture.py).Path
$fixture = Join-Path $env:TEMP ('NODES-ai-' + [guid]::NewGuid().ToString('N'))
python $script prepare $fixture --client opencode-v2
Push-Location (Join-Path $fixture '接続 テスト')
opencode --version
opencode mcp list
Pop-Location
python $script report $fixture
```

`report` が `stage: discovered` 以上、終了コード0なら合成サーバーのツール一覧応答まで到達した記録がある。OpenCode自身の一覧にも nodes が接続済みと表示されることを別に確認する。`launched` だけでは接続成功ではない。`--require called` は同じプロジェクトの対話UIで `fixture_ping` が実際に呼ばれ、`fixture-ok` が返った場合のみ成功する。モデル利用は任意で、必要な場合のみクライアント側で認証する。合成サーバーはOpenCode V2のmodern discoveryを拒否し、既定autoのlegacyフォールバックを試せるようにする。modern対応を証明しない。

## 実際の設定生成UIの検査

新しい `$fixture` に対し `python $script prepare $fixture --client opencode-v2 --adapter` を実行。プロジェクトは空で、出力の `command` 配列の先頭を信頼済みMCP実行ファイル、残りを1行1引数として #1112 の `nodes-ai-connect` に入力する。実際のパスに置き換え、プロジェクト単位を選択し、プレビューを確認して承認する。上記の `Push-Location` 以降を実行。再登録・解除は同じ隔離プロジェクトで試す。`prepare` を再実行する時は必ず新しいパスを使う。`--adapter` なしは比較用の独立生成fixtureであり、製品の設定生成を通ったことにはならない。

## 他クライアントと診断

| `--client` | 設定 | 手動確認 |
| --- | --- | --- |
| `opencode-v1` | `opencode.json`: `mcp.nodes` | `opencode --version` / `opencode mcp list` |
| `claude` | `.mcp.json`: `mcpServers.nodes` | `claude --version` / `claude mcp get nodes`。必要なら本人がworkspace trustとproject approvalを確認 |
| `codex` | `.codex/config.toml`: `[mcp_servers.nodes]` | `codex --version` / `codex mcp list` / 対話UIの `/mcp`。listは設定一覧のみの場合がある |
| `cursor` | `.cursor/mcp.json`: `mcpServers.nodes` | Cursor/Grok Buildの設定UI、MCP Logs、ツール一覧。版差は記録 |

各クライアントは別の新規fixtureにする。プロジェクトの登録を勝手に許可しない。`--fault` は合成サーバーが起動直後に終了する負の対照。`not_launched` は未登録、承認待ち、実行ファイル・設定場所、または接続チェックが単なる一覧である可能性。`launched` は起動しただけ、`initialized` は初期化応答まで、`ready` は初期化通知まで、`discovered` はツール一覧応答まで、`called` は固定ツール応答まで。応答をクライアントが受理したかはクライアント画面も確認する。ログは同一プロセス内の順序を検証し、複数プロセスのイベントをつないで成功とはしない。

診断の共有には `report` のJSONとクライアント名/版、OS、検証対象コミットSHA、UI側の結果のみを記録する。`prepare` のローカル出力、fixture.json、設定ファイル、rawログ、環境変数、キー、認証情報は公開しない。記録はローカルで改変可能であり、第三者による証拠認証ではない。終了コードは0=要求した合成段階に到達、1=未到達、2=不正な入力/証拠。クライアントを閉じた後、不要な新規fixtureフォルダーを自分で削除する。

## 合格基準と依存

- `python scripts/test_ai_client_connection_fixture.py -v` は実Python子プロセスと合成要求のみ。Linux/Windowsの自動テストであり、実クライアントとは区別。
- 各実クライアントの版、Windows上の登録/再登録/解除、UI側の接続・発見を記録するまでは #1030/#1040 を完了扱いしない。
- #1162等の統合後、合成サーバーを実際の `nodes-agent` に置き換えた別試験と #1113 の受入試験を実行する。花器の生成・変更・エラー修正・保存・出力は本fixtureの対象外。#1029は未完。
- 公式資料（2026-12-08確認）: [OpenCode MCP](https://opencode.ai/docs/mcp-servers/) / [OpenCode config](https://opencode.ai/docs/config/) / [Claude Code](https://code.claude.com/docs/en/mcp) / [Codex](https://developers.openai.com/codex/mcp) / [Cursor MCP](https://cursor.com/docs/context/mcp)（Grok Buildの資料へ転送）。
