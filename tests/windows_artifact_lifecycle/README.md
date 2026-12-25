# Windows 配布成果物の独立受入試験（#1116 / #870）

既存の Actions artifact を対象とし、製品 Rust、nodes-agent、NSIS、配布
workflow、既存 smoke を一切変更しない。Python 3.10+ 標準ライブラリのみを
QA に用いる（Rust 製品のランタイム依存ではない）。ビルドし直さないので
公開候補そのものを試験できる。Windows の registry・プロセス操作は OS
標準 API を利用するため QA に限定した Python を選択した。

## 入力の信頼境界・静的検査

GitHub Actions の artifact ID、実 checkout SHA（PR head と merge SHA を
混同しない）、外側 archive の digest を GitHub の run / artifact API
から独立に取得する。展開済みフォルダや SHA256SUMS.txt だけでは代用不可。
対象は #1116 の schema 2 の公開 candidate（テスト用 -test1/-test2 は不可）。
古い schema や異なる形式は別検証が必要。信頼済み archive に限定し、
未知の巨大 ZIP、署名の暗号学的検証、汎用 ZIP sanitizer には使わない。

以下は 2026-12-08 の取得済み実データ（期限 2026-12-21）:
- [旧 run](https://github.com/07egta/NODES/actions/runs/47844628890/artifacts/16074914193)
  head efd9af05fd6176f0b5d471ddd18a94b84ae31f4b / checkout
  7b82879a9b09c97e550b45c7b9e7652f41871178 / digest
  acbb671e850c4d2cfa408a56711631ce23475a9ddff84efabceb5215725ca826
- [新 run](https://github.com/07egta/NODES/actions/runs/47938198472/artifacts/16114778347)
  head 03b0a944ba369a3f908b8817368bae97fad469a9 / checkout
  44697a00ed50922f746a322d1d65145fe7de3264 / digest
  8e312a4f23f301d79bc05895f521889eebb6078310b15cf9b559dd344cb8f491

リポジトリの tests/windows_artifact_lifecycle で実行（ダウンロードした
外側 ZIP を old.zip / new.zip とする。解凍しない）:

```powershell
python -m unittest -v
python audit.py --artifact old.zip 7b82879a9b09c97e550b45c7b9e7652f41871178 acbb671e850c4d2cfa408a56711631ce23475a9ddff84efabceb5215725ca826 --artifact new.zip 44697a00ed50922f746a322d1d65145fe7de3264 8e312a4f23f301d79bc05895f521889eebb6078310b15cf9b559dd344cb8f491 --report static.json
```

1 個の candidate も指定可能。2 個は旧→新の順に指定し、同一 build は拒否。
外側 digest、CRC、トップレベル checksum、inner ZIP 全ファイル・バイト数、
manifest 同一性、x64 PE と実行ファイル一覧、署名**証拠**のハッシュ、
既存 CI 証拠の source を照合する。署名証拠は Authenticode の独立再検証
ではない。署名なし development を許容するが stable 公開許可にはならない。

## Windows 11 実機・VM（破壊的試験、通常の PC では実行禁止）

1. 新規 Windows 11 x64 VM の snapshot を取得。NODES 未導入の日本語名の
   ローカル標準ユーザーを作り、実際の LOCALAPPDATA パスに日本語が含まれる
   こと、Administrators グループに所属しないことを確認。
2. QA 用 Python と検証済み artifacts、スクリプトを事前に用意。VM の仮想 NIC
   を切断し、Wi-Fi/VPN/共有 NIC 等も切断。ネットワーク遮断は手動で行う。
   スクリプトは Get-NetAdapter による Up 数ゼロを各起動前後で確認するが、
   連続パケット監視や全通信経路の証明ではない。OS build・ユーザー種別・
   ネットワーク遮断方法を別途記録する。
3. 標準ユーザーで、上記のコマンドの最後に
   `--windows-disposable-vm` を追加し、report を windows.json に変更して実行。
   既存プロファイルに NODES のフォルダや登録があると拒否する。
   自動テストは ZIP の展開・日本語パス/別 CWD・headless catalog と
   CLI validate/export-stl、ZIP の side-by-side 配置と削除、NSIS /S 新規導入、
   同一 build の再導入拒否、旧→新 side-by-side、HKCU ARP / shortcut /
   OpenWith、HKLM ARP 不在、UserChoice 不変、旧版削除後の新版生存、
   最終アンインストール、ユーザー作品/設定 sentinel/所有外ファイル保持を
   確認する。異なる version の project 互換は実際に異なる version を入力
   した場合のみ判定。自動更新や slot pointer の変更は対象外。
   Windows 実行の結果は NOT_RUN/PASS/FAIL とし、失敗時は作業ディレクトリを
   残す。通常の PC では使用せず snapshot を戻す。手動で registry を削除しない。
4. 別のクリーン snapshot で、Python/開発ツールなし・ネット切断のまま、
   ZIP を日本語/空白パスに展開し Explorer から NODES3D.exe を起動。
   画面が表示され、空グラフを作成、サンプル .morph を開き、保存し、再度開き、
   STL 出力できることを確認。新旧を別フォルダに配置し旧作品を新版で開く。
   旧フォルダ削除後の新版起動、作品保存先の保持を確認。
5. snapshot を戻し NSIS を通常 GUI から新規導入する。UAC 資格情報要求が
   ないこと、スタートメニューと「インストールされているアプリ」から起動/
   アンインストールできること、.morph OpenWith と既存既定アプリ不変、
   旧版を残して新版導入、旧→新の順に削除、設定・作品保持を確認。
   SmartScreen や署名による警告は記録し保護を無効化しない。
6. GUI の成否・起動時間・スクリーンショット・エラー・実 OS build・使用
   candidate digest を保存する。手動 GUI は自動 headless PASS で代用しない。
   異版の自動更新、署名済み stable、別 OS/ドライバ/DPI は独立項目。

## 今回の確認結果

Linux Python 3.13.5: 実 artifact 2 個で static PASS、各 482 manifest entries
（合計 964）、外側 digest と内側 payload 全照合 PASS。unittest 4 test cases
PASS（unsafe path 7 subcases、symlink、誤 digest、誤 source）。py_compile PASS。
2 artifact とも development 0.1.0、agent_available=false、署名証拠 NotSigned。
古い/新しい commit の違いは実製品 version 更新成功を意味しない。

#1116 の最新取得 head 03b0a944 の Check 47938198535 / Windows distribution
47938198472 / macOS 47938198364 は success。Windows は合成 commit 44697a00
を checkout した。Windows 既存 CI の installer-smoke は同一ソース 2 slot、
portable-update は同一ソースの rollback / negative tests。CI 証拠の installed
path は C:\Users\runneradmin\AppData\Local\Programs\NODES\... であり、
標準ユーザーの日本語 profile や実オフライン動作とは区別する。
#870 head 450852e9cd9d2e7fd55cf7198960e09d35555f4f の Check 47617610579、
Windows distribution 47617610580 は success だが現在 mergeable=false。
両 PR は未マージ。Windows 実機・pwsh・Wine なしのため今回の新規 Windows
ハーネス、対話 GUI、真の一般ユーザー/オフライン導入、異なる製品 version
更新は NOT_RUN。Linux 成功を Windows 実機合格として扱わない。

Scope: this directory only. #1116 / #870 のブランチを変更せず、main には
マージしない。新規スクリプトは手動で実行するもので workflow を増やさない。
