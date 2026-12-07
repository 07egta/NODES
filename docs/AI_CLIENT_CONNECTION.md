# 外部AI接続設定アダプター（開発中）

Issue #1030 / #1040。基準 main: b6adb9e7688104acc1971ac87c617ca8b9fc0699。
#809 (旧 MCP preview)、#943 (nodes-agent 新プロトコル)、#945 (計画層) の実差分を確認。#1031 のサーバー統合とは独立し、サーバー実行ファイル・引数は利用者が選択する。現行 main には nodes-cli はあるが stdio MCP バイナリは未統合。nodes-cli を MCP サーバーとして登録しない。

担当: 独立 Rust バイナリの設定 UI、JSON/JSONC 設定の安全な変更、手動設定、検証。実クライアントは未導入で、CI と実機試験は未確認。OpenCode V2 の mcp.servers と V1 の mcp 直下は混ぜない。

公式資料（2026-12-07 確認）:
- https://opencode.ai/docs/mcp-servers
- https://opencode.ai/docs/config
- https://opencode.ai/docs/migrate-v1
- https://code.claude.com/docs/en/mcp
- https://developers.openai.com/codex/mcp
- https://cursor.com/docs/context/mcp （現行 Grok Build 公式資料へリダイレクト）
