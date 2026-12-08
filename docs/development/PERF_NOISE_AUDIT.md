# 既存 A/B 計測への同一セッション A/A 対照（開発専用）

このツールは既存ベンチマークを置き換えない。#1828 は既存 engine-perf と
独立セッションの A/A 監査を担当するため、ここでは単独の A/A 監査や engine-perf
取り込みを提供しない。A/B の間に同一バイナリの A/A を挟み、同じセッションの
揺らぎ・基準ドリフトを確認する。#982/#983/#1533/#1205 の比較スイートと
#1015 の Windows 物理セッションは変更しない。未統合PRへの依存なし。

## 実行

Python 3.11+ 標準ライブラリと既存 Rust/Cargo/git のみ。Python は現行の
scripts/compare_engine_perf.py と同じ開発補助の範囲であり、製品依存ではない。
Rust で新しいベンチマークを作る代わりに、既存プローブを呼び出す。
**信頼できるクリーンなソース**でのみ実行する。出力は checkout の外に新規作成する。

```sh
# A/A と A/B を同じセッションで測る（別々のクリーンな checkout）
python3 scripts/perf_noise_audit.py --base /path/base --candidate /path/candidate \
  --probe geometry --environment-label "same host; AC; fixed power plan" \
  --output /path/ab-geometry
```

Windows は python を使用可能。別々の target を毎回作成し、ビルドはサンプル外。
既定 1 ウォームアップ/版、7 対（奇数 7–31 対）、A/A と A/B のブロック順と
A/B 順を独立して4相で変える。ビルド済みバイナリの SHA-256 を記録する。内部サンプルの中央値は各プロセスの代表値とし、
独立プロセス間の中央値をさらに集計する。raw stdout/stderr と report.json
を保存する。固定入力のソース SHA-256 と観測 fixture が一致しない場合、
比較不能。片側失敗、欠落、NaN、空結果は正常値にしない。

| probe | 既存入力 | 範囲 / 単位 |
| --- | --- | --- |
| coverage | examples/coverage_perf.rs | 固定チェーンの cold/warm/slider p50 / ms、release |
| geometry | examples/geometry_numeric_benchmark.rs | 各固定解析解付きケースの process median / us、release |
| memory | examples/feather_memory_benchmark.rs | Linux GNU time によるプロセス peak RSS / KiB、release |
| ui | src/viewport_cache_tests.rs の ignored benchmark_pending_preview | headless egui の pending/completed CPU frame / ms、test profile |
| startup | NODES --startup-probe (compact) | プロセス生成からスクリーンショット検証済み正常終了まで / ms、release |

メモリは Linux のみ。Windows peak working set は未計測であり、Linux RSS と
同一視しない。UI は実ウィンドウの入力応答や displayed FPS ではない。
startup は画面表示を確認して終了するまでの時間で、入力可能時刻や
冷間起動ではない。実デスクトップでのみ startup を実行する。
ソフトウェア描画は --software-rendering を明示し、別条件として扱う。
GUI 条件（画面、GPU/driver、電源プランなど）は environment-label に
記載する。OS キャッシュはクリアしない。

## 判定

固定の暫定閾値 = max(A/A の全サンプル中央値の25%, 絶対下限)。
絶対下限は ms 0.5、us 0.5、KiB 1024。実測で決めた閾値ではない。
A/A の絶対差が閾値以上の対が2以上、または AB 基準中央値が AA 中央値から
閾値以上離れた場合、inconclusive_noise とし、劣化・非劣化を断定しない。
A/B は中央値差と70%以上の対が閾値以上悪化した場合のみ regression。
片方の条件だけなら inconclusive_pairs。いずれも満たさなければ
no_detected_regression（この条件で検出しなかっただけ）。p値や信頼区間、
物理機の再現性、微小な退行の非存在は主張しない。共有CIでの失敗を自動マージゲートにしない。

終了コード: 0 閾値を超える退行なし、1 退行、2 判定保留、3 無効・未計測。
出力中に一部失敗があれば全体は無効。サンプルは削除しない。
履歴比較は対象SHA、固定入力、コンパイラ、プロファイル、環境、raw log を
一致確認する。同じ物理ホスト上の一回のセッションを推奨する。

## 検証

```sh
python3 -m unittest discover -s scripts -p test_perf_noise_audit.py -v
```

合成テストは判定契約だけであり、NODES の速度・メモリ数値ではない。
専用CIは合成契約のみを Windows/Linux で実施。実ベンチマークは自動起動せず、
別途実行して対象 SHA、条件、生データを記録する。実機測定は未実施。
