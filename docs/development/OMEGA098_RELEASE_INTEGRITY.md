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

## 継続作業 — checkout と配布物の依存証拠の一致

- 再調査 main: `c5692ebdcc1f103685b76e97345651e6630872b2`。基準 main からの13コミットは計算ポリシー・UI・GH部品等で、対象CI/配布スクリプトとの重複なし。既存PR #226 を継続し、他担当の変更や main は操作しない。
- 既存 head `475e958d4300d929ba99ff8453500d85cadac495` の [Check run 46225550769](https://github.com/07egta/NODES/actions/runs/46225550769) は Linux job 成功（fmt、check、Clippy、test、build、既存アーカイブテスト、依存宣言監査）。Windows は確認時進行中。これは追加変更の検証結果ではない。
- 旧ZIP互換を保つため既存 pack/verify に任意の `--lock-sha256` を追加し、通常の Windows CI は必ず指定する。checkout の Cargo.lock の独立ハッシュと ZIP 内の検証済みハッシュ、依存宣言 JSON のハッシュ、BUILD-INFO の Commit/Target を照合。欠落・重複 JSON キー・不整合を拒否。pack 内の検証が失敗すれば出力と sidecar を公開しない。実アプリや依存関係は変えない。
- Python 3.13.5 のローカル fixture で新規 release_evidence.py の12テストが成功。Git blob の照合予定値: 実装 `2ec93f65f7e3efec64bf35b7901e3a76410c5daa`、テスト `69e167f0580acf60298b13c3b381378b1410589f`。既存 pack との統合2テスト、Windows/新SHAの全ゲート、成果物ダウンロードとロールバックはCI待ち。ローカル Cargo/Rust 不在、GitHub clone DNS失敗。
- 旧利用者向けの展開ディレクトリ artifact 名は維持。独立検証対象は Windows ZIP + .sha256。内部ハッシュは真正性署名、依存ライセンス承認、リンク済みバイナリ監査、完全なSBOMやバイト一致ビルドの証明ではない。
- 次の優先順: 新SHAの Linux/Windows 成功 → artifact ダウンロード・チェックサム・実checkout SHAを照合 → 署名付き provenance と標準SBOM → RustSec DBの版付き脆弱性監査 → 旧SHA成果物への復帰演習。既知脆弱性の有無は未確定。公開リリースはまだ作成しない。
- 公式資料: https://doc.rust-lang.org/cargo/commands/cargo-metadata.html (locked metadata と対象範囲)、https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations (署名付き provenance には追加権限・信頼境界が必要なので今回は導入しない)、https://rustsec.org/ (Cargo.lock を advisory DB と照合する次工程)。
