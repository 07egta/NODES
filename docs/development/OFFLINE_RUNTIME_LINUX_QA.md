# 基本 CAD のオフライン実行検証（Linux 独立 QA）

基準 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`。既存の
[#1890](https://github.com/07egta/NODES/pull/1890)（Rust ネイティブグラフ）と
[#1588](https://github.com/07egta/NODES/pull/1588)（Windows 配布物・通信遮断）を置き換えない。
今回の追加は Linux の実行時ネットワーク名前空間による隔離アダプターのみ。
認証、配布、アプリ本体、既存 CI、保存形式は変更しない。

## 実施手順

Linux の開発環境に Rust、Xvfb、xauth、Mesa、util-linux、GNU coreutils、
Python 3、既存のデスクトップ開発依存を事前に準備する。ユーザー名前空間が
使用可能な隔離 QA 環境を使用する。ネットワークポリシーの変更や権限昇格は不要。
依存取得とビルドは隔離前に行う。Cargo の --offline は実行時遮断の代替ではない。

```sh
git rev-parse HEAD
bash scripts/offline_runtime_linux.sh --self-test
cargo build --locked --bin NODES --bin nodes-cli
bash scripts/offline_runtime_linux.sh target/debug/NODES target/debug/nodes-cli /tmp/nodes-offline-new
```

最後の出力先は新規ディレクトリを指定する。再実行時は別名にする。
実行スクリプトは非特権の新規ネットワーク名前空間を作成し、親とは異なる
名前空間・lo のみ・IPv4 経路なしを確認する。隔離の開始・終了時に同一条件を検査し、
利用不可ならオンラインでの代替実行はせず失敗として記録する。
空の HOME/XDG ディレクトリ、空の作業ディレクトリ、プロキシやプロバイダーの
認証情報を含まない環境を用いる。

| 検査 | 合格基準 |
|---|---|
| 隔離の自己テスト | 自分自身の名前空間を拒否、新しい名前空間を受理 |
| GUI 起動 | Xvfb 上の既存 startup probe が終了コード 0、app-created と frame-rendered を記録 |
| CLI 作成・編集・保存 | 既存 validate_cli_vase.py が vase→twist→output の半径 32→36 mm、作品保持と再評価を検査 |
| CAD 形状出力 | 既存独立 STL オラクルで 11,808 三角形、104 mm 高さ、寸法・体積等を検査 |
| 証拠の同一性 | 実行ファイルと既存 fixture の SHA-256 が前後一致、両検査と隔離が成功 |

result.txt が passed であることに加え、stages.txt、gui.log、network-before.txt、
network-after.txt、inputs.sha256、input-integrity.txt、vase/cli-vase-report.json を確認する。
失敗時は runner.stderr、gui.stderr、vase.stderr も確認する。ローカルの checkout-sha.txt は
チェックアウトの記録に過ぎず、事前ビルドバイナリの由来の独立証明ではない。
専用 CI は対象 head を checkout し、その場でビルドして実行する。

## 通信の境界

- 基本機能の対象: ローカル起動、ノード作成/接続/評価、パラメータ変更、
  .morph のローカル保存・再読込、STL 書出し。GUI 起動と CLI 編集は別の証拠。
- 外部 AI サービス、リモート API、更新取得やオンライン素材取得などを選択した場合、
  それらのサービスの利用には接続が必要。ローカル AI/IPC まで一律にオンライン必須とは扱わない。
  AI のエラー表示、認証、更新や配布の挙動はこのテストの合格対象外。
- 名前空間は外部ネットワークインターフェースを持たないが、
  ファイルシステム・ホスト IPC 全体を隔離するサンドボックスや通信試行の監査ではない。
  ゼロパケット、全ノード、全入出力形式、物理 GPU、Windows クリーン環境は証明しない。
- 通常 CAD 画面での直接作図、GUI ノード操作と保存は自動化していない。
  #1588 の切断 VM 手順で、実機/VM のネットワーク切断を確認してから、
  空プロファイルで起動、対応済みの基本形状作成、ノード接続・パラメータ編集・
  再評価、別名ローカル保存、終了・再起動・再読込を行い、操作前後の作品と
  対象実行ファイルの SHA を保存する。AI は別項目として扱う。
  いずれも実測がない段階では「未検証」と記録する。

## 既存 PR の現在の監査結果

2026-12-09 の取得時点で #1890 は open/Draft、現 main から behind 154。
[Check 48063316342](https://github.com/07egta/NODES/actions/runs/48063316342)
は Rust の書式検査で停止し、テスト未実行。
#1588 は open/Draft、behind 157。
[専用 Windows smoke 48038528977](https://github.com/07egta/NODES/actions/runs/48038528977)
ではビルド成功後、preferred/software のいずれも GUI 起動確認に失敗。
通常 Check の成功はオフライン GUI 成功を意味しない。既存 PR のファイルは変更しない。

今回のローカル実測は Bash 構文検査、名前空間の正負自己テスト、
Xvfb の起動環境確認まで。Rust/Cargo がなく GitHub 直接 clone は DNS 失敗。
NODES 実行ファイルを実行した結果ではない。専用 CI と Windows の手動受入検査は未確定。

Bash は既存の Linux QA コマンド、ネットワーク名前空間、既存検証器の接着のみに使用。
Rust に新規 OS 固有依存を導入して実装する必要はなく、アプリの依存や配布物は増やさない。
