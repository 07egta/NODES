# SDK 複数出力サンプル: Point Report

## 前提と担当範囲

- 確認した main: 54b8034b38e25038460ccc14e0ae30952ddf6565。
- SDK は main に未統合。親 Draft #1107 の head 71fba22d1709f183bdd81f9ab1fd3354046bb664 を利用する依存付き Draft。
- #1107 の二出力 Scale Point と異なり、符号付き高さ・基準面への投影・座標リストの三出力を扱う。
- #1492 の本体登録監査、#1143 の Marketplace、#1117/#1130/#1119 の本体複数出力基盤は変更しない。
- SDK の公開型、ABI、バージョン、Cargo manifest、既存ノード、評価器、保存形式、既存 CI は変更しない。

## 実行

独立 SDK の例:

    cargo run --manifest-path sdk/rust/Cargo.toml --example multi_output_report -- --manifest
    cargo run --manifest-path sdk/rust/Cargo.toml --example multi_output_report < sdk/rust/fixtures/point_report_request.json
    cargo test --manifest-path sdk/rust/Cargo.toml --example multi_output_report

本体側の既存 SDK ソース橋渡しと root lockfile で確認:

    cargo run --locked --example rust_sdk_multi_output_report -- --manifest
    cargo test --locked --example rust_sdk_multi_output_report

PowerShell では Get-Content -Raw sdk/rust/fixtures/point_report_request.json をパイプで cargo run に渡す。

## 宣言と独立した期待値

入力 point=(3,-4,12)、datum=7.5（同じ座標系・単位）。

| 固定キー | 型/access | 期待値 |
|---|---|---|
| height_delta | number / item | 4.5 |
| projected | point / item | (3,-4,7.5) |
| coordinates | number / list | [3,-4,12] |

manifest.validate / manifest.node は SDK 内の宣言・検索であり、GUI の NodeKind 登録ではない。
--manifest は検証済み宣言を stdout に出力するだけ。既存 dispatch とホスト側検証を通す。
入力不正は実装呼出し前に拒否。有限入力の減算 overflow は EvaluationFailed となり、
部分出力を返さない。高さが負またはゼロでも他ポートを保持する。

**文字列について:** SDK protocol 1.0 の AtomType/Atom は Number/Point のみ。
text/string の宣言とデータ応答を拒否する fixture を追加した。ラベル・エラーメッセージの
文字列はデータポートの代替ではない。文字列データ、B-rep/Curve/Mesh 等は
将来の SDK 契約変更が必要で、この PR では追加しない。
NODES 本体への自動登録・ロード・実行、ABI、サンドボックスも対象外。

## 検証

8 個の独立 sample テストで宣言・固定キー・重複・互換性、独立 JSON の正解、
符号付き値、入力拒否、overflow、応答のキー/順序/型/access/個数/相関 ID、
未対応文字列型を確認する。専用 CI は Linux/Windows の候補 head を明示 checkout し、
独立 SDK のテストと executable の JSON 出力を確認する。独立 workspace の lockfile
は親が提供しておらず初回依存解決が必要。root wrapper は既存 Check に載る。
ローカル実行環境に cargo/rustfmt がなく GitHub DNS も解決できないため、
テストの実行結果は対象 SHA の Actions によって確認する。
親 #1107 の既存 Check は Linux formatting で失敗、Windows は skip。
親の修正は本作業の範囲外。未検証のまま main へ統合しない。
