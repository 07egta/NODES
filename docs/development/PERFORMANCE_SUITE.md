# NODES 性能評価基盤 v1

対象 Issue: #276, #171, #208, #210, #259, #262（部分対応。close しない）。
基準コミット: `f19b5ba7308be052fc06a8657c065667c6e0b027`。
対象機: Windows 11 / x86-64 / 16 GiB 前後の RAM / 内蔵 GPU。GitHub-hosted
Linux/Windows の結果は参考値であり、対象実機の性能証明ではない。

## 1. 既存機能との境界

既存の `coverage_perf`、`geometry_numeric_benchmark`、`engine-perf.yml`、
`compare_engine_perf.py`、`--ui-profile`、`--startup-probe` は削除・変更しない。
この基盤は公開 API を使う独立した release example と標準ライブラリのみの
Python 開発用ランナー、CI を追加する。アプリ実行時に Python は不要。
個別演算やレンダラー、ノード実装、依存関係には変更を加えない。

調査時の main では既存のエンジン、幾何、トポロジー、集計、I/O の
ベンチマークは別々の形式であり、過去記録
`docs/development/performance.json` の環境と測定対象は今回の基準と異なる。
PR #865, #976, #972, #978, #980, #940, #963, #975, #973, #885, #974 の
変更ファイルを確認した。これらの最適化は本 PR の変更対象外。

## 2. 固定入力（fixture schema v1）

すべて生成式が固定され、乱数やネットワークは使わない。
次の数字はテスト規模であり測定性能ではない。

| Case | small | medium | large | 検証 |
|---|---:|---:|---:|---|
| engine_cold / engine_warm | 100 nodes | 1,000 | 10,000 | 算術結果、評価数、キャッシュ数 |
| tree_lookup / tree_flatten | 64 branches | 1,024 | 16,000 | 数列合計、全要素、順序 |
| nurbs_curve | 4 controls / 128 evals | 64 / 2,048 | 1,024 / 16,384 | Greville 点による直線の解析解 |
| nurbs_surface | 4×4 controls / 8×8 grid | 8×8 / 32×32 | 32×32 / 128×128 | 平面の点・偏微分 |
| intersection / boolean | 1 pair | 2 | 4 | 横断交線の存在・有限性・範囲、閉殻・体積 280 |
| mesh_area / mesh_topology | 16×16 cells | 128×128 | 400×400 | 平面面積、重心、境界辺 |
| project_save / project_load | 100 nodes | 1,000 | 10,000 | project roundtrip 一致 |
| stl_write / stl_read | 512 triangles | 32,768 | 320,000 | 面数、面積、重心 |

既存の制限（16,384 nodes / items、250,000 vertices、500,000 triangles）を
尊重する。10万ノード・100万面など制限を超える試験を成功扱いしない。
交差/Boolean の規模はペア数であって複雑な曲面の面数ではない。
交線の oracle は完全性や一般の接触交差を証明しない。NURBS は直線・平面の
基礎評価であり、全種類の有理曲面の性能を代表しない。別の負荷を追加する時は
fixture schema を更新し、旧測定と比較可能なケースを明示する。

## 3. 実行

Git, Python 3.10+, Rust toolchain, プロジェクトのビルド要件を満たす。
Windows では PowerShell、Linux では bash の例として以下のコマンドを使う。
run は指定したコミットを別々の一時 worktree に checkout し、同じ example
ソースをコピーして、別々の target directory で release --locked ビルドする。
元の worktree / ユーザー設定 / 保存作品を変更しない。
空きディスク容量を確保すること。コンパイル時間は測定外。

```powershell
python scripts/test_perf_suite.py
python scripts/perf_suite.py run --base main --candidate HEAD --scales small --samples 7 --warmups 2 --blocks 4 --gate --output perf-pr
python scripts/perf_suite.py run --base f19b5ba7308be052fc06a8657c065667c6e0b027 --candidate HEAD --scales small,medium,large --samples 25 --warmups 3 --blocks 4 --power "AC; Balanced; cooled; idle" --gpu "record actual GPU and driver" --output perf-laptop
```

* `--base` を省略すると候補の絶対測定のみ。基準 commit と候補 commit は
  Git から解決される。報告書の SHA、Cargo.lock SHA、example SHA-256、実行物
  SHA-256 を確認する。入力ソースを変更した未コミットの作業は比較対象にしない。
* `--cases engine_cold,engine_warm` などで対象を絞れる。
* `--samples` は各プロセスでの測定回数、`--warmups` は除外する初期回数。
  `--blocks` は独立プロセスの数。AB/BA を交互にして順序偏りを抑える。
* `report.json` に生データ、入力・環境・条件、失敗・未測定理由を保存する。
  `report.md` に p50/p95/p99、RSS、p50 speedup、10倍達成、gate を出す。
  出力ディレクトリは新規パスを指定し、既存レポートを上書きしない。
* `--gate` ありの場合、測定失敗または退行で非ゼロ終了。ゲートなしでも
  計測そのものの失敗は非ゼロ終了。性能退行は report に明示する。
  基準との比較が成立しない（入力・測定方法の違い等）場合も失敗として残す。

## 4. 測定定義と判定

- Rust `Instant` による wall-clock。事前 fixture 作成、ウォームアップ、数値検証、
  ログ、ビルドはサンプル時間外。結果の生成・格納などは測定対象に含む。
  engine_cold は新しい evaluator、engine_warm は既存 evaluator を使用。
  これは OS cold boot や cold disk I/O ではない。
- nearest-rank の p50 / p95 / p99。サンプル数 100 未満の p99 は最大値と一致する
  場合が多く、安定した tail 推定とは扱わない。標準 25×4=100、CI は 7×4=28。
- p50 退行の gate は候補/基準 > 1.15、差 > 0.05 ms、かつ過半のペアブロックで
  > 1.15。p95 > 1.30 かつ差 > 0.05 ms は警告。これらは暫定運用閾値であり、
  統計的有意差を意味しない。性能目標 10x は選んだ基準に対する p50 比 <= 0.1。
  週次の固定基準と PR の直前 main 基準を混同しない。
- ピークメモリ: Linux `/proc/self/status` VmHWM、Windows
  `GetProcessMemoryInfo` PeakWorkingSetSize をプロセス自身が終了前に読む。
  プロセス起動・fixture・検証を含む RSS の high-water mark であり、個別演算の
  追加割当量、システム総 RAM、GPU VRAM ではない。未取得なら null / UNMEASURED。
  同じ測定方法で p50 RSS が 20% かつ 8 MiB を超えて増えたら退行とする。
- I/O は同一ディレクトリへの連続操作。読込みは生成したファイルの SHA-256 が
  一致するときだけ比較し、OS キャッシュを消去した冷 I/O の主張はしない。
- 同一ラップトップ・同一電源モード・AC 接続・同一表示解像度、GPU driver、
  OS build、Rust toolchain、プロセス設定で測定する。AC/battery、熱状態、他の
  負荷、内蔵 GPU の共有メモリ条件を `--power` / `--gpu` に記録する。
  自動取得されない項目は null または未検証と扱う。
- 一時的な共有 CI の負荷で退行判定されたら同条件で再測定する。
  過負荷・キャンセル・パニック・不正な結果を速度向上として扱わない。

## 5. 起動と UI（実デスクトップ専用）

Windows 対象機でのみ実機結果を採取し、リモート CI の GPU なしの結果を
置き換えにしない。起動は既存の screenshot-verified startup probe を使う。

```powershell
python scripts/perf_suite.py run --base main --candidate HEAD --cases engine_cold --scales small --samples 7 --warmups 2 --blocks 4 --startup 20 --power "AC; Balanced; cooled" --gpu "actual iGPU/driver" --output perf-startup
```

外部プロセス生成から既存 probe の frame-rendered marker を確認するまで。
5ms polling 誤差を含む、コンパクト probe / 新規アプリ設定 / OS ファイルキャッシュ
未消去の新プロセス起動であり、通常起動・入力応答・画面表示時間と同一ではない。
p95 <= 1000ms を目標としてレポートする。ハードウェア希望の probe は GPU の
実使用を保証しない。software 指定時は別測定とする。cold OS cache は再起動後の
別セッションで同条件の手順を記録する。自動キャッシュ消去は行わない。

UI は既存 `--ui-profile` で CPU update の統計を記録する。
canvas 負荷として同じ fixture を用意する（空の新規ディレクトリを指定）。
base/candidate で全く同じ .morph を使う。viewport 負荷は既存の固定 .morph
例を選び、ファイル SHA-256 と表示設定を記録する。

```powershell
cargo build --release --locked --example perf_suite --bin NODES
New-Item -ItemType Directory fixture-small,fixture-medium,fixture-large
target/release/examples/perf_suite.exe project_save 0 1 0 fixture-small
target/release/examples/perf_suite.exe project_save 1 1 0 fixture-medium
target/release/examples/perf_suite.exe project_save 2 1 0 fixture-large
Get-FileHash fixture-small/fixture.morph
target/release/NODES.exe --ui-profile ui-small-01.json fixture-small/fixture.morph
```

手順: ウィンドウサイズ・DPI を固定し、起動後5秒待つ。10秒連続で canvas の
パン、10秒ズーム、10秒 viewport の回転（形状を含む固定作品の場合）。
各操作は別セッションとして最低5回、同じ順序と時間で測る。
CPU update の時間は描画完了や表示 FPS ではない。idle interval を FPS へ
変換しない。既存 UI profile の上限・percentile 定義は元の JSON を保持し、
各セッションの percentile を一つの分布へ混ぜない。

表示性能を測る場合は Windows PresentMon を別途用意し、NODES.exe の同じ
PID / swapchain のアクティブ区間のみを capture する。
この import は legacy CSV の Application / SwapChainAddress /
MsBetweenDisplayChange を要求する。PID、capture version、区間、モニター
refresh rate、描画設定を保存し、複数 PID を混ぜないこと。実際の捕捉がない場合、
60 FPS は UNMEASURED。提出例:

```powershell
python scripts/perf_suite.py ui --profiles ui-small-01.json --presentmon active.csv --revision COMMIT_SHA --fixture "fixture-small; SHA256=..." --protocol "pan; 10s; PID=...; 1920x1080; 100%; PresentMon version=..." --gpu "actual iGPU/driver" --output ui-small-evidence.json
```

PresentMon の有効な display-change interval から 1000 × n / sum(ms) と
p50/p95/p99 を記録する。100件以上、欠損/0なし、p95 <= 16.667ms かつ平均
interval 等価 FPS >= 60 の場合のみ該当 trace の目標達成と判定する。
これは手動の capture の評価であり、全 UI、入力から光までの遅延や
VRAM の保証ではない。CSV なしでも CPU profile を保存可能。

## 6. CI / 継続運用

- Python の contract test は PR で実行。
- 既存の `perf-regression` ラベルを付けた PR では small の paired release
  比較を実行。base SHA と merge candidate の両親を検証し、base 側に runner
  が存在すればその runner と example を両方に使う（threshold/fixture の
  candidate 側改変による意図しない比較変更を避ける）。初回導入だけ candidate
  の suite を使う。既存 engine-perf CI もそのまま動く。
- workflow_dispatch で baseline ref・scale・Linux/Windows hosted runner を指定。
  週次は上記の固定基準 commit に対する small 比較。main への統合後に有効。
- GitHub Actions artifact は 30 日保持する。長期記録には定期的に
  report.json/md を外部保存する。Windows/iGPU 実測は別 artifact とし、
  hosted 結果を同一系列に混ぜない。基準を変更する場合は理由と旧基準 SHA を
  明記する。
- Rhino / Grasshopper の比較は同一機材、入力、精度、演算、スレッド・キャッシュ
  条件で双方を実行するまで UNVERIFIED。数値を作成しない。

## 7. 導入時の検証状態

実装は専用ブランチに保存。Python contract tests と Rust compile/run、
GitHub Actions、Windows/iGPU 対象実機、実表示 trace の合否はそれぞれ分けて
確認する。測定済みの数値はこの文書に掲載していない。PR の最新実行結果を参照。
