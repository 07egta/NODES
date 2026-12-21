# Locked workspace build audit — 2026-12-09

## 対象・判定

- 対象 main: `ce63f51c848f4d91eea199396165a292f2e11f2d` ([commit](https://github.com/07egta/NODES/commit/ce63f51c848f4d91eea199396165a292f2e11f2d))。
- `Cargo.toml` blob: `255310281746bb0e7ead8bfa18e9135696da9aa6`。`Cargo.lock` blob: `2e75d0a09777c90922a67d6dac5467b3f97aa550`。
- 結論: 静的照合では修正を要する不整合なし。Cargo の解決・コンパイルによる判定は未実施のため、再現可能ビルド成立とは判定しない。
- 変更はこの検証記録のみ。依存更新、lock 再生成、vendor、CI、機能追加は行わない。

## 実施済みの静的照合

対象 SHA から root、3 member、6 patch の manifest および Cargo.lock 全文を取得。Cargo.lock の `[[package]]` ごとに name/version/source/checksum/dependencies を抽出し、参照先の name と（指定時）version を照合。以下はこの snapshot に対する簡易解析であり、一般的な TOML/semver/Cargo resolver の代替ではない。

| 対象 | manifest の依存宣言数 | lock の直接依存数 | 不一致 |
| --- | ---: | ---: | ---: |
| nodes 0.1.0 | 18 | 18 | 0 |
| solidcraft-geom 0.26.0 | 3 | 3 | 0 |
| solidcraft-kernel 0.26.0 | 13 | 13 | 0 |
| solidcraft-sketch 0.26.0 | 4 | 4 | 0 |

依存数には dev/target 別宣言を含む。名前集合の一致および root の明示的な完全固定 `=version` 11 件の直接参照バージョン一致を確認。幅のある semver 制約、feature 展開、target 解決は Cargo での確認が必要。

- lock format 4、441 package entries、395 distinct names、431 registry entries、10 source-less local entries。
- 1,217 dependency references の参照先を各々一意に確認（欠落 0、曖昧 0）。name/version/source の完全重複 0。registry entries は全件 64 桁の checksum 表記を持つ。checksum の実際のダウンロード照合は未実施。
- workspace resolver 3、members は root と sc-geom/sc-kernel/sc-sketch の4件、vendor を exclude。4 member と6 patch manifest の package identity が source-less lock entries と一致。

| patch path (vendor/) | lock version |
| --- | --- |
| cadmpeg-codec-rhino | 0.6.12 |
| truck-geometry | 0.5.0 |
| truck-shapeops | 0.4.0 |
| truck-stepio | 0.3.0 |
| truck-meshalgo | 0.4.0 |
| matext4cgmath | 0.1.0 |

`miniz_oxide` は 0.8.9 と 0.9.1、`xml-rs` は 0.8.29 と 1.0.0 が共存し、root の直接参照はそれぞれ 0.9.1 と 1.0.0。複数バージョンの存在だけで lock を変更しない。4 member の宣言 rust-version は 1.88、edition は 2024。rust-toolchain.toml / rust-toolchain は対象 SHA の取得で 404。過去の #1257 / #1271 の報告にある 1.100.0 は再試行用候補で、今回の main CI toolchain を実測した値ではない。

## exact SHA の CI と制約

| 対象 main の push run | 観測状態 |
| --- | --- |
| [Check 48285624337](https://github.com/07egta/NODES/actions/runs/48285624337) | pending; conclusion 未確定、jobs API は空 |
| [NODES PR auto-merge 48285624381](https://github.com/07egta/NODES/actions/runs/48285624381) | completed / cancelled; build 成功証拠ではない |

上記は対象 SHA を指定した run 検索の作業時点の観測値。環境に cargo/rustc がなく、GitHub clone は DNS 解決失敗。ローカル metadata、fetch、check、build、test、Windows MSVC 実行、MSRV 1.88、オフラインビルドはいずれも未検証。CI が後から成功しても、checkout SHA、実行された job と locked コマンドを確認すること。

## 再現手順 (Windows x64 MSVC; 未実行)

Rustup、Visual Studio C++ Build Tools/Windows SDK、Git を用意する。既存作業ツリーとは別の新規ディレクトリで実行し、各コマンド失敗時は停止する。ログを checkout の外に保存し、使用 toolchain、target、SHA、終了コードと前後の lock hash を記録する。

```powershell
$ErrorActionPreference = 'Stop'
$sha = 'ce63f51c848f4d91eea199396165a292f2e11f2d'
$toolchain = '1.100.0'
$target = 'x86_64-pc-windows-msvc'
function Run([scriptblock]$Command) {
    & $Command
    if ($LASTEXITCODE -ne 0) { throw "Command failed: $Command ($LASTEXITCODE)" }
}
Run { git clone https://github.com/07egta/NODES.git NODES-locked-audit }
Set-Location NODES-locked-audit
Run { git checkout --detach $sha }
if ((git rev-parse HEAD) -ne $sha) { throw 'SHA mismatch' }
if (git status --porcelain) { throw 'Checkout is not clean' }
if ((git rev-parse HEAD:Cargo.lock) -ne '2e75d0a09777c90922a67d6dac5467b3f97aa550') {
    throw 'Lock blob mismatch'
}
$before = (Get-FileHash Cargo.lock -Algorithm SHA256).Hash
Run { rustup toolchain install $toolchain --profile minimal }
Run { rustup target add --toolchain $toolchain $target }
Run { rustc "+$toolchain" -vV }
Run { cargo "+$toolchain" -V }
Run { cargo "+$toolchain" fetch --locked }
Run { cargo "+$toolchain" metadata --locked --format-version 1 --filter-platform $target > ../nodes-locked-metadata.json }
Run { cargo "+$toolchain" check --workspace --all-targets --locked --target $target }
Run { cargo "+$toolchain" build --workspace --release --locked --target $target }
Run { cargo "+$toolchain" test --workspace --locked --target $target }
Run { git diff --exit-code HEAD -- Cargo.lock Cargo.toml crates/sc-geom/Cargo.toml crates/sc-kernel/Cargo.toml crates/sc-sketch/Cargo.toml }
if ((Get-FileHash Cargo.lock -Algorithm SHA256).Hash -ne $before) {
    throw 'Lock bytes changed'
}
```

成功条件: 対象 SHA 一致、全コマンド終了 0、lock の前後 SHA256 一致、tracked manifest 差分なし。別環境で再試行する場合は toolchain・target を明記する。キャッシュのみの検証は `fetch --locked` 後に別 target-dir で `cargo +1.100.0 build --workspace --release --frozen --target x86_64-pc-windows-msvc` を任意実行し、通常 build と区別する。依存固定の再現性はバイナリの bit-for-bit 同一性を意味しない。MSRV 1.88 の検証は別環境で同じ lock のまま行う。

失敗時は最初の失敗段階、resolver/MSRV/registry/native toolchain/compiler の区分、全文ログと SHA を記録する。自動で `cargo update` / `cargo generate-lockfile` を実行しない。必要な場合のみ最小の修正を別途評価し、lock 差分と対応 target の実ビルドを確認する。

## 既存 PR との境界

- [#1257](https://github.com/07egta/NODES/pull/1257): Windows-first feature matrix / SHA evidence。新規 matrix script を追加済みのため、今回は同種のスクリプトを追加しない。
- [#1271](https://github.com/07egta/NODES/pull/1271): dependency health / MSRV / license 監査。今回は現在の lock 整合性と exact SHA の記録のみ。脆弱性・ライセンス監査の再実装なし。
- [#777](https://github.com/07egta/NODES/pull/777) / [#778](https://github.com/07egta/NODES/pull/778): wgpu / rapier 更新。どちらも Cargo.toml と Cargo.lock を変更するため、本監査の結果をそのまま適用しない。
- #1178, #1116, #1103 の CI/配布/統合基盤にも変更なし。公開 PR のタイトル検索と関連 PR の内容・変更ファイルを確認したが、全未マージ PR の全差分を網羅したものではない。

Draft のまま保留する。main へのマージ、既存 PR 変更、依存更新は行わない。
