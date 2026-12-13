# Document precision / 設計単位・精度

基準 main: `3fcf10c7d256823d7da57dfde5fd212e77a98422`。関連 #259、#261（部分対応、Issueは閉じない）。

## 現状監査

| 既存箇所 | 基準・制限 |
|---|---|
| `parameters.rs` / #100・#181 | 名前付きパラメータと式入力は mm / rad を内部単位にする。既存動作・列挙型は保持。 |
| `kernel_bridge::tol` | ABS 1e-6 mm、ANGLE 1e-9 rad、PLANAR/STITCH 1e-4 mm、CLOSE 1e-3 mm。表示/STLの弦偏差は対角長×1e-3を0.005〜0.25 mmへ制限。溶接は max(ABS, 対角長×1e-8)。 |
| `ngk::Tolerance` | 現在のカーネル方針を読み出す。設定値を注入するAPIではない。 |
| `kernel_ops.rs` | FIT_TOLERANCE 1e-4 mm、個々の演算に別の判定・許容誤差がある。 |
| `surface_kernel.rs` | 一部の基本形状は0.001〜1e6、座標有限性と1e9の上限を検査。 |
| `kernel_bridge::limits` | MAX_COORDINATE 1e6 mm。個別演算の実際の有効域はこれより狭いこともある。 |
| `import.rs`、`persistence.rs` | メッシュの座標上限1e9、STL/OBJ出力はmm。3MFは宣言単位からmmへ変換。 |
| `export_3dm.rs` | mmを基準に出力する。 |
| `Project` / `Graph` | v1の未知フィールドを拒否。文書設定フィールドなし。 |

関連PR #603、#780 は形式固有の単位・不確かさ処理、#871 は角度ノード、#887 はNURBS低減、#830 は交差、#939 はネイティブ保存の堅牢化。これらを再実装しない。#924（寸法表示）も編集しない。

## API契約

`nodes::parameters::document_precision` の `DocumentSettings` を文書ごとに保持する。
内部形状・既存ノードの値は従来通りmm/rad。文書単位の切替は表示および新しい入力の境界を変更するだけで、既存の座標、物理寸法、保存値を変更しない。

- mm、cm、m、inchの明示的な変換、既存Unitのrad/degの変換。単位の種類が違う場合はエラー。既存のUnitの尺度を再利用し、不要な中間mm値のoverflowを避ける。
- 非有限、overflow、ゼロへのunderflowは拒否。同一単位では符号付きゼロを含めbitを保持。
- `to_model_bounds` は各座標の往復誤差だけでなく、各軸の局所寸法の変化も検証する。異なる端点が丸めで一致する場合や局所寸法の変化が公差を超える場合は拒否。
- `audit_conversion` は往復の相対誤差を報告し、文書境界では8×f64::EPSILON超の誤差を拒否する。これは往復の検査であり、正しい丸めや実数の完全な一致を保証するものではない。逆変換自体が表現不能な場合もエラー。通常のsubnormalを一律禁止しない。
- 絶対許容誤差はmmの正の有限値、相対は無次元の0以上1未満、角度はradの0より大きくπ以下。既定値は1e-6 mm、相対0、1e-9 rad。これは既存のABS/ANGLEを参照する新APIの既定値であり、他の幾何公差を置き換えない。
- `effective_tolerance_mm` は max(絶対, 相対×局所寸法)。座標原点からの距離では拡大しない。機械の精度限界に応じた自動緩和はしない。
- 表示は0〜15小数桁（既定6）。表示の丸めは永続値・計算値に戻さない。
- `audit_model` はmmのAABB、既知の最小特徴寸法（任意）を受ける。AABB対角長（全体が極小かどうかを含む）、座標の隣接binary64間隔、相対/絶対公差、bridgeの座標上限、表示の刻みを診断する。点・平面を退化エラーにしない。AABBから局所特徴の寸法を推定しない。各演算の精度を保証するものではない。
- `audit_input_units` は宣言済み単位の混在、文書と異なる単位、宣言なしを分けて数える。数値の大きさから単位を推定しない。外部境界では `input_length_mm` に明示的な単位を渡す。

```rust
use nodes::parameters::document_precision::{DocumentSettings, LengthUnit};

let settings = DocumentSettings::new(LengthUnit::Inch, 0.001, 1e-8, 0.001, 4)?;
let point_mm = settings.to_model_point([1.0, 2.0, 0.0])?;
let diagnostic = settings.audit_model([0.0; 3], point_mm, Some(0.01))?;
let label = settings.format_length(point_mm[0])?;
assert_eq!(label, "1.0000 in");
# Ok::<(), Box<dyn std::error::Error>>(())
```

## 互換性・統合の境界

設定型自体はJSONで独立にシリアライズでき、デシリアライズ時もコンストラクタと同じ範囲検査を行う。ただし旧 `.morph` は未知フィールドを拒否する。既存の公開Project構造体へのフィールド追加は構造体リテラルを壊すため、今回はProject/Graphに格納せず、UIや既存カーネルにも自動適用しない。#939等と調整のうえ、明示的なバージョン移行と文書ごとの保持・入力境界・評価への適用を別途実装する。旧文書の物理座標はmmのまま維持する。

## 検証

専用モジュール内に、全長さ単位組合せの往復、角度、負のゼロ、overflow/underflow、subnormalでの精度低下、設定JSON往復、誤差と表示の独立、原点から離れたモデル、極小寸法、混在・不明単位、境界変換での端点消失・寸法歪み、既存v1精密部品の読み込み・再シリアライズの計9単体テストを追加。

独立検証: Pythonのbinary64数値モデルで16単位組合せ×7値=112往復を照合し、最大相対往復誤差1.1511e-16、正確な有理数換算を丸めた値との差1.7212e-16。subnormalの0.0999001%の相対誤差、1e12+1の隣接間隔2^-13、1e12付近のinch変換での端点消失も確認した。これはRustコードの実行結果ではない。

実行手順: `cargo test --locked --lib parameters::document_precision::tests`、`cargo fmt --all -- --check`、`cargo clippy --all-targets --locked -- -D warnings`、`cargo test --all-targets --locked`。ローカルRustツールチェーンとGitHubへの直接ネットワーク接続がないためRustの実行結果は未取得。Linux/Windows CIで確認する。
