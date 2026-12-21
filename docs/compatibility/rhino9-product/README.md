# Rhino 9 製品比較・検証基盤 v1

基準 main: `b6adb9e7688104acc1971ac87c617ca8b9fc0699` (2026-12-07 確認)。公式比較対象: Rhino 9 SR1 (9.1.26314、2026-12-04 公開)。SR2 RC は対象外。公式の機能説明は製品仕様の範囲であり、非公開アルゴリズムや数値精度の根拠ではない。実測した Rhino のビルドは **なし**。

## ファイルと判定

- [matrix.json](matrix.json): 10 分野 58 項目、状態、公開仕様 URL、main の証拠パス・根拠種別、関連 PR、優先度、ギャップ、再現手順。実装済み 3、部分実装 30、未実装 3、検証不能 22。すべて静的調査であり、完全上位互換の割合ではない。
- [scenarios.json](scenarios.json): 建築、工業設計、彫刻、デジタルファブリケーションの 6 シナリオ（既存の編集可能な .morph を 5 件再利用、点群合成の手順を 1 件追加）。既存テストの自動部分と手動製品受入検証を区別する。
- [開発者用ランナー](../../../scripts/check_rhino9_product.py): Python 3.9+ 標準ライブラリのみ。JSON の整合性、根拠パスと基準 SHA、既存 Rust 統合テストの起動、実行結果とログのハッシュを扱う。製品のランタイム依存は増えない。Rust で同じ補助処理は可能だが、既存 Python 検証ツールと同じ開発用の境界とする。

実装済みは **限定した契約の実装が確認できた** ことだけを指す。部分実装は関連する機能の一部の根拠がある状態で、未検証の機能を含み得る。未実装は基準ソースの明示的な拒否または既存設計文書に根拠がある場合のみ。検証不能は情報不足であり、未実装とは別。ファイル名・PR タイトルだけで実装済みにしない。コードレビューと同じ SHA の実行、Rhino の同条件実行、実機造形は独立した証拠である。

根拠 URL は `https://github.com/07egta/NODES/blob/<baseline.main_sha>/<evidence.path>` で参照する。path_indexed は存在のみ確認。source_reviewed / document_reviewed / test_source_reviewed は今回読んだ範囲の静的証拠であり、全ファイルや全テストの監査ではない。既存 [3DM Tier 証拠台帳](../../development/RHINO9_COMPATIBILITY.md) は上書きしない。その古い PR 状態は最新の統合状態とは異なる（#853、#854、#883、#929 は統合を確認。#918、#879 は未統合）。

## 検証手順

リポジトリの完全な履歴を取得して、作業ツリーを clean にする。以下は開発環境のみで実行する。

```sh
python3 -B scripts/check_rhino9_product.py self-test
python3 -B scripts/check_rhino9_product.py lint --verify-paths
python3 -B scripts/check_rhino9_product.py run --scenario architecture.facade --out-dir ../nodes-evidence-facade
```

Windows の場合は `python3` を `py -3` または `python` に置き換える。出力ディレクトリはリポジトリ外の未作成パスを指定する。既存テストを 1 件ずつ選択し、終了コード 0 だけでなく実際に 1 件が実行・成功したことを確認する。自動テスト成功は手動ステップ・全 E2E・Rhino 互換の合格ではない。scan.reverse は手動のみ（自動は not_run で非 0 終了）。タイムアウトは既定 900 秒、最大 3600 秒。ログと result.json は出力先に残す。Git HEAD と入力ハッシュは実行時の値で、静的台帳の基準 SHA と区別する。検証ランナーは既存 CI と独立し、CI の必須チェックには追加しない。

手動検証では、シナリオ内の手順・期待値と観測値、単位・公差、デバイス・OS・実行ファイル/入力のハッシュ、NODES commit、Rhino 実際の build、スクリーンショット/出力/ログ、未対応機能、再現操作を結果に添付する。期待値は解析解またはプロジェクト提案の公差であり、Rhino 固有の公差と断定しない。手動ステップを省略した場合は未実行のままにする。既存の記録を昇格する際は新しい基準 SHA と証拠を残し、以前の実測を引き継いだように見せない。

## 対象外と調整

Issue #259、#261、#405、#407 はすべて Open で、クローズしない。#944 の実用設計 fixture、#1000 の GH 標準ノード oracle、#982/#983 の性能基盤と競合しないよう、既存 main のテストを呼ぶ。個別演算、パーサー、レジストリ、GPU、GH 対応率、性能測定基盤は変更しない。起動 1 秒未満、60 FPS、主要演算 10 倍は未計測の長期目標である。

今回の調査では取得した Open PR 一覧 3 ページ（100 + 100 + 96 件、次ページ 0 件）を確認したが、並行作業中のスナップショットであり全 PR の差分監査ではない。#944 のファイル範囲、主要な重複候補の PR 本文・状態、基準ツリーを確認した。既存証拠の参照は #944 等の未マージファイルに依存しない。

## 今回の検証記録

- GitHub 基準ツリー（2,214 entries、truncated=false）で参照 51 証拠パスと 5 fixture パスの存在を検査。重複 ID なし、シナリオから行 ID への参照整合。
- Python ランナーのローカル self-test 7 件成功（実際の Rust テストや Rhino ではない）。テスト済み Git blob: `820e8404122d46ef6e29db9c8d9fc75e5efc48d3`。
- この環境では cargo がなく、GitHub 直接 clone が DNS エラー。実データの Python lint --verify-paths、Rust fmt/check/clippy/test、NODES GUI/CLI、Rhino SR1、実機造形は未実行。GitHub API で保存。基準 SHA での全テストの成功を主張しない。

次の作業は P0 の厳密ソリッドと 3DM/STEP の実ファイル検証。まず同一 SHA の既存 CI を確認し、Windows で上記自動サブステップと手動 E2E を行う。Rhino 9 SR1 の実ライセンス環境と許諾済み fixture を使用する。
