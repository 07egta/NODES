# アプリバージョンの整合性（独立監査）

基準 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`。
Draft / 正式配布の承認ではない。

## 既存の情報源と判定

| 表示・情報源 | 基準 main の静的確認 | 本変更 |
| --- | --- | --- |
| Cargo.toml の package.version | 0.1.0 | 変更なし |
| GUI ヘルプ (src/app/release_info.rs) | CARGO_PKG_VERSION を表示、正式版の判定を説明しない | ビルドバージョンと明示し、番号だけで正式版か判断できないと表示 |
| nodes-cli | cli_version=1 と api_version は契約番号。アプリバージョン専用照会なし | --version の結果に app_version と release_status=unverified。既存応答の契約を維持 |
| NODES.exe / NODES | 既存 startup-error.log は CARGO_PKG_VERSION を含むが、独立したバージョン照会なし | --version で GUI 起動前にビルドバージョンを照会。余分な引数は拒否 |
| 通常 Check Windows ZIP | .github/workflows/windows.yml が Cargo metadata のルート package.version を scripts/release_archive.py に渡す。BUILD-MANIFEST.json の version と channel=development、source_sha が別項目 | 形式・ワークフロー変更なし。独立 fixture で version と channel を照合 |
| 静的 CRT Windows distribution | scripts/windows_distribution.py の BUILD-INFO.txt は development candidate、MANIFEST.json は source/build_id/PE imports/files。version 項目なし | 未対応を記録。#1116 の配布チャネル担当に引き継ぐ |
| Windows Explorer の EXE プロパティ、NSIS DisplayVersion | root build.rs は見つからず、packaging/windows/NODES.nsi に DisplayVersion はない。実 PE VERSIONINFO は未検査 | 新規 resource compiler・NSIS 変更なし。Windows Explorer のプロパティ表示は未確認 |

Cargo の release profile は最適化設定であり、正式公開の証拠ではない。
同じ 0.1.0 でも別 SHA のビルドはあり得る。
README の旧公開版リンクも現在の開発成果物とは区別されている。
公開タグの実体と古い ZIP の実バイトはこのタスクでは独立に検査していない。

## 再現手順

```sh
cargo fmt --all -- --check
cargo test --locked --bin NODES app::release_info::tests
cargo test --locked --test app_version_consistency
cargo build --release --locked --bins
```

Windows PowerShell では `target\release\nodes-cli.exe --version` を利用する。
JSON の `result.app_version` は Cargo のコンパイル時値、`cli_version` と
`api_version` は独立した API/CLI 契約番号。`release_status=unverified` は
その実行ファイル自身から正式公開を判定しないという意味であり、
開発版・正式版いずれかの断定ではない。
NODES.exe は GUI subsystem なので直接コンソールに表示されない場合がある。
プロセスの標準出力をパイプで取得する fixture で確認する。

### 実際の通常 Check Windows ZIP（任意の別ゲート）

1. 同じ検証対象の checkout SHA と Check run を記録する。GitHub artifact digest、
   ZIP・内部 manifest の SHA および全ファイルハッシュを既存の
   `scripts/release_archive.py verify` と #1976 の独立監査で照合する。
2. 信頼済みの ZIP を新規ディレクトリに展開する。
3. そのディレクトリを `NODES_VERSION_PACKAGE_DIR` に設定する。
4. `cargo test --locked --test app_version_consistency extracted_windows_check_package_versions_match -- --ignored --exact`
   を Windows で実行する。
5. GUI ヘルプを開き、ビルドバージョンと正式版判定の注意書きを確認する。

任意 fixture は同一候補の実行ファイルと manifest の version/channel を照合する。
同じ version だけでは source SHA の一致や正式配布、署名を証明しない。
旧公開 ZIP、静的 CRT/NSIS の実バイナリ、実 Windows GUI は未検証。

## 並行作業との分離

- #1898: About UI / build identity。app.rs / about.rs は編集しない。
- #1116: channel-separated packages、installer、portable update。配布基盤は編集しない。
- #1960 / #1976: Windows バイナリの由来・paired artifact のハッシュ監査。
- #1446 / #1689: lifecycle / session acceptance。既存の実行確認を置換しない。
- #1750: 診断収集。startup-error.log の形式は変更しない。

変更は Cargo version を参照する既存 GUI、両実行ファイルの照会、
新規の Rust fixture と本記録に限定。依存追加、Cargo.lock、バージョン番号更新、
配布形式、リリース、CI workflow の変更なし。ローカル環境には Cargo/rustfmt がなく、
Rust 実行結果は GitHub Actions の対象 SHA を別途照合する。
