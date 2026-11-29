# Ω093 AI支援・安全なグラフ編集

着手: 2026-11-29 JST / ChatGPT / base ab17547975373da0faecff34fb2eb3cfb9d5b12a

## 担当範囲
既存 `src/graph_api.rs` の capability allowlist、バージョン付き JSON、型・循環・範囲検証を再利用する。自然言語からの出力は信頼しない。まずローカルで候補を構築し、変更前のスナップショットと候補を結び付け、明示承認なしに元グラフを書き換えない小さな Rust API を実装する。既存 registry、保存 schema、CLI の互換契約は変更しない。Ω089/090/091/092 の共有機構と競合しないようにする。SolidCraft の幾何実装は今回変更しない。

## 公開資料（2026-11-29 確認）
- https://www.rhino3d.com/en/for/ai/ — Rhino 9 標準搭載と Rhino 8 の Rhino-MCP-Platform 3.0+ を区別。既存ドキュメントと GH 定義を編集できる公開機能を比較対象とする。RhinoAI の実装コードは参照しない。
- https://www.rhino3d.com/en/features/rhino-ai/ — Python/C# 実行も提供されるが NODES の AI 計画では任意コード実行を公開しない。
- https://genai.owasp.org/llm2026/llm032026-excessive-agency/ と https://genai.owasp.org/llm2026/llm012026-prompt-injection/ — 権限最小化、モデル出力を未信頼として扱うこと、実行前の承認を採用。キーワードフィルタだけを安全境界にしない。

## 状態
開始時点: main を固定 SHA で取得、AGENTS/CONTRIBUTING/Cargo/coverage/roadmap/status/graph API を確認。オープン PR 一覧に同テーマのタイトルは見当たらない（検索範囲内）。ローカル環境は git の GitHub DNS 解決不可、cargo/rustc は PATH 上になし。許可済み GitHub API でドラフト PR に保存し、CI の実結果を確認する。GUI・実モデル通信は未検証。
