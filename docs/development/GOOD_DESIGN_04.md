# GOOD DESIGN Ω04 — node discovery

Base: `f6852d1e98923d9549c369d75bfdf59ab95ed8cd` (main). Scope: desktop node library, shelf, search ranking and local usage counts.

- Source of truth: `NodeKind::all()` and `NodeSpec`. The custom Cluster definition remains outside the picker. No node IDs, ports, saved projects or kernel metadata are renamed.
- The discovery taxonomy separates math, points/vectors, curves, surfaces, solids, meshes/SubD, patterns, biology, physics/mechanisms, data, transforms, analysis, fabrication/I/O and display. GPU and Other categories appear only if the registered catalog has matching nodes.
- The search index caches normalized Japanese/English keywords, English enum names, existing aliases and discovery labels. Query parsing occurs once per rank call. Existing intent and wire compatibility logic is retained.
- The frequency tab shows successful manual node additions in descending local count. Older settings have no historical counts. Counts are not sent over the network. Favorites and recent history retain their existing storage.
- Search result order is deterministic; lexical relevance is stronger than recency/frequency. This is not semantic AI search or a claim that every operation is implemented.

Validation:
- Added catalog coverage, frequency and multilingual search tests.
- Run `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all-targets`.
- Manual timing: `cargo test --release --bin nodes discovery_search_benchmark -- --ignored --nocapture` (check actual binary name in Cargo.toml). The benchmark reports warm p50/p95/max microseconds across seven queries, 700 samples. No performance claim until measured.
- This connector session cannot clone or execute Cargo; compiler, formatter, tests, native GUI and speed measurements remain unverified. Do not merge without green CI.

## 再構成（2026-11-29、元PR #247）

mainのタスク別ライブラリ（#200）と衝突するため、16分類への置き換えは取り込まなかった。取り込んだのは次の2点。

- 検索インデックスの事前計算（日英キーワード・英語の列挙名を一度だけ正規化）。検索語の解析はランク付けごとに1回。結果の順序は決まった順（辞書的な一致が最近使った順より強い）。
- 「よく使う」タブ: 手動で追加に成功したノードの回数をローカルの設定ファイル（`node_usage`）に保存し、多い順に表示。ネットワーク送信なし。

未確認: 実機での見た目と速度（手動ベンチは `discovery_search_benchmark`、`--ignored`）。速度向上は主張しない。
