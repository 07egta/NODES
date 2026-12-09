# Mission 10 — GH 互換の回帰ゲート（#10 の再構成）

閉じたPR #10 を現在の main に合わせて作り直したものです。

## main にすでにあるもの（重複しない）
- Graft の「深い空の枝が浅い枝の値を消す」不具合の修正（`engine.rs`、回帰テストつき）。
- `tests/grasshopper_coverage.rs`、`examples/coverage_inventory.rs`、`examples/coverage_perf.rs`、`docs/compatibility/gh_catalog.json`。

## 持ち込んだもの
- `tests/mission10_coverage.rs`（クレート名を `nodes` に直したもの）
  - 登録表の契約: 保存ID・ポートキーが一意で、シリアライズ往復でき、既定値が範囲内。
  - Graft の混在深さ（空の枝と値の入った枝が衝突しても値が消えない、キャッシュ再評価も同一）。
  - スライダー変更時のキャッシュ（再計算ノード数）と、保存→読み込み後の数値結果の一致。
  - ノード数上限を超える追加が、グラフを変更せずに拒否されること。
- 古くなった2件（サンプリング円の点数、押し出しの境界）は、現在の曲線実装に合わせて検証し直すまで持ち込まない。

## 持ち込まなかったもの
- `mission10_catalog.json` / `mission10_workflows.json` / 各ベンチ・棚卸し example / `scripts/audit_gh1_inventory.py`:
  main の gh_catalog.json と coverage_* example と範囲が重なり、Python の新規追加は言語方針（Rust優先）の説明が必要なため。
- 期待値はすべて NODES の契約であり、Grasshopper の実行結果との比較ではない（GH VERIFIED とは書かない）。

## 確認したこと
- `cargo check --locked --tests` 通過。テストの実行はCI（ローカルではディスク不足でリンクできず未実行）。
