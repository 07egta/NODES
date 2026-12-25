# 外部 Python から NODES3D を操作する（CLI v1）

このサンプルは既存の Rust 製 `nodes-cli` を別プロセスとして呼び出す。
NODES3D 本体・保存形式・Graph API・MCP・transport・Python バインディングには変更を加えない。
通常の NODES3D 利用には Python は不要。外部 Python の利用例なので標準ライブラリを使用する
（Rust に書き換えると外部 Python からの利用方法を示せない）。

## 対応する経路

| 経路 | 調査結果 |
|---|---|
| CLI v1 / Graph API | main `29305e2b9b9015ac1143966cab004438eed03623` に実装あり。catalog / build / apply / validate / evaluate / export-stl を利用。 |
| MCP | [#1162](https://github.com/07egta/NODES/pull/1162) は調査時点で未統合の Draft。main に nodes-agent はなく、依存しない。 |
| Python バインディング | main の独立公開バインディングは確認できず。新設しない。 |

参照: [CLI.md](../../docs/CLI.md)、[graph_api.rs](../../src/graph_api.rs)、
[cli_workflows.rs](../../tests/cli_workflows.rs)。
既存の花器検証 `scripts/validate_cli_vase.py`、CLI ポート契約 #1228、
CAD コマンド #1124、CLI 品質監査 #872 と実装・ファイルを共有しない。

## Windows (PowerShell) — 優先手順

Python 3.11 以上（標準ライブラリのみ。pip、venv、Rhino、Grasshopper は不要）。
検証済み配布物がある場合は同梱の CLI の絶対パスを指定する。
ソースからビルドする場合は Rust/Cargo と MSVC の C++ Build Tools、
Windows SDK が必要。リポジトリの指定ツールチェーンは現時点で 1.100.0。
リポジトリルートで実行する。

```powershell
py -3 --version
rustup toolchain install 1.100.0
cargo +1.100.0 build --locked --release --bin nodes-cli
$cli = (Resolve-Path '.\target\release\nodes-cli.exe').Path
py -3 -B .\examples\interop\python_cli_demo.py --cli "$cli" --output-dir ".\Python 連携結果"
if ($LASTEXITCODE -ne 0) { throw "Demo failed" }
py -3 -B .\scripts\test_python_cli_demo.py --cli "$cli"
if ($LASTEXITCODE -ne 0) { throw "Smoke test failed" }
```

出力ディレクトリは未作成、親ディレクトリは作成済みであること。
再実行では別の出力先を指定する。実行はローカル完結し、既存の作品を入力にしない。
`py` がなければ Python 3.11 以上の `python` を指定する。

Linux（デスクトップビルド依存は既存 Check workflow に従う）:

```sh
cargo build --locked --release --bin nodes-cli
python3 -B examples/interop/python_cli_demo.py --cli target/release/nodes-cli --output-dir './Python demo'
python3 -B scripts/test_python_cli_demo.py --cli target/release/nodes-cli
```

## 何を実行するか

`number → box.width → output.geometry` の3ノード。catalog からノード・ポートの
存在を確認し、build の編集列で add / set / connect。validate と evaluate は別物。
評価結果から永続 node_id を取得し、apply で width を 20 → 30 mm に変更する。
要求内の alias は次の要求では使わない。元作品と編集済み作品を別に保存し、再読込
評価と STL 出力を各々実施する。

| 検査 | 変更前 | 変更後 |
|---|---:|---:|
| 幅 × 奥行 × 高さ (mm) | 20 × 10 × 12 | 30 × 10 × 12 |
| STL 三角形 | 12 | 12 |
| STL サイズ (bytes) | 684 | 684 |
| 独立符号付き体積 (mm³) | 2400 | 3600 |

Python の struct で STL を読んで有限値、三角形数、境界、体積を検査する。
この小さな直方体での一致は全ノード、任意形状、トポロジー、造形成功を保証しない。
不正なノード指定の編集を送信して apply_failed を確認し、入力・既存出力の
SHA-256 が変化しないことを確認。標準出力 JSON のバージョン・終了コード・
ok の整合を検査し、各 CLI プロセスには30秒の外部タイムアウトを設定する。
CLI 本体の協調的な評価時間制限や MCP のキャンセル契約の検証ではない。

成果物: build.json / edit.json / rejected.json / original.morph / edited.morph /
before.stl / after.stl / report.json。レポートには実行バイナリ SHA-256、
環境、観測した形状情報を含める。任意の --source-revision は呼出元提供のラベル
であり、スクリプトがソースとバイナリの一致を証明するものではない。
独立スモークテストは実CLIを起動し、成功、既存出力フォルダ拒否、
存在しない実行ファイルの拒否を検証する。偽CLIやスキップによる成功はない。

## 実測記録 (2026-12-08)

- Linux x86_64 / Python 3.13.5 で上記サンプルと独立スモークテストを実行し成功。
  日本語・空白付き出力パス、元作品・失敗時保存先の保全を確認。
- CLI は [Check 45857217255](https://github.com/07egta/NODES/actions/runs/45857217255)
  の artifact 15137335621 から取得した過去の実バイナリ。
  パッケージ BUILD-INFO のコミット: `92e70be85c4b34311a27036a18d7a97f37f879c1`。
  CLI SHA-256: `752f8abac0b18bc5930108b961701bbeda2ae598c545e32b8f71bbeff99a4434`。
- 実測: 上表の全数値一致、境界 [-10,-5,0]～[10,5,12] と
  [-15,-5,0]～[15,5,12]。失敗編集で両作品保持。
  STL SHA-256: before `64c833e314790ef777bb5236c0b0b1dd520413d7854d696b1e1406ae2a2598f4`、
  after `00918c09ec7b3563e13cc9dfc1fe549cbd2e361be85d3a79a111861bb30ee2c8`。
- 実行したサンプルの SHA-256: `79a668acc90683023a32e16393965a243a982c9fdeff27c84dd6e50314b050e9`。
  スモークテスト: `de6a587877bced0ca01d492b626be2433ff281804f882d3486927ba6bfa45717`。
- 最新 main の Check 48013125258 / 48012929493 はキャンセル、成果物なし。
  作業環境に cargo/rustc がなく直接 clone も DNS 失敗したため、最新 main・PR head
  の実バイナリによる検証と Windows 実行は未確認。過去版での成功を新しい SHA の CI 合格としない。
  MCP、GUI、複数出力ポート、全形式出力、実機造形も対象外。

