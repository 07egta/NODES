# 作品内ノード検索 — 回帰監査

対象: main `b6e148016e1a7a6c5827b76f21647addb8bc2685`。既存の Ctrl+F 実装を利用する fixture-only の変更。
関連: #634（完了済み）、#689（統合済み）。検索の共通ランキング・新規作成パレット・
コマンドパレット・座標変換・日本語 IME 実装は変更しない。

## 検証の契約

- 開いている `project.graph.nodes` のみ、格納順の NodeId を返す。
  表示名と種類（登録ラベル、キーワード、英語名）に対し、既存の正規化を使用。
  名前が同じでも別 ID を保持し、存在しない種類のノードを新規作成しない。
- UI の Ctrl+F から、確定済み日本語文字列を入力し、検索結果件数と最初の選択、
  Enter/下矢印、Shift+Enter/上矢印による往復と循環、別種類の検索を確認する。
- 選択 ID と fit_selection_requested を確認した後、実際の GraphCanvas::show に
  渡し、選択対象の画面内表示・離れた候補間の pan 変化を検証する。
  グラフ全体（名前・ID・位置・配線を含む）は比較し、dirty は変わらないことを確認する。
- 空文字と検索結果なしは異なる表示。結果なしで Enter/矢印を押しても
  選択や視点を動かさず、Esc で検索を閉じる。
- 200 ノードの一致順と改名後の再検索を、時間閾値なしで検証する。

## 再現

```sh
cargo test --locked --bin NODES app::graph_find_tests
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
```

既存 Check workflow は develop/** の push と pull_request で全ターゲットを検証する。
PR イベントのチェックアウトが merge SHA の場合は、PR head SHA の push 実行と区別する。

## 境界

- #1325 は IME preedit/確定の別作業。ここでは確定済み日本語テキストの入力のみ。
- #891 はキャンバス選択配置、#1646 は新規作成検索の表示。各 PR の実差分を確認し、
  本変更は既存実装へのテスト用モジュール登録と独立 fixture のみとする。
- クラスター定義の内部を横断する検索、任意の Unicode 正規化、検索結果一覧 UI、
  作品をまたぐ検索は既存 Ctrl+F の保証範囲外。数値検索は #689 の既存 fixture が扱う。
- 実機 Windows の入力・画面表示・200 ノードの応答時間は未計測。
  ローカル Rust ツールチェーンなし、直接 git 接続は DNS 失敗。
  CI 実行状況は Draft PR に対象 SHA とともに記録する。
