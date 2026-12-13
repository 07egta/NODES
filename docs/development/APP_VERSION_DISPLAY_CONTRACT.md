# アプリバージョンの表示と配布情報の照合

基準 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`。これはリリース承認ではない。

## 参照元と監査結果（基準ソースの静的確認）

| 対象 | 参照元・判定 |
| --- | --- |
| アプリ | Cargo.toml の root package version = 0.1.0。 |
| GUI 実行ファイル | src/app/release_info.rs のコンパイル時 CARGO_PKG_VERSION。旧表示はビルドの由来を説明しない。 |
| CLI 実行ファイル | 基準にはアプリバージョン照会がなく、CLI_VERSION = 1 と graph_api::API_VERSION はプロトコル用。 |
| Check Windows ZIP | .github/workflows/windows.yml は Cargo metadata --locked の root version を scripts/release_archive.py に渡す。生成 BUILD-MANIFEST.json は schema 1、channel=development、version、source_sha とファイルハッシュを記録。BUILD-INFO.txt は開発ビルドとコミットを示すがバージョンを含まない。 |
| Check Linux TAR | BUILD-INFO.txt は development build とコミットを示すがバージョンを含まない。 |
| 静的 CRT Windows 候補 | scripts/windows_distribution.py の MANIFEST.json は source と build_id を使用。通常 Check ZIP の schema 1 と同一とみなさない。 |
| 旧配布 | GitHub Releases v0.1.0 (2026-11-26) の Morphlet-0.1.0-Windows-x64.zip と、ルートの旧 Morphlet BUILD-MANIFEST.json は現行ビルドの証明ではない。 |

## 修正後の契約

- GUI の既存ヘルプには「ビルドのアプリバージョン」と表示し、バージョン番号だけで正式リリースと判定できない旨を併記する。
- `nodes-cli version` と `nodes-cli --version` は既存の JSON 応答形式で result.app_version を返す。result.release_channel は null（実行ファイル単体では配布チャネル未確認）。CLI/API プロトコル番号は変更しない。
- Cargo.toml、Cargo.lock、既存配布形式・workflow、インストーラー、タグ、公開リリースには変更しない。チャネルをアプリの SemVer や debug_assertions から推測しない。

## 再現手順

```powershell
cargo test --locked --bin NODES app::release_info::tests
cargo test --locked --test app_version_display_contract
cargo build --release --locked --bins
.\target\release\nodes-cli.exe --version
```

通常 Check Windows ZIP を展開し、そのディレクトリを開いて以下を実行する（新コマンドを含む候補が必要）。

```powershell
$manifest = Get-Content -Raw BUILD-MANIFEST.json | ConvertFrom-Json
$receipt = .\nodes-cli.exe --version | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or -not $receipt.ok) { throw 'CLI version unavailable' }
if ($receipt.result.app_version -cne $manifest.version) { throw 'Version mismatch' }
if ($manifest.channel -cne 'development') { throw 'Unexpected channel' }
$manifest | Select-Object version, channel, source_sha
```

同一 ZIP の NODES.exe を開いてヘルプの表示値を確認する。ZIP のハッシュ・source SHA の照合は既存 release_archive.py と別の配布監査で行う。同じ version だけでは同一ビルドの証明にならない。Windows PE の VERSIONINFO と GUI 実機表示、旧公式 ZIP、静的 CRT 候補については本作業環境で実測していない。Linux は `./nodes-cli --version` と BUILD-INFO.txt の開発表示を別々に確認する。

## 先行 PR との境界

#1898 は About UI、#1116 は配布チャネル・インストーラー、#1446/#1960/#1976 は成果物のライフサイクル・由来・ペア監査。本変更は既存 release_info と CLI の版照会だけを対象にする。#1124/#1131 は CLI の別コマンドを変更するため統合時に差分衝突を確認する。
