# 大規模作品の単一ライフサイクル・メモリ計測

## 対象と実行方法

開始時 main: `ce63f51c848f4d91eea199396165a292f2e11f2d`。既存の保存形式、モデル、評価器を使用する開発用の独立 Rust example。製品、codec、キャッシュ、レンダラー、Cargo 依存関係は変更しない。実 GUI の Open/New、GPU/VRAM、非同期 worker、Undo 履歴などはこの headless 計測に含まれない。

| プロファイル | ノード | 通常球メッシュ | 固定メッシュ | 固定メッシュ格子一辺 |
|---|---:|---:|---:|---:|
| medium | 1,024 | 8 | 4 | 32 |
| large | 8,192 | 32 | 8 | 36 |

残りは Number → Point/Circle/Add の独立した組。球は 128 segments × 64 rings、半径は変化させる。固定メッシュは異なる Z の有効な三角格子を既存 bake_node で保存する。名前、preview、色付きグループ、メモ、操作盤登録、数値パラメータを保持・検証する。現行 main の native Mesh は vertices/triangles のみなので、未対応の材質・頂点色・法線を保存できるとは主張しない。実際のファイルサイズ、出力数・頂点数・三角形数を receipt に記録する。8 MiB 保存上限や評価の重み上限を回避・変更しない。失敗時は計測完了扱いしない。

Windows PowerShell、リポジトリのルート、新規の一時フォルダで実行する。既存ファイルを上書きしない。

```powershell
$env:NODES_MEMORY_SOURCE_SHA = (git rev-parse HEAD)
cargo build --locked --release --example large_project_memory
$exe = Resolve-Path target/release/examples/large_project_memory.exe
$dir = Join-Path $env:TEMP ("nodes-memory-" + [guid]::NewGuid())
New-Item -ItemType Directory $dir | Out-Null
foreach ($p in @("medium", "large")) {
    $file = Join-Path $dir "$p.morph"
    & $exe generate $p $file
    if ($LASTEXITCODE -ne 0) { throw "generation failed" }
    & $exe measure $p $file | Tee-Object -FilePath (Join-Path $dir "$p.json")
    if ($LASTEXITCODE -ne 0) { throw "measurement failed" }
    Get-FileHash -Algorithm SHA256 $file
}
Get-CimInstance Win32_ComputerSystem | Select Manufacturer,Model,TotalPhysicalMemory
Get-CimInstance Win32_OperatingSystem | Select Caption,Version,BuildNumber
```

生成は別プロセス、測定はプロファイルごとに新規プロセス。同じプロセスで baseline → load 成功直後 → 初回 evaluate 完了直後 → result/evaluator/project を全て drop した直後 → 2 秒後を記録する。測定直後の属性・形状検証と JSON の保持も若干の計測オーバーヘッドになる。load の内部検証は製品の既存経路に含まれる。OS の working set を強制 trim しない。ファイルキャッシュの cold/warm を主張しない。

Windows は GetProcessMemoryInfo の WorkingSetSize、PeakWorkingSetSize、PrivateUsage、PeakPagefileUsage、累積 PageFaultCount と GlobalMemoryStatusEx の OS-visible RAM・利用可能 RAM を bytes で記録する。Linux は VmRSS/VmHWM と MemTotal/MemAvailable の参考値のみで private commit は null。Windows API は example 内だけの小さな FFI で、追加依存なし。ピークはそのプロセスの開始からの累積であって各区間単独のピークではない。working set と private commit は別の量であり加算しない。

## 16 GB Windows の判定

16 GB 搭載物理 Windows で、OS/CPU、GPU、電源、空きメモリ、ページファイル設定と普段使うアプリの状態を記録して実行する。タスクマネージャーでデスクトップ NODES を別途起動し、同じ fixture を Open して評価表示が完了した後、New で作品を閉じ、プロセスが存続していることを確認して各段階の working set/private bytes とシステム空き RAM を記録する。headless の drop と実際の UI 閉鎖は区別する。ホストの RAM が 16 GB 相当でも VM/CI では物理ノート実用性の証拠にならない。

暫定の調査目安（製品要件ではない）として、各段階で利用可能 RAM 2 GiB 以上を保ち、ページングによる明白な操作停滞がなく、評価完了後の private commit が 8 GiB 以下かを確認する。閉鎖後の残留は closed - baseline（符号付き）で比較し、直後と2秒後を分ける。allocator の予約、共有ページ、システム負荷により baseline に完全に戻らなくても単発でリークと断定しない。長時間反復・キャッシュ改善・意図的メモリ圧力は対象外。数値が揃わない場合は実用性未判定とする。

## 静的なサイズ確認（実測ではない）

Python で同等の JSON 構造を組み立てた参考値: medium 1,903,726 bytes、large 6,545,180 bytes（pretty JSON）、固定データの compact JSON 合計 169,152 / 444,064 bytes。計算上の球と格子の合計は 68,624 / 268,480 頂点、136,712 / 535,696 三角形。いずれも Rust で実際に保存・評価した結果ではない。CI で生成・保存・評価と同時に検査する。

## 証拠と重複回避

既存 #1015（Windows 実機セッション）、#1674（短時間 UI resource）、#1722（プロセス上限/OOM）、#1823/#1825/#1831（CPU document 解放修正）、#1948/#1561（soak）、#1529/#937（scratch/cache）から分離。共有ソース変更なし。専用 CI は PR head を明示 checkout し JSON を artifact 化する。通常 Check が合成 merge ref を検証した場合は区別する。

現時点で作成環境は Linux、Rust/Cargo と直接 GitHub git 接続なし。Windows 実測、ビルド、Rust test、fmt、Clippy、16 GB 実用判定は未確認。結果を捏造せず、最新 head の CI と receipt を確認してから数値を記録する。Draft のまま、main へマージしない。
