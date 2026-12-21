# アプリバージョン整合性 — GUI exe と配布物の補完検証

基準 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`（2026-12-09 JST）。
並行して開始された先行 Draft PR #2034 を再確認し、同 PR が担当する
GUI Help と CLI のバージョン照会を本 PR から取り除いた。
本 PR は GUI 実行ファイルの照会と統合・配布物の実行 fixture のみ。

## 基準 main の監査と担当分離

| 項目 | 基準 main の状態 | 対応 |
| --- | --- | --- |
| Cargo package | nodes 0.1.0 | 唯一の数値情報源を維持 |
| GUI ヘルプ | CARGO_PKG_VERSION を表示 | #2034 が正式版判定不可の注記を担当 |
| GUI 実行ファイル | バージョン専用コマンドなし | 本 PR: 起動・作品読込をせず --version で JSON 出力 |
| CLI | cli_version=1 / api_version は契約番号 | #2034 が version / --version と app_version を担当 |
| Check Windows ZIP | BUILD-MANIFEST.json の version は Cargo metadata 由来、channel=development | 本 PR: 両実行ファイルと manifest の照合 fixture |
| Windows static CRT candidate | MANIFEST.json は source / build_id / files、BUILD-INFO は development candidate。app version の明示なし | #1116/#870 と調整が必要、変更なし |
| Linux Check artifact | BUILD-INFO は development build と SHA / target を記録、app version の明示なし | 未対応 |
| Windows Explorer / インストーラー | PE VersionInfo / ARP DisplayVersion の供給は確認できない | 未検証・対象外 |
| 公開 Releases | 取得時点で旧 Morphlet 名を含む v0.1.0 のみ | 同じ番号でも現行 build の正式公開を証明しない |

GUI exe の JSON は #2034 の CLI result と同じ app_version と
release_channel:null。これは配布 channel を確認していないという意味。
同じアプリ版の別 SHA もあり得るため、バージョン照合はバイナリ出自、
ハッシュ、署名、正式公開の証明とは別。配布形式や workflow は変更しない。

## 再現手順

1. `cargo fmt --all -- --check`
2. `cargo test --locked --test app_version_contract` — GUI exe の実行、余分な引数の拒否。
3. #2034 を統合済みの checkout に対して
   `cargo test --locked --test app_version_contract integrated_compiled_binaries_report_matching_versions -- --ignored`
   — 両実行ファイルの app_version、release_channel、CLI envelope を照合。
   #2034 未統合の checkout では成功を期待しない。
4. Windows の `cargo build --release --locked --bins` 後、
   `& .\target\release\nodes-cli.exe --version`（#2034 統合後）。
   GUI exe は Windows GUI subsystem のため通常端末への stdout 表示は保証されない。
   `Start-Process -FilePath .\target\release\NODES.exe -ArgumentList '--version' -RedirectStandardOutput version.json -Wait`
   で stdout を取得し、ウィンドウ・作品を開かないことを確認。
5. 両 PR の実装を含む Check の **信頼済み Windows ZIP** を既存 release_archive.py の
   手順でハッシュ・対象 SHA 照合後、新規フォルダーに展開。同じソースの checkout で
   `$env:NODES_APP_VERSION_PACKAGE_DIR = 'C:\path\to\extracted'` を設定し、
   `cargo test --locked --test app_version_contract extracted_windows_zip_reports_manifest_version -- --ignored`
   を実行。manifest 欠落・version 不一致・exe 不一致は失敗とする。
   ignored テストは既定 CI の合格に含めない。旧 GUI の起動による無限待機を避けるため
   probe は20秒で停止する。static candidate の別 manifest は対象外。

## 重複・検証

- #2034: 同時作業で先に作成されたため優先する。Help/CLI の重複差分を取り除き、
  GUI exe の出力形式を #2034 の実際の diff に合わせた。統合照合には #2034 が必要。
- #870 は src/main.rs の --reset-settings と別分岐。#1116 は配布 channel/manifest/update、
  #1446/#1960/#1976 は配布・出自監査、#1898 は About UI。本 PR はこれらを再実装しない。
- Cargo.toml/lock、NSIS、既存 workflow、配布形式、CLI/API protocol version は変更しない。
- ローカルに Rust/Cargo/rustfmt/Pwsh がなく直接 Git 接続もできないため、ビルド・fixture・
  Windows 実機・配布 ZIP の実測は未実施。CI の対象 head と結果は PR に記録する。
