# Grasshopper Params 互換性・入力改善

基準 main: `3fcf10c7d256823d7da57dfde5fd212e77a98422`。Issue #405 は Curve/Surface の残作業で、この PR では閉じない。#215 の初期 Params 実装を拡張する。

## 調査と設計

- [McNeel: Algorithms and Data](https://developer.rhino3d.com/en/guides/grasshopper/gh-algorithms-and-data-structures/algorithms-data/): 型付きパラメータ、変換、内部値より接続元を優先する設計。
- [McNeel: GH Slider](https://mcneel.github.io/grasshopper-api-docs/api/grasshopper/html/Properties_T_Grasshopper_GUI_GH_Slider.htm): 数値種別、上下限、小数桁。
- [McNeel: GH Value List](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.special.gh-valuelist/), [Value List modes](https://developer.rhino3d.com/api/gh1/type/grasshopper.kernel.special.gh-valuelistmode/): 単一選択と複数選択のモード、選択番号、名前付き式。
- [Grasshopper Params index](https://grasshopperdocs.com/addons/grasshopper-params.html): 既存カテゴリの棚卸し。
- #723 は Mesh の演算修正。実差分を読み、同一モジュールの Params 部分だけ変更。#686/#400 の文字列型と Panel、#687/#401 の Null/Path、#784 の Number UI、#896 の Transform は重複実装しない。
- 共通 Value/DataType、Data Tree、GHX、キャンバス、検索、幾何カーネル、保存形式、依存関係は変更しない。新しい NodeKind は末尾追加、既存の端子キーは維持。

## 実装一覧

| GH 相当 | NODES | 今回の対応・制限 |
|---|---|---|
| Boolean | ParamBoolean | 既存の有限数 0/非0 → 0/1。専用 Boolean 型と文字列変換は未対応 |
| Integer | ParamInteger | 手入力は整数のまま、配線でつないだ小数は許可して丸める。既存のゼロから遠い方への丸めを維持。範囲は GH と同じ 32 ビット符号付き整数 |
| Number | Number | 既存の数値。接続した入力値が既定値に優先する。文字列変換は #686 の後 |
| Text | なし | #686 の担当。ここでは独自の文字列型を導入しない |
| Domain | ConstructDomain | 既存の数値対。型付きの保持・単一値としての区間は未対応 |
| Point | ParamPoint | 既存の点保持、欠損・型不一致、固定/解除テスト |
| Vector | ParamVector（新規） | 点と同じ XYZ 型で透過。ゼロベクトルも有効、独立 Vector 型なし |
| Plane | PlaneFromNormal 等 | 既存の構築系で表現。平面単一値の保持は未対応 |
| Curve | ParamCurve | 既存の Arc による曲線透過。曲線再パラメータ化は対象外 |
| Surface | ParamSurface（新規） | 数学曲面を Arc で透過、テッセレーション・再構築なし |
| Brep | ParamBrep（新規）、ParamSolid（新規） | 厳密 B-rep と既存 Solid を区別し、各型を透過。Surface→Brep の暗黙変換はなし |
| Mesh | ParamMesh | 既存の Arc によるメッシュ透過。Mesh 演算は変更なし |
| Geometry | ParamGeometry（新規） | Point/Curve/Mesh/Surface/Brep/Solid/Cage を保持。既存 DisplayGeometry 端子を利用し、数値/Gcode は拒否 |
| Panel | ParamNumberPanel | 数値 0〜8 個、0 は空。文字列・自由行入力は未対応 |
| Number Slider | Number、ParamRangeSlider | 正確な両端、整数モードの上下限、整数のない範囲の拒否。逆向き範囲は旧作との互換のため許可。奇数/偶数モード・桁数 UI は未対応 |
| Value List | ParamValueList（新規） | 1〜8 個の数値候補、0 始まりの単一選択、初期候補 1/2/3・番号0。名前/式/複数選択/専用ドロップダウン UI は未対応 |
| Boolean Toggle | ParamToggle | 既存の 0/1 の切替、既定 0 |
| MD Slider | ParamMdSlider | 寸法範囲を既存ポートと一致。位置 0〜1、出力点は既存座標上限内 |
| Button / Timer | ManualTrigger、Timer、Invert | 既存実装を変更しない。GH の瞬時パルスとは同一でない |

### 入力値の保持

数値候補や選択番号は既存の `params` に保存する。接続時は上流値を使用し、解除するとローカル設定へ戻る。形状ノードは既存の「値として固定」を利用できる。対応形状・容量は `src/baked.rs` の制限をそのまま適用（旧 Solid、Gcode、周期 NURBS 等の固定は非対応）。Rhino ファイル外部参照や新しい固定 UI は追加しない。

未接続の必須形状はエラー。接続済みの空枝は共通評価器の既存ルールで扱う。Value List と数値 Panel は固定ポートをすべて評価器が検証するため、選択外の候補にも無効な接続は許容しない。共有スケジューラの変更なし。

## 公開仕様からの比較ケース

下の期待値は GH の公開仕様・一般的な数値計算から設定した候補で、GH 実機の出力ログではない。NODES の独自仕様に由来する境界は明記した。Rust 回帰テストは `src/gh_params_mesh.rs` の既存テストモジュールへ追加。

| ケース | 期待値 | 比較根拠 |
|---|---|---|
| Integer: -2.5 | -3 | NODES の既存丸め規則。GH のちょうど半分の丸めは未測定 |
| Number→Integer: -2.5、切断後の内部値 7 | -3、7 | GH の型変換と接続優先。境界丸めは要実機確認 |
| Toggle: 0, 1 | 0, 1 | GH False/True に相当する数値表現 |
| Slider: 10〜20、t=0.5 | 15 | 範囲つき数値の数学的期待値 |
| Slider: 0.2〜2.8、整数モード | 1〜2 のみ | NODES の整数と範囲の整合性。GH UI の端数限界は未確認 |
| Slider: 0.1〜0.9、整数モード | エラー | NODES の安全な拒否仕様 |
| Value List: [-4, 2, 8]、番号2 | 8 | GH の単一選択相当。名前付き式は未対応 |
| Value List: 番号3 | エラー | NODES の明示的境界検証 |
| Number Panel: 個数0 | 空リスト | NODES の数値 Panel 仕様 |
| Point: [2,0,0] 固定、上流を9へ変更後に解除 | [2,0,0] を保持、解除後 [9,0,0] | 接続・内部保存の優先規則 |
| Surface/Brep/Solid→Geometry | 入力と同じ型・値 | 型付きパラメータの透過 |
| Mesh/Curve→対応 Params | 同じ Arc | NODES のコピーを抑える実装契約 |
| 必須入力欠損、異種型、NaN/Inf | エラー | NODES の安全な拒否仕様 |

## 検証状態

Rust/Cargo/rustfmt を実行できる環境がなく、Linux/Windows CI と Rhino/Grasshopper 実機比較は未完了。静的な実差分とノード登録の整合性を確認し、Draft のままレビューする。実装一覧は部分対応も区別しており、GH 1/2 との完全互換を主張しない。
