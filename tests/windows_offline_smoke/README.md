# Windows オフライン初回起動・基本グラフ受入試験

基準 main: `29305e2b9b9015ac1143966cab004438eed03623`。本変更は QA のみ。
#1116（配布・更新）、#870（起動診断）、#1446（ZIP/NSIS ライフサイクル）には
変更を加えない。既存の配布ヘルパーを呼び出す専用 workflow であり、
インストーラーや製品コード、AI 接続、依存、速度最適化は変更しない。

## 基準ソースから判明したこと

| 項目 | 静的監査の結果 |
|---|---|
| 通常 Check の開発 ZIP | docs/WINDOWS_RUNTIME.md は VCRUNTIME140.dll と x64 VC++ v14 再頒布パッケージを要件と明記。DLL/ランタイムは同梱しない。新規 PC の DLL 不足は未検証。 |
| static CRT 配布候補 | .github/workflows/windows-distribution.yml は +crt-static でビルド、scripts/windows_distribution.py は直接・遅延 PE import の外部 MSVC CRT を拒否。動的ロード、OS DLL、GPU ドライバーまで保証しない。 |
| 初回のフォント | src/theme.rs の configure 部分は assets/MorphletJP.ttf を include_bytes! で埋め込み、eframe の既定フォントも Cargo.toml で有効。フォントの初回ネット取得を要求する設計ではない。 |
| 基本操作 | docs/CLI.md、src/bin/nodes-cli.rs の catalog/build/validate/evaluate/apply はローカル Graph API と persistence を呼ぶ。外部 LLM、Rhino/GH、Rust、C++ Build Tools を実行時に要求する経路ではない。src/app.rs の評価 worker はローカル。 |
| 外部 API | src/lib.rs / Cargo.toml / 上記経路の確認範囲に必須の AI HTTP provider はない。src/remote_nodes.rs の「remote」はグラフ内部の名前付き接続。すべての依存の通信、任意プラグイン、AI、外部リンクや GPU ドライバーの挙動は未監査。 |
| 初回取得 | GitHub Actions artifact/配布 ZIP の取得と、必要なら Microsoft 公式 x64 VC++ 再頒布インストーラーの取得は別のオンライン機で事前実施。Rust/Cargo/NSIS/依存ダウンロードはビルド工程であり利用者の起動条件と区別。 |

参照: [runtime](../../docs/WINDOWS_RUNTIME.md), [CLI](../../docs/CLI.md),
[distribution workflow](../../.github/workflows/windows-distribution.yml),
[PE helper](../../scripts/windows_distribution.py), [GUI probe](../../src/startup.rs).
基準 main の push Check は調査時点で cancelled の run が返り、当該 SHA の成功済み
Windows 配布物を確認できなかった。別 SHA の成功を本 SHA の成功とみなさない。

## A: CI (限定的な outbound deny)

専用 CI は PR の head SHA を明示 checkout し、既存の static CRT ヘルパーで
新しい ZIP を作り、展開した二つの exe を検査する。ビルド/checkout はオンライン。
Python はテストハーネスの依存であって製品依存ではない。CI は実際に検査した
inner ZIP と SHA256 テキストを別 artifact として保存し、同じバイト列の VM 試験を可能にする。

実行前に新規の exe 固有 Windows Firewall outbound block rule を作成し、
ActiveStore の三 profile と rule/application filter を確認する。同様に curl.exe
を一時的に遮断し GitHub API への非認証 HTTPS 接続が前/中/後で成功/失敗/成功に
なることを確認する。実行後に自分が作った rule のみ削除する。ホストの NIC や
グローバル設定を変更しない。強制キャンセル時は disposable runner の廃棄に依存。

これは NODES 二 exe の通常の直接 outbound 制限の試験であり、ホスト全体の
物理切断、子プロセス/OS サービス/loopback、DNS 等の通信ゼロやクリーン Windows
の証明ではない。Windows Server runner の GUI が描画不能の場合、CLI 成功を
GUI 成功に転用せず receipt に別々の判定を保存し CI は非成功となる。

## B: 新規 Windows 11 VM (本番相当、未実測)

1. 信頼できる別機で対象の inner ZIP、独立取得した SHA-256、checkout の full SHA
   を記録。旧通常 ZIP と static 候補は別々に扱う。必要なら公式 VC++ x64
   インストーラーも事前取得して署名とハッシュを確認。VM には事前に QA 用
   Python 3.11+ と本ディレクトリを媒体で転送する（製品に Python は不要）。
2. Windows 11 x64 新規 snapshot を作り、通常ユーザーで試す。GPU/ドライバー、
   OS build、言語、既存 VC++ x64 の有無を記録。ネットワークはホスト側で全 NIC
   を取り外し、共有ネットワーク/プロキシ/VPN を無効にする。ネットワークは
   復元するまで接続しない。VM モードは非 loopback の connected IP interface
   と既定 route がないことを前後で確認するが、物理切断の証拠は operator が残す。
3. 以下の PowerShell 例で既知の hash と一致することを確かめてから新規フォルダに
   展開。通常 ZIP で DLL 不足が出たら失敗のまま記録し、別 snapshot に事前取得済み
   の VC++ 再頒布パッケージを導入して再試験。ランタイム導入済みの成功を
   未導入環境の成功と混同しない。static 候補は runtime を導入する前に試す。

```powershell
$zip = 'C:\QA\candidate.zip'
$expected = '<trusted 64 lowercase hex SHA256>'
$source = '<actual 40 lowercase hex checkout SHA>'
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant() -cne $expected) { throw 'Wrong ZIP' }
Expand-Archive -LiteralPath $zip -DestinationPath 'C:\QA\extracted'
python -B .\smoke.py --mode vm --archive $zip --sha256 $expected --source $source --package 'C:\QA\extracted' --output 'C:\QA\evidence-first'
```

4. 新規 VM ユーザーで、NIC を外したまま **通常の NODES3D.exe** を起動。
   新規キャンバスを作成し数値ノード2個と加算ノード1個を配置。7 と 5 を入れ、
   a/b に接続して 12 を確認。Ctrl+S で日本語・空白を含む新しい .morph へ保存。
   7 を 11 に変更し 16 を確認し別名保存。アプリを終了し、再起動して編集後の
   作品を開き、接続・値・結果を確認する。各段階のスクリーンショットと保存
   ファイル hash、日時、物理ネット切断を証明する hypervisor 設定を保存。
   保存した 11+5 の3ノード作品は同じ harness を別の新規出力フォルダで
   `--gui-project 'C:\QA\operator changed.morph'` とともに再実行し CLI で独立読戻し。
   この読戻しだけでは GUI 操作の証明ではない。
5. NSIS の場合は別 snapshot で事前取得済み installer をネット切断後に起動し、
   上記 GUI 手順をインストール済み exe で実施。インストーラーの実行や
   uninstall/side-by-side は #1446 に委ね、当 harness は ZIP の exe に限定。

## 合格条件 / 証跡

- 同一 ZIP/source と両 exe の実バイトをハッシュ照合。完全な配布物の全ファイル
  監査は既存配布ヘルパー/#1446 に委ねる。
- GUI: 独立した新規 profile ごとに実 NODES --startup-probe を最大35秒で実行、
  正常終了・app-created・frame-rendered を要求。preferred / software を分離。
- CLI: 空の cwd・新規環境、API credential/proxy/Cargo PATH を継承せず、catalog、
  build→validate→evaluate (12)→apply→validate→evaluate (16) の実プロセスを
  各30秒以内に実行。3ノード、数値2個、正しい Data Tree と値、保存ファイルの
  SHA と原本の不変を検査する。GUI 操作や性能を代替する試験ではない。
- receipt.json の mode、source、archive/EXE hash、コマンド exit/timeout、
  profile、network before/after、各 GUI/CLI 判定、エラーを確認。
  runtime_observations は System32/アプリフォルダの代表 DLL の存在と VC++ x64
  登録状態を記録する。存在だけでロード成功・互換性・クリーン OS を判定しない。
  `clean_os_verified` と `interactive_gui_verified` は常に false（別途実機証拠必要）。
  stdout/stderr と startup log は出力ディレクトリに保存。未成功/遮断未確認は
  exit 1 とする。実機情報や作品を共有する前に確認すること。
- `python -B -m unittest discover -s tests/windows_offline_smoke -v` は合成
  receipt/manifest の負例を含むハーネス試験のみ。実製品の成功を意味しない。

この Draft の提出時点では Windows 11 新規 VM、通常の対話 GUI、installer の
オフライン起動、実機 GPU は未確認。CI の実行結果も対象 head の結果で判断する。
