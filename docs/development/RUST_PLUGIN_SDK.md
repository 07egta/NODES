# Rust Plugin SDK — protocol 1.0 (development preview)

## 目的・既存機能との境界

Issue #267 / #277 の SDK 部分。基点 b6adb9e7688104acc1971ac87c617ca8b9fc0699。
既存の PR #97 のデータ専用 .nodespkg、Graph API v1 の許可リスト、NodeKind/InputSpec、node_access、multi_port の実験的出力ポートを監査した。
これらを置き換えない。既存の .morph、Cluster、ノード登録、スクリプト、AI、評価器は変更しない。
SDK 宣言は独立したデータであり、ネイティブ NodeKind でも .nodespkg でもない。

sdk/rust は CAD 本体・GUI・カーネルに依存しない独立 Cargo workspace。
NODES 側は同じソースを plugin_sdk として公開し、既存 lockfile で検証できる。
Rust の ABI は安定しないため、共有ライブラリから Rust 型、trait object、ポインタや allocator を受け渡さない。
外部境界は UTF-8 JSON のみ。Rust の型はソース API として利用する。

## 開発手順

開発者が自分で選択し、信頼したサンプルを実行する例（bash）:

    cargo run --locked --example rust_plugin_sdk -- --manifest
    cargo run --locked --example rust_plugin_sdk < sdk/rust/fixtures/scale_point.json

PowerShell:

    Get-Content -Raw sdk/rust/fixtures/scale_point.json | cargo run --locked --example rust_plugin_sdk

SDK のみを使用する場合:

    cargo run --manifest-path sdk/rust/Cargo.toml --example sample -- --manifest

外部 Cargo project では nodes-plugin-sdk をチェックアウトの sdk/rust への path dependency とし、
nodes_plugin_sdk を import する。単独 workspace の依存解決は初回に必要（独立 lockfile は生成して管理すること）。
crates.io への公開や SDK 独立 lockfile の配布は行っていない。

sample は Scale Point: [3,4,0] × 2 → [6,8,0] と距離 10 の二出力。
manifest() にノード宣言、evaluate() に処理、dispatch() で両側の検証を行う。
必要なら一つの manifest に複数ノードを宣言できる。サンプルはグラフへ登録されない。
入力 fixture と出力期待値はテストでも使用する。

## 公開契約とバージョン管理

- protocol は {"major":1,"minor":0} のみを受理。未知フィールド・未知バージョンを拒否し、推測しない。
  将来の minor 版は明示的な合意・互換実装を追加してから受理する。
- plugin_id はドット区切りの小文字名前空間（author.name、各セグメントは英小文字開始、数字・ハイフン可）。
  node id / port key は英小文字開始、数字・アンダースコア可。表示ラベルとは別の固定 ID。
- release は {major,minor,patch} の非負 u32、major >= 1。prerelease/build/range は未対応。
  プロトコルと配布物の版は独立。各 request は manifest と完全一致する release を指定。
- check_upgrade_from は同一 plugin_id / major、非降順、既存ノードと入出力の順序・キー・型・access の保持を要求。
  minor で新ノード追加、patch はノード数も維持。同一 release では manifest の変更を拒否。
  UI ラベル・説明は変更可能。これは構造上の検査であり、アルゴリズムの挙動互換・署名・真正性を保証しない。
  保存されたグラフの自動移行・ダウングレード・依存解決・インストールは行わない。
- 呼び出し ID は protocol/plugin_id/release/node_id/request_id (u32) の組。
  応答はこの全項目を反復し、ホスト側でも照合する。結果の成功・失敗は排他的。

## 型・ポート

| SDK 1.0 型 | 内容 | NODES 対応 |
|---|---|---|
| number | 有限 f64 | DataType::Number |
| point | 有限 f64 3 個 | DataType::Point |
| item | ちょうど 1 Atom | InputAccess::Item |
| list | 0 個以上の同型 Atom | InputAccess::List |
| tree | 昇順で重複のない u32 パスと同型 Atom の枝 | InputAccess::Tree の候補 |

tree の空枝・空リストを明示的に保持し、暗黙の flatten、graft、型変換、データマッチングは行わない。
パスは SDK 独自の非負整数列。native_atom_type / native_access は型情報だけを対応付ける。
FirstItem/SingleItem/Custom、Any、Null、Curve、Surface、Mesh、Brep、Cage、Gcode、ハンドル、
単位、座標系、独自型登録、正確な形状・ネイティブ Tree 変換は未対応。
点は呼び出し側が合意した同一座標系・単位で処理し、変換は行わない。

ポートは宣言順の NamedValue 配列で渡し、欠落・余剰・重複・型/アクセスの不一致を拒否。
複数出力は独立したキーを持つが、NODES 本体の複数出力評価を実装するものではない。

## JSON とエラー処理

一実行につき stdin から単一 JSON request を EOF まで読み、stdout に単一 JSON response を返す。
--manifest は JSON 宣言のみ。JSON 以外のログは stderr に分離する。
受信側は byte limit 適用後に decode し、manifest と型を検証する。
不正な request は実装を呼び出さない。相関可能な評価失敗は outcome.status = error と code/message。
不正な入力 JSON 等は応答を生成せず CLI が失敗終了する。ホストは不正/欠損応答を失敗として扱う。
ユーザー向け文字列は信用せず、表示時にエスケープする。

上限: manifest 64 KiB、request/response 各 1 MiB、128 ノード、各方向 32 ポート/ノード、
各メッセージ 16,384 Atom と 2,048 枝（ポート横断）、パス深さ 32、エラー文 1 KiB。
バイト超過は解析前または上限付き writer で拒否。非有限値、型違い、パス重複も拒否。
評価器への入力/出力はそれぞれ検証し、受信側は dispatch を信用せず response を再検証する。
unwind する panic は構造化失敗に変換するが、abort、OOM、ハング、任意副作用を隔離する保証はない。

## 安全性・未対応

この PR は SDK と検証契約、明示実行サンプルである。NODES は外部プログラムを起動・ロードしない。
manifest の読み込みだけでコードは実行されない。任意 native コードの実行は信頼できる利用者による手動実行のみ。
別プロセス境界は将来の選択肢であって OS サンドボックスそのものではない。
実製品に統合する前に、署名/ハッシュの信頼確認、明示許可、プロセスの権限/環境/作業ディレクトリ制限、
ネットワークとファイルへのアクセス制御、タイムアウト、停止、メモリ/CPU 制限、出力上限と子プロセス回収が必要。
任意の実行ファイルやパスを manifest に持たせない。外部ファイル参照もない。
既存 Node Marketplace、パッケージ配布、ネイティブ/WASM ローダー、評価スケジューラ連携、永続プラグイン ID、
GUI ノード登録、完全な CAD 型・型登録、依存管理は別 PR とする。
Rhino/Grasshopper を超えたという比較・互換性保証は行わない。

## 検証

    cargo fmt --all --check
    cargo clippy --locked --all-targets -- -D warnings
    cargo test --locked --test plugin_sdk_contract
    cargo test --locked --example rust_plugin_sdk
    cargo test --manifest-path sdk/rust/Cargo.toml --all-targets

ローカル環境に rustc/cargo/rustfmt がなく、直接 git 接続も不可。テストを追加したが実行済みではない。
root lockfile 変更なし。Linux/Windows の exact-head CI が成功するまで draft のままにする。
独立 workspace の依存ライセンスは既存 serde / serde_json の範囲だが、独立解決の lockfile は未監査。

参考公開仕様:
- Rust Reference: https://doc.rust-lang.org/stable/reference/items/external-blocks.html
- SemVer 2.0.0: https://semver.org/spec/v2.0.0.html
- 既存 docs/development/OMEGA18_NODE_PACKAGES.md


## 追加: Extension manifest v1 / CAD コマンド・依存契約

`nodes_plugin_sdk::extension`（本体側は `nodes::plugin_sdk::extension`）を追加する。
従来の node protocol 1.0 と .nodespkg v1 は変更しない。別 schema の ExtensionManifest は
ノード SDK manifest を任意で内包し、CAD command-only パッケージも宣言できる。
command ID は拡張内の固定キー、入力・出力の順序・型・access は PortSpec を共有する。
read_only / edit_project は区別し、必要な permission の重複・不足・余剰を拒否する。
`validate_command` にはホストがその呼び出しに対して付与した明示許可が必要。
応答も ID と release、request_id、型・順序・容量を検証する。
新しいコマンドを NODES に登録・実行する処理ではなく、#1063 の既存コマンド契約との
接続に使う検証 API。ネイティブ CAD 型、単位、選択、revision、原子的変更はホスト側で別途検証する。
権限の列挙や検証成功は OS sandbox やユーザー承認そのものを意味しない。

依存は plugin_id + exact release + SHA-256 を固定する。最大32直接依存、64 local releases。
`resolve_dependencies` は承認済み digest を持つローカル catalog のみを読み、子依存から順に返す。
欠落、digest 不一致、循環、同一 ID の異なる版、重複登録を拒む。自動取得・実行・更新・権限継承なし。
approved_sha256 は呼出側が信頼経路で実 bytes を検証した結果であり、自己申告を信頼してはならない。
署名の実検証・鍵失効・publisher trust store、Marketplace #1143 への永続統合、アンインストール時の
逆依存検査は未実装。暗号署名とハッシュ照合を混同しない。

`sdk/rust/src/extension_tests.rs` に厳密 schema、型付き command、権限、
推移依存の順序・不足・digest・循環・版競合・上限の独立テストを追加。
CI で root と独立 SDK 両方の確認が必要。実行前の開発プレビューであり、安定版の保証ではない。

互換チェック `ExtensionManifest::check_upgrade_from` は command の固定 ID、effect、順序付き
ポートと node 署名を維持する。patch で command を追加できない。権限、ライセンス、
依存ピンの変更は新たな明示審査が必要な変更として拒否する。
`sdk/rust/fixtures/cad_extension.json` は command-only 宣言のサンプルであり、
`decode_extension` で検証できる。encode/decode_command と encode/decode_command_response
は型・相関 ID・承認・バイト上限を検証する。fixture の読み込みだけではコマンドは実行されない。
