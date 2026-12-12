# 点群座標バッチ・CPU局所性（#1355 / #1356 / #1362）

基準: `29305e2b9b9015ac1143966cab004438eed03623`。公開 Point は [f64; 3] のまま。保存形式、最大点数、平面近似、Data Tree、描画、精密幾何カーネルは変更しない。

## 担当と依存

- #974: 未統合の算術AVXとRemap; #1188: フレーム座標バッチ; #1187: 数値リスト。実差分を確認し、このPRでは再実装しない。
- #894: 統合済みの描画法線CSR。参照実装との一致テストとタイミングをCIで再実行する。#985: 未統合のメッシュ位相CSR、#1189: 未統合のData Tree局所性。新しいCSRを追加しない。
- #804/#1310/#1316: point_cloud.rs を共有するが、確認した差分は近傍・局所法線・間引き。plane_deviations の変更範囲は独立。統合前に再確認。
- #1355/#1356/#1362 は部分対応。包括Issueは閉じない。

## 候補

既存の平面近似で検証済みのAoS点を、256点の一時SoAタイル（最大6 KiBのスタック配列）へ変換し、4 f64レーンを同じ演算順で処理する。点間の総和変更、FMA、グローバル target-cpu 指定なし。元の256点ごとの停止判定を維持。出力は正確な長さを一度確保する。小入力・非x86_64・AVX2非対応・4点未満の尾はscalar。AVX2は保守的なディスパッチ条件で、演算自体はAVXのf64命令を使用する。閾値65,536は暫定で、実測が支持しなければ上げるかSIMD経路を採用しない。既存グラフの上限は維持するため、大規模バッチはまず点群カーネル利用時の改善候補。

## 独立した参考測定（NODES/Rust実測ではない）

ローカル Linux、AMD EPYC 9V74、GCC 14.2.0、C++17 -O3 -march=x86-64 -ffp-contract=off。31回の交互順序試行、出力割当・初期化・変換を含む平面偏差の算術のみ（平面推定・入力検証・キャンセルなし）。すべての有限入力出力をmemcmpで一致確認。単位 ms、p50/p95（nearest-rank）。AoS grow はC++ push_backの比較用でRustのResult::collectそのものではない。AoS exact は出力を事前に初期化し添字代入、gatherはストライド3の直接ロード、packedは256点タイルを使用。

| 点数 | AoS grow | AoS exact | AVX2 gather | packed AVX2 |
|---:|---:|---:|---:|---:|
| 10,000 | 0.012248/0.031868 | 0.005899/0.007672 | 0.013070/0.024667 | 0.006129/0.006670 |
| 100,000 | 0.271438/0.389795 | 0.149144/0.190076 | 0.143095/0.259560 | 0.066290/0.083025 |
| 1,000,000 | 4.004458/6.406758 | 2.713428/4.041012 | 4.812011/7.231016 | 1.280475/1.720836 |

参考プロセス全体のピークRSS 48,824 KiB（全方式と入力・参照を含むため方式別ではない）。perf は環境に無くカウンタ未測定。10kではpackedの優位はなく、100k以上で有望なため候補として検証する。ネイティブ速度・メモリの改善はまだ主張しない。

## ネイティブ再現

```sh
cargo test --release --locked --lib point_cloud::coordinate_batch::tests -- --nocapture --test-threads=1
cargo test --release --locked --lib benchmark_coordinate_tiles -- --ignored --nocapture --test-threads=1
cargo build --release --locked --example coordinate_batch_perf
cargo test --release --locked --bin NODES viewport::scene_normals_tests
cargo test --release --locked --bin NODES scene_normals_timing -- --ignored --nocapture --test-threads=1
```

CIは基準SHAと候補head SHAを明示的にチェックアウトし、同一fixtureをそれぞれReleaseビルド、1万/10万/100万点で21回の交互試行を行う。全出力のビット一致とSHA間チェックサムを検査。p50/p95、割当/再割当呼び出し、別測定パスの要求済みlive heapのピーク、Linux VmHWM/Windows peak working set、CPU、Rustバージョン、失敗、可能ならperf cache countersをJSONに記録する。heapカウンタはアロケータ内部予約やrealloc中の一時領域を含まない。RSSは全プロセスで参照や別測定パスも含む。CPUカウンタも全プロセスのためカーネル専用ではない。既存CSRのテストは同じ候補SHAの実行であり、#985の未統合実装の実測ではない。

## 採用条件・未検証

- 現在の作業環境にRust/Cargo/rustfmtがなく、Git直接接続もDNS不可。ネイティブRelease・fmt・Clippy・Windows/Linux CIは未完了。Draftを維持する。
- 例外値のNaNは分類のみ、有限値・Inf・符号付きゼロはビット比較。公開点群APIはNaN/Infを従来通り拒否。実CPU非対応は検出ロジックとforced-scalarでテストし、非AVX2実機は別途確認する。
- 正確なheadでCI、実測のp50/p95とメモリ、統合後の競合、Intel Arc搭載WindowsノートのCPUを確認。性能が改善しないサイズでのSIMD採用は撤回する。mainへのマージは行わない。
