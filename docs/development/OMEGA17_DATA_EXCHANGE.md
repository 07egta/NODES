# Ω17 — ローカルデータ交換 / Local data exchange

Base: main at b7cce51949ef229eb655bd004d87ee9880d739ac. Scope: read-only adapters using existing numeric/point Data Trees; no new dependency, value type, serialized port migration, or write capability.

## ノード / Nodes

| ID | 日本語 | English | Contract |
|---|---|---|---|
| data_csv_read | CSV 数値読み込み | Numeric CSV Read | Rows become branches; optional first physical header line |
| data_json_read | JSON 数値読み込み | Numeric JSON Read | One array or array of numeric rows; empty rows preserved |
| data_xyz_read | XYZ 点群読み込み | XYZ Point Read | Whitespace-delimited XYZ, optional # comments |
| data_png_channel | PNG 色・輝度読み込み | PNG Channel Read | Row branches, normalized luma/R/G/B/A or threshold mask |
| data_png_height | PNG 高さ点群 | PNG Height Points | Row branches of points; top-left origin, Y grows down, scale in mm |

インスペクタのパスにローカルファイルの絶対パスを指定してください。例はリポジトリルートを作業ディレクトリにして `examples/data-exchange/local-data.morph` を開くか、絶対パスに置き換えます。画像は PNG のみ。チャンネルは0=輝度、1=R、2=G、3=B、4=A、5=二値。輝度は8-bit RGBAの符号化RGB値の重み付き和 (0.2126, 0.7152, 0.0722) であり、物理的な線形光ではありません。アルファは輝度計算に使用しません。

Select the local file by entering its absolute path in the inspector. Relative paths resolve against the application working directory, not the project directory. Image sampling uses integer stride, no interpolation or arbitrary UV sampling. CSV supports comma-separated numeric fields including quoted numbers; arbitrary quoted/multiline text cells, escaped quotes, and mixed types are not supported. The first physical line may be skipped for a header (including Japanese headers). Blank lines are skipped. Missing values and non-finite numbers are errors rather than silently becoming zero. JSON supports finite numbers only, not arbitrary object/text/null values.

Limits: 8 MiB on disk, 4,194,304 PNG pixels before full decode, 16,384 tree items/branches (existing engine limit). UTF-8 with/without BOM and BOM-marked UTF-16LE/BE, strict malformed input rejection. No Shift-JIS detection or replacement. File read checks size and regular-file metadata before and after opening, as in the mesh importer; adversarial concurrent path replacement is not fully hardened. File state follows existing import cache policy (path, modified time, size), not a filesystem watcher or content hash. There are no writes during evaluation.

## GH comparison

- GH1 Params Image Sampler / Read File: https://grasshopperdocs.com/addons/grasshopper-params.html
- GH1 Sets Text: https://grasshopperdocs.com/completeIndex.html
- GH2 Params Input/Util and Text: https://www.rhino3d.com/docs/grasshopper2/specs/

GH1/2 have actual text values and more general sampling; these numeric adapters are NODES-specific extensions, not full compatible replacements. XYZ read is a limited counterpart to GH2 Points From File.

Remaining: native Text/Color/Image types and typed UI, full Image Sampler UV and filtering, contours/edges/resampling, regex/Unicode normalization, arbitrary CSV/JSON/text and explicit export UI, font outlines/text along curve, additional encodings and streaming. Writing must be a separate user action, never a graph evaluator operation.

## Validation / 状態

Unit tests added for UTF-8/UTF-16, Japanese headers, missing and non-finite values, JSON empty rows, sampled colors/masks/height, limits, cancellation, graph integration and serde roundtrip. **Not executed locally**: this environment lacks Cargo/Rust and direct Git network access. CI must run fmt, clippy and tests; review file/cache semantics and Windows UI before merging. Related PRs #183 (file workflow), #246 (project integrity), #196 (3MF import) were identified; do not merge them as part of this topic without their own verification.
