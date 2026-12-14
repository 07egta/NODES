# 統合形状品質レポート（選択値） v1

Refs #1059 / #658（部分対応）。既存 #1167 の複数部品製造診断、#1084 の精密
B-rep 検査、#953 の造形前ノード、#1438 の厚さ・方向テストの diff を確認。
本差分は未統合 PR のアルゴリズムを再実装せず、現行 main の API を選択値単位で束ねる。
統合後は精密検査・部品間検査の結果を同じ状態契約に接続する必要がある。

## 操作

- GUI: 値を見る → 品質診断の条件 → Mesh/Brep/Solid/Surface 行の「品質診断」。
  日本語テキストと JSON をコピー。手動中断、10 秒の協調停止予算。
  元の評価値が変わると古い結果を破棄。修復・作品保存は行わない。
- CLI/AI: `nodes-cli quality PROJECT.morph NODE_ID "[0]" 0 - --timeout-ms 10000`。
  PATH_JSON は Data Tree の枝番号配列、INDEX は 0 始まり、"-" は既定設定。
  JSON ファイルで bed_mm / min_wall_mm / overhang_deg / samples を指定可能。
  既定は参考値 180×180×180 mm、0.8 mm、45 度、128 サンプル。
  stdout の result.quality が JSON、result.text が日本語テキスト。stdout を保存可能。
  CLI の ok/終了コード 0 はレポート取得成功であり製造合格ではない。
  既存 Graph API の安全制限を維持。ファイル I/O・既存ネイティブ呼出しは
  途中停止不能。選択値と別ノードのエラー数を返す。
- Rust: quality_report::inspect(value, settings, stop) と Report::to_text/to_json。

## 状態・限界

17 固定 check ID、schema_version=1、source、units、settings、cancelled、
printability_verified（常に false）。エラー・警告・情報の順、同順位は宣言順。
checked は限定検査実行済み、defect は限定検査の不適合、approximate は推定、
unchecked は未判定、failed は検査失敗、cancelled は中断、not_applicable は対象外。
欠測は null。近似のゼロを厳密無交差・全域十分肉厚とは見なさない。

| 検査 | API・限界 |
|---|---|
| メッシュ構造・閉殻・局所法線 | mesh_fabrication::audit。幾何学的な閉鎖や外向きは保証しない |
| 接触 | nonadjacent_contacts。非隣接面の近似。共有頂点面・包含は未検証 |
| 外向き・体積 | topology_summary、signed_volume。単一閉殻で近似接触未検出・正の積分の場合のみ実体積推定 |
| 肉厚 | sampled_thickness。有限サンプル |
| 寸法・造形域 | print_info::size_of/exceeding_axes。現在姿勢、孤立頂点は寸法・造形域未判定 |
| 重量・張り出し | PLA 中実推定、gh_nodes::overhang。+Z、最低 Z 面除外、孤立頂点は張り出し未判定 |
| Native B-rep | native_is_closed、inspection_topology、portable validate。256 面/2048 辺上限。曲面/trim一致・厳密交差・向きは未判定 |
| 許容差・単位 | 宣言値と tol ポリシー、mm 規約。残差と外部元単位は未検証 |
| 色数・総合適合性 | 未判定。材料・色割当・実機・支持・配置等は別途必要 |

入力メッシュ、メッシュ由来 B-rep、ネイティブ B-rep、旧 Solid、Surface を区別。
精密 B-rep の良否に表示三角形結果を読み替えない。複数出力、シーン全体、
MCP 専用 endpoint、厳密 B-rep 幾何検査、プリンタ実機は未達。

## 検証

基点 29305e2b9b9015ac1143966cab004438eed03623。解析箱、薄肉、穴、無効番号、退化、反転、複数殻、接触候補、
中断、設定不正、native/preview 区別、JSON 往復の独立 fixture。
局所 Rust/cargo/rustfmt と Git 直接通信が利用不可。Rust 実行、fmt、Clippy、
GUI 操作、Windows 実機は確認できるまで未検証とする。

独立 JavaScript オラクルでテストの三角形配列を検証: 正常箱 8 頂点/12 面/18 辺、境界0、体積100 mm³、張り出し0%; 開口の境界3、反転体積−100、薄箱体積500、分離2箱体積16。これは Rust 実行ではない。
追加 fixture: 孤立頂点の誤判定防止、部分中断での結果保存、CLI 実行の API 結果同値、GUI の古い値識別（Rust 実行未確認）。
