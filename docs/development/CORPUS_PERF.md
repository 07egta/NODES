# 回帰コーパス・性能回帰ゲート (#1350 / #1384)

## 範囲と出典

- 既存の配布作例92件を `tests/example_edit_workflows.rs` の既存編集定義から抽出。各ファイルの元コミット、Git blob SHA、カテゴリ、編集ノード、端子、値、STL対象を固定する。再配布時は既存ライセンス・表示を維持する。既存の著作権について新たな第三者許諾を取得したとの主張はしない。
- 新規の編集可能な .morph 8件は独自の解析解付き代表設計（小・中・大：ブロック、並進、離散配列、円、押出曲面、B-rep）。MIT OR Apache-2.0、第三者作品・非公開データなし。合計100件。新規ケースは既存 examples の一覧テストと衝突しないよう tests/fixtures 以下に置いた。
- 保存形式、ノード、評価器、カーネル、通常CI、既存作例を変更しない。独立したRustプローブを両SHAに同一バイトで一時配置してビルドする。既存 #1205 (integrated_perf_regression.py: 7反復AB/BA、起動プローブ・PresentMon)、#1181 (評価器の分解計測)、#1015 (Windows idle/メモリ証拠)、#982/#983 (横断性能) は未マージのため直接依存しない。既存公開APIと作例編集定義を再利用し、個別プローブの競合を避ける。

## 再現手順

別々の clean checkout を同一ハードウェア・同一電源・同一OS・同一コンパイラで準備し、対象の full SHA を明示する。Python 3.10+、Rustは既存CIと同じ1.100.0。Linuxは通常CIと同じ依存を入れる。

    python candidate/scripts/corpus_perf.py --self-test
    python candidate/scripts/corpus_perf.py --check-manifest candidate
    python candidate/scripts/corpus_perf.py --base base --candidate candidate --base-sha BASE_SHA --candidate-sha HEAD_SHA --output evidence --environment hosted_ci

物理Windows上では --environment physical_windows --conditions "機種、CPU、RAM、GPU、ドライバ、電源、温度、バックグラウンド処理、解像度" を記載。全100件の7反復は --all-pairs、9〜31反復は --pairs 9 等。新規出力ディレクトリに途中経過も保存する。各比較は同一入力ハッシュ、独立release実行ファイル、同一プローブ、同一ホスト、交互AB/BA。既存92件はCIで1対のスモーク、代表8件は各7対と除外warmup。1対を性能合格としない。出力は report.json とビルドログ。CIジョブの成功は測定済み部分だけを意味する。

## 測定・正確性

| 指標 | 定義 |
|---|---|
| load / save / reload | ネイティブAPIの壁時計時間。OSキャッシュ込み |
| cold / warm / edit / reload evaluate | 新規または再利用 Evaluator、全ノード結果・端子型、編集での変化 |
| geometry audit | 全端子枝・数値・点、表示メッシュの頂点/面/境界/位相、順序付き座標ハッシュ |
| STL export / reimport | 既存指定と新規閉じた解析ケース、面数・ファイル長・境界の公差 |
| memory | Linux VmHWM / Windows PeakWorkingSetSize、プロセス全体のピーク。VRAMではない |

解析8件では独立期待値と絶対/相対1e-8を照合する。全ケースの同一SHA内の保存再読込は全出力一致を要求。両SHA間の端子観測を全試行比較、差異は要レビュー（座標ハッシュは厳格であり、順序だけ変わる改善も要レビュー）。曲線・曲面の表示近似は精密CADの証明ではない。メッシュ監査の利用不能理由も保存。非メッシュ/STL対象外は未適用。全件の形状の独立解析解・Hausdorff距離・STEP/3DM再読込は未整備。

性能ゲートは p50/p95/p99、標準偏差、生データを保存。20%かつ絶対1ms（RSS 16MiB）超を暫定閾値とし、70%以上の対とp50またはp95の劣化でFAIL、片方だけならINCONCLUSIVE。7試行のp95/p99は最大値に相当し安定した裾ではない。10倍は選択した基準SHAに対する演算別比率、p50と70%以上の対の両方で判定。共有CIの速度は物理Windowsの保証ではない。

## GUI・起動・idle・電力

既存 #1205 の startup probe は画像付き起動の代理指標であり、通常の入力可能時刻ではない。PresentMonのPID/swapchain絞り込み済み実表示間隔を再利用する。#1015 の物理Windowsアイドル・メモリ計測と #1181 の evaluator phase を別途保持する。未マージのため本PRは自動実行しない。

物理計測の証拠を追加する場合は --desktop-evidence JSON を使用する。schema=1, environment_kind=physical_windows, revisions=[base SHA,head SHA], machine, conditions, capture_protocol, metrics を記載。metrics の各キー cold_input_ready_ms, warm_input_ready_ms, presented_interval_p95_ms, idle_cpu_percent, energy_j は base/candidate の同一条件7対以上、method, raw_trace_sha256 を持つ。起動は method=verified_normal_input_ready（正常操作の開始を確認、cold/warmを区別）、描画は method=presentmon_pid_swapchain_displayed_intervals（描画CPU時間の代用禁止）。元トレースと採取方法を保管する。これはオペレーター提供証拠であり、トレース自体を自動検証するものではない。電力センサーがない環境はUNMEASURED。物理60FPS・起動1秒・10倍達成を推測しない。各目標は捕捉シナリオ内だけで判断する。

## 提出時の検証状態

GitHub APIで92件の既存編集fixtureと100件のmanifestを照合。ローカル環境にcargo/rustcがなく、GitHubの直接cloneも不可。したがって提出時点でRustのrelease実行、100件の成功、物理Windowsの起動/表示/電力、実測値は未確認。独立CIを対象SHAに設定し、失敗・未測定を明示する。mainへマージしない。Issueを閉じない。
