# #262 / #1364 / #1365: release profile evidence (partial)

基準 main: `29305e2b9b9015ac1143966cab004438eed03623`。既存 [#1152](https://github.com/07egta/NODES/pull/1152) の scalar IR / CSE / 定数畳み込み / guarded CPU fusion を優先する。実差分は engine, graph_compiler, lib, tests, example, task doc の6ファイル。現時点で3 ahead / 49 behind。既存 compiler の重複実装は行わない。旧head 6bdf7a2871822519c26dc3572d1c941e04e578ed の [Check 47843704024](https://github.com/07egta/NODES/actions/runs/47843704024) は fmt/check/strict Clippy 成功、Linux test failure: every_committed_example_has_an_explicit_parameter_edit_fixture (02-scalar-compiler.morph の編集fixture不足)。Windows未実行。compiler自身のテストが全て成功した証拠ではない。

## 今回の範囲

- 既存 Cargo release (opt-level 3, fat LTO, codegen-units 1, strip true) は変更しない。
- 同じソースSHA、同じホスト、独立した空targetで fat/ thin LTO、任意 thin+8 CGU、任意 thin+PGO を比較。CPU native指定なし。依存変更なし。ビルド時間は1回の冷ビルド（fetch後）、再現試験は複数回別実行する。
- PGOはRust付属LLVM profile-generate/profile-use、同じtoolchainの llvm-profdata。CLI訓練作例と未訓練作例を分ける。GUIの訓練はしていない。外部実行環境は製品には不要。
- 既存 engine_perf_tests を各release設定でビルドし、実行順を回転して11標本の cold/warm/edit/cancel/wide 計測を収集、既存回帰assertを通す。CLI新規プロセスの help 応答とevaluate全体、内部評価時間を分ける。
- 独立の一時scalar作品で解析値 -0, 3, -0, 7 と枝数・項目数、ゼロ除算と下流の公開エラー順序を照合する。既存ねじれ花器はbinary STLの三角形数とSHA256を比較する。CLI応答のタイミング以外を厳密比較（符号付きゼロ保持）。CLI出力はプレビュー/集計であり完全形状・全Treeの同一性証明ではない。GUI描画起動・操作時間とCLI起動は異なる。Linux peak RSSは別実行（/usr/bin/time、KiB）。Windows RAMは未計測。実行ファイル2本のサイズ・ZIPサイズを記録（配布全体ではない）。
- Pythonは既存 compare_engine_perf.py の再利用とCargo/OS測定のための開発補助だけ。通常実行・配布には不要。

Windows/Linuxのfat/thin比較と独立Linuxのthin8/PGO探索をPR CIで実行する。WindowsのPGOは追加実行で確認する。各ジョブの結果は独立であり、一方の失敗で他方の測定を無効にしない。

## 再現

```sh
python scripts/compare_release_profiles.py --self-test
python scripts/compare_release_profiles.py --expected-sha <HEAD-SHA> --output release-profiles.json --profiles thin thin8
# PGO (requires matching toolchain llvm-tools-preview):
rustup component add llvm-tools-preview
python scripts/compare_release_profiles.py --expected-sha <HEAD-SHA> --output release-pgo.json --profiles thin pgo
```

同一環境で少なくとも2回の独立実行、両OSの精度・エラー・回帰テスト成功、未訓練作例の結果一致を条件に検討する。暫定採用ゲート: p50 が5%以上改善し、p95が5%超悪化しないこと、CLI起動/配布サイズ/ビルド時間のトレードオフを明記。ノイズ床以下は判定保留。測定前に既定値を変更しない。GUI/Intel Arc実機、全配布ZIP、WindowsピークRAM、全幾何出力のbit比較は別途検証。

## IR/JIT/AOT採否

既存IRの検証を先に実施。汎用ネイティブJITは実行可能メモリ、依存ライセンス、Windowsの配布/起動、コードサイズ・初回費用・フォールバックを検証するまで保留。バイトコード/IR解釈を先に比較し、AOTはRustの現行ビルドと区別する。最適化はエラー、Data Tree、乱数、順序、キャンセル、複数ポートを壊さないもののみ。#1152のcompile/cold benchmarkはwarm cacheと反復損益分岐の追加測定が必要。100kノードは現行16,384上限を超えるため未対応。

実行環境にRustがなく、GitHub DNSも失敗。計測値は未取得、既定値維持、Issueは閉じない。CIログと成果物は対象SHAと照合してから採否を判断する。
