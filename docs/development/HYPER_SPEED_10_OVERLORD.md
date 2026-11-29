# HYPER SPEED Ω10 OVERLORD — 性能統合チェックポイント

基点 main: b7cce51949ef229eb655bd004d87ee9880d739ac (2026-11-29)。AI生成: ChatGPT GPT-6.2。

## 監査結果

- オープンPR 47件（初回取得時点）。最新の共通キュー実行 46236118838 は候補8件をすべて保留。main Check 46236085622 は実行中。
- 優先PR: #239 描画、#247 検索、#243 レイアウト、#238 並列決定性、#236 評価バッチ、#224 BVH/Boolean、#220 適応分割、#241 起動、#248 UI状態。#239/#236 は実行中、#243/#247/#238/#248/#220/#241 はfmt失敗、#224 はE0282 (mesh_geometry_checks.rs:934)。その後 #243/#238/#241 のhead更新を確認し、他AIの修正を上書きしなかった。状態は監査時点。
- 過去の #83 の増分評価・共有プレビューと #139 のNURBS計測を再利用。現在の docs/PERFORMANCE.md の2000ノード計測は旧Linux dev 1回の値で、現行mainの測定ではない。
- 現行mainの tests/engine_perf_tests.rs は再計算数・出力一致・100/1000/10000ノードの契約を検査する。20秒の絶対上限は小さな性能回帰を検出できない。CPU/GPUフレーム時間、RSS、起動、実作品の同一条件比較は別途必要。
- docs/NURBS_PERFORMANCE.md の過去の計測では曲面Boolean/交線が最も重い。厳密計算を近似に置換することは禁止。#224/#220 は品質検証後に採用候補。
- HYPER SPEED #251/#252 の新規PRを確認。既存のエンジン/ビューポートへの変更競合を避けるため、本PRは性能比較の独立スクリプトとワークフローに限定。

## 今回の実装

既存のengine_perf_testsの19指標を、同一Linuxランナーの別々のチェックアウトで比較する。両方のwarm-upを除外し、7組の実行順を交互にする。各指標の中央値で25%かつ0.5ms以上の悪化、さらに7組中5組以上の悪化を検出した場合 regression（終了1）。条件が片方だけなら inconclusive（終了2、再測定）。それ以外 pass（終了0）。閾値は暫定的なCIノイズ対策で、統計的な有意性や絶対性能を保証しない。欠損、重複、非有限値、異なるコンパイラ、テスト失敗は合格にしない。

- ローカル: python3 scripts/compare_engine_perf.py --self-test
- 2 checkoutで比較: python3 scripts/compare_engine_perf.py --base /path/to/main --candidate /path/to/merge --output engine-perf.json
- CI: perf-regression ラベルを付けた非draftのPRを、opened/reopened/synchronize/ready_for_review/labeledで比較する。ラベルはリポジトリ管理者が作成する必要がある場合がある。
- SHAとRust版、全生データをJSONに保存。基点と候補の親SHAを照合。既存Checkやexact merge candidateゲートを変更しない。CI/スクリプト変更を含むため既存自動マージのsensitive_files規則に従い、手動レビュー対象。
- Rust依存追加なし。Pythonは既存CIの開発用のみ。実行プロファイルはcargo test (releaseではない)。同じrunnerでも負荷変動、複数比較による偽陽性、PR側テスト変更による測定の非同等性に注意。報告をレビューしてから判断する。

## 検証状況と次の作業

Python自己テスト・py_compile・YAML構造検査はローカルで成功。Rust/Cargoなし、GitHub直接cloneはDNS失敗。Rustコンパイル、実際のペア測定、CI起動・マージ、Windows/Intel Arc FPS・RSS・電力、Flamegraphは未確認。架空の高速化率を報告しない。

次: 1) CIを修復して最新mainのexact候補で検証。2) 本比較workflowをレビュー・試行し、ラベルを対象PRへ付与。3) releaseの実作品評価、CPU flamegraph、RSS、GPU実機測定を別レーンで追加。4) 性能と数値の両方を同一基点で確認し、共通キューに統合。mainへの直接pushは禁止する運用を維持。
