# Ω098 — CI・配布物の完全性

基準 main: `ab17547975373da0faecff34fb2eb3cfb9d5b12a` (2026-11-29 JST).
AGENTS.md、CONTRIBUTING.md、Cargo.toml、NODE_COVERAGE.md、ROADMAP.md、STATUS.md、既存CI、ライセンス資料、vendor noticeを確認。main の Check run 46224023149 は着手時進行中。直前7件はキャンセル。
既存の Ω48 の release_archive.py とテストを再利用する。#105 は closed/unmerged。公開リリースやインストーラーを変更せず、既存 Check の Windows ZIP の検証接続と provenance を対象とする。他担当の変更・マージは行わない。

## 方針
- CI の checkout SHA と実際の HEAD を比較する。PR の merge SHA と head SHA を混同しない。
- 既存の Linux → Windows gate を保持し、両者成功後に検証済み開発ZIP・SHA256をアップロードする。公開リリースは行わない。
- Windows ZIP は既存の release_archive.py と既存テストを利用。既存 artifact 名を維持し、CLI、notice、Cargo.lock と最新の依存宣言監査を含む。
- ライセンス宣言の監査は法的承認ではない。脆弱性DB監査・標準SBOM・独立ビルドのバイト一致は別途の課題。
- Python は既存開発補助のみ。アプリ実行時依存は追加しない。

## 公式参照
- https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows — PR merge SHA の意味。
- https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax — needs と失敗時の後続停止。
- https://doc.rust-lang.org/cargo/commands/cargo-metadata.html — --locked と metadata の範囲。
- https://rustsec.org/ — 脆弱性DBの次段階の調査起点。

初期状態: 実装・検証未完了。ローカル環境に Cargo/Rust がなく、直接 GitHub 接続は DNS エラー。GitHub connector を使用する。
