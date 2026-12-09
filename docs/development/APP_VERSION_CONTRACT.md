# アプリバージョン整合性（Windows 優先）

基準 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`（2026-12-09 JST、#1839 マージ後）。

## 現状と契約

| 項目 | 基準 main の状態 | 今回の対応 |
| --- | --- | --- |
| Cargo package | nodes 0.1.0 | 唯一の数値情報源のまま |
| GUI ヘルプ | CARGO_PKG_VERSION を表示 | 正式版かどうかは未確認である旨を表示 |
| GUI 実行ファイル | バージョン専用コマンドなし | 起動・作品読込をせず `--version` で JSON を出力 |
| CLI | cli_version=1 / api_version は契約番号 | `--version` の result.app_version を追加。既存レスポンス・契約番号は維持 |
| Check の Windows ZIP | BUILD-MANIFEST.json の version は Cargo metadata 由来、channel=development | 展開済み実行ファイルと manifest の照合テストを追加（明示実行） |
| Windows static CRT candidate | MANIFEST.json は source / build_id / files、BUILD-INFO は development candidate。アプリ版の明示なし | #1116 / #870 と配布実装が重なるため変更しない。不足として記録 |
| Linux Check artifact | BUILD-INFO は development build と SHA / target を記録、アプリ版の明示なし | 未対応として記録 |
| Windows Explorer / インストーラー | PE VersionInfo / ARP DisplayVersion の供給は確認できない | 未検証・対象外。OS 表示の保証なし |
| 公開 Releases | 取得時点で旧 Morphlet 名を含む v0.1.0 のみ | 同じ番号であっても現在の build を正式版と扱わない |

Cargo のバージョン番号はリリース資格の証明ではない。両実行ファイルは
`release_status: "unverified"` を返す。これは配布 channel の宣言ではなく、
このコマンドでは正式公開の証拠を確認していないという意味。
開発配布の manifest の channel は既存の development のまま。
同じアプリ版の別 SHA もあり得るため、バージョン照合はバイナリ出自や
ハッシュ、署名、正式リリース認証の代替ではない。

## 再現手順

1. `cargo fmt --all -- --check`
2. `cargo test --locked --bin NODES app::release_info::tests`（オフライン GUI フレーム）
3. `cargo test --locked --test app_version_contract`（両バイナリ、バージョン一致、不正引数）
4. Windows では `cargo build --release --locked --bins` の後、
   PowerShell から `& .\target\release\nodes-cli.exe --version`。
   GUI exe は GUI subsystem のため通常の端末に出力される保証がない。
   出力を取得するには `Start-Process -FilePath .\target\release\NODES.exe -ArgumentList '--version' -RedirectStandardOutput version.json -Wait`。
   新規バージョン照会でウィンドウ・プロジェクトを開かないことも確認する。
5. Check で生成された **信頼済みの** Windows ZIP を既存 release_archive.py の手順で
   ハッシュ・対象 SHA 照合後、任意の新規フォルダーへ展開する。
   対象のソースと同じ checkout で
   `$env:NODES_APP_VERSION_PACKAGE_DIR = 'C:\path\to\extracted'`
   を設定し、`cargo test --locked --test app_version_contract extracted_windows_zip_reports_manifest_version -- --ignored`
   を実行する。manifest または exe が欠落していれば失敗し、既定テストの成功に含めない。
   旧 GUI は --version に未対応の場合があるため、プロセスは20秒で停止する。
   Static candidate は BUILD-MANIFEST.json がないためこの検査の対象外。別途配布担当と調整する。

## 重複と検証状況

- #870 は src/main.rs の --reset-settings、#1116 は配布 channel/manifest と更新・同梱を担当。
  #1446/#1960/#1976 は実配布ライフサイクル・バイナリ出自・ビルド対照を担当。
  #1124/#1131/#1169/#1476/#1126 は CLI の別コマンドを担当。
  既存 PR の同じ機能は再実装せず、共有ファイルの隣接差分は統合時に再確認する。
- 配布形式、workflow、NSIS、Cargo.toml/lock、既存 CLI/API version を変更しない。
- GitHub 固定 SHA のソース、関連 PR ファイル・該当 diff を確認済み。
  ローカルに Rust/Cargo/rustfmt/PowerShell がなく直接 Git 接続もできないため、
  Rust fixture・Windows 実行・ZIP の実測は未実施。Draft CI の結果を別記する。
