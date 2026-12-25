# Node.js / TypeScript から NODES3D CLI を使う

既存のオフライン `nodes-cli` / Graph API v1 を使用する外部クライアントの独立作例です。MCP、認証、Python、Rust本体、保存形式、依存関係および共通CIは変更しません。Node.jsはこの作例を使う場合のみ必要で、通常のNODES3Dには不要です。

## Windows (PowerShell)

Node.js 22.16.0 以降の型消去対応版（22系でローカル検証）と、対応する `nodes-cli.exe` を用意してください。リポジトリルートで以下を実行します。CLIのビルド済み実行ファイルがあればCargoは不要です。

```powershell
cargo build --release --locked --bin nodes-cli
node --experimental-strip-types --test examples/nodejs-cli/test.mts
node --experimental-strip-types examples/nodejs-cli/demo.mts .\target\release\nodes-cli.exe
```

Linux/macOSではCLIパスを `./target/release/nodes-cli` に変更します。出力先を指定しない場合は専用の一時ディレクトリを作り、検証結果と生成物を保持します。明示的に出力先を指定する場合は第2引数で未作成のディレクトリを指定します。パスは1引数として渡し、空白のあるパスはPowerShellで引用してください。

## 型検査（任意の開発時依存のみ）

実行時にnpmパッケージは不要です。独立した作例ディレクトリでTypeScriptとNodeの型定義をインストールして検査できます。既存のRust/Cargoやルートに依存を追加しません。

```powershell
Set-Location examples/nodejs-cli
npm install --no-save --package-lock=false --ignore-scripts typescript@5.8.3 @types/node@22.15.3
npx --no-install tsc --strict --noEmit --target es2022 --module nodenext --allowImportingTsExtensions --types node client.mts demo.mts test.mts
```

型消去はTypeScriptの静的型検査ではありません。上記のtscと、JSONをunknownとして検証する実行時デコーダを併用してください。ローカルでは既設のTypeScript 5.8.3 / @types/node 25.1.0を使用（上記の22系型定義のインストールは未検証）。

## 内容と期待値

- `client.mts`: execFileによるPromiseベースの非同期呼出し。shell=false、引数配列、Windowsの非表示コンソール、30秒タイムアウト、各出力8 MiB上限。JSON v1、コマンド、終了コード0/1/2とエラーの整合性を確認。構造化CLIエラー、プロセスエラー、プロトコルエラーを区別。
- `demo.mts`: Number 7 + Number 5 → Add = 12、値を11に変更して16、validate/evaluateを並行実行。誤った編集の拒否と保存済みファイルの不変を確認。Box 20×10×12 mm → Output → Binary STL (12三角形、684バイト、体積2400 mm³) の期待値と実ファイルヘッダーを照合。
- `test.mts`: 実CLIの代わりにNode子プロセスfixtureで異常系を再現する単体・境界テスト。NODES3Dエンジンの動作を証明するものではありません。実CLIのスモークはdemo.mtsを使用します。

扱うノード・応答の型は作例に必要な限定範囲です。未知の追加フィールドは無視し、JSの安全整数範囲を超えるノードIDは拒否します。完全なu64対応や全カタログのSDKではありません。CLIの安全制約を回避せず、同じプロジェクトへの書込みを並行実行しないでください。子プロセスのタイムアウトはOSの終了処理に依存し、絶対期限や書込みのロールバックを保証しません。STLの検査は造形成功を保証しません。

## 検証記録（2026-12-08）

- 基準main: `29305e2b9b9015ac1143966cab004438eed03623`。契約根拠: [CLI.md](../../docs/CLI.md)、[nodes-cli.rs](../../src/bin/nodes-cli.rs)、[graph_api.rs](../../src/graph_api.rs)、[cli_workflows.rs](../../tests/cli_workflows.rs)。
- Linux x64 / Node v22.16.0: fixture 12/12 pass (0 fail、0 skip、約0.55秒)。TypeScript 5.8.3 strict/noEmit（既設 @types/node 25.1.0）終了コード0。
- 基準SHAの [Check 47990341736](https://github.com/07egta/NODES/actions/runs/47990341736) (`workflow_dispatch`) はLinux/Windowsとも成功。Linux artifact `16136894083` の `BUILD-INFO.txt` に基準SHA一致を確認。実CLI SHA-256: `7b78e2c81f0106a0652ee79934fa693133ee4c4e8358c4e70660338a4eb376a9`。同CLIで `demo.mts` をLinux x64 / Node v22.16.0から実行し終了コード0、加算12→16、拒否編集時ファイル保持、STL 12三角形・684バイト・体積2400 mm³を実測。STL SHA-256: `e035845d0cdd37aae4f718fa34fcdb7506894bac2d0f4d9f89ed8804a8b75aee`。
- Rust本体は基準SHAから無変更。PR内のNodeソースは下記blob一致。ローカルCargo不在・直接clone DNS失敗のためPR headからの再ビルドは未実施。WindowsのRust/CLI CIは基準SHAで成功したが、Windows上のNode fixtureとdemoは未実行。PR headの共通CIと基準SHAの成功を区別する。
- 実行したソースのGit blob SHA: client `c5ea9b854f601442a2b1596a52c66febc31c421d`、demo `9fb15f96d9d16837521b20e8df982f49d6d48bfb`、test `52e0b8085789675f3241b4c4db7a882d2591aa79`。PR headのCIとblob照合はPR本文に記録。

言語方針: Rustで実装済みのCLIを使う外部Node.js利用者向けの最小アダプターであり、本体の再実装ではありません。Node標準ライブラリのみ実行時使用、任意の型検査用依存は開発時のみ。本体の起動速度、メモリ、配布サイズへの影響は未測定（作例ファイルが配布に含まれる可能性があります）。
