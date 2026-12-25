# Windows 版の実行時ランタイム

通常の Check で生成する Windows MSVC 版の開発用 ZIP に含まれる `NODES3D.exe` と `nodes-cli.exe` は、Microsoft の `VCRUNTIME140.dll` を参照します。ZIP にこの DLL は同梱していません。対応するランタイムが入っていない PC では、起動前に **Microsoft Visual C++ v14 再頒布可能パッケージ（x64）** が必要です。

## 起動に必要な場合の手順

1. [Microsoft 公式の x64 パッケージ](https://aka.ms/vc14/vc_redist.x64.exe)をダウンロードします。配布先と対応条件は [Microsoft の公式説明](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist)でも確認できます。
2. Microsoft のインストーラーの案内に従って導入します。再起動を求められた場合は、その案内に従ってください。
3. `NODES3D.exe` または `nodes-cli.exe` を開き直します。

`VCRUNTIME140.dll` が見つからないというエラーが出た場合も、上記の公式パッケージを利用してください。アプリを作成した MSVC Build Tools と同じか、それより新しいランタイムが必要です。公式の v14 x64 配布先は更新されるため、古い DLL を個別にコピーする方法は案内していません。

## 実行とビルドの違い

| 用途 | 確認するもの |
|---|---|
| 配布された exe を使う | 上記の実行時ランタイム。Rust や C++ Build Tools の導入は不要です。 |
| ソースからビルドする | Rust、Visual Studio C++ Build Tools、Windows SDK。[README のビルド手順](../README.md)を参照してください。 |

この ZIP にはランタイムの自動インストーラーを含めていません。

## 確認できた範囲

Windows Server 2022 の CI でビルドと自動テストを行い、ダウンロードした MSVC x64 配布物の PE ヘッダーと DLL 参照を確認しました。Windows 11 の新規環境での初回起動、Windows の実 GUI、Intel Arc GPU での表示は未検証です。DLL の参照を調べる検査だけでは、実行時に追加ロードされる依存関係のすべては確認できません。

対象コミット、配布物の hash、検証結果は [CI 実行記録](development/OMEGA_CI_RESULTS.json)に保存しています。

参考：Microsoft [必要な DLL の確認方法](https://learn.microsoft.com/en-us/cpp/windows/determining-which-dlls-to-redistribute)、[最新の Visual C++ 再頒布可能パッケージ](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist)。

## 起動できない場合の診断（開発版）

PowerShell で展開先から実行します。レポートのフォルダーは未作成の名前を指定します。

```powershell
Start-Process -FilePath .\NODES3D.exe -ArgumentList '--startup-check', 'startup-report' -Wait -PassThru
Get-Content .\startup-report\summary.txt
```

通常描画を優先し、失敗時は別プロセスでソフトウェア描画を要求します。各試行は30秒の上限を設け、実アプリのスクリーンショットが単色でないことと正常終了を確認します。これは実操作・描画精度・GPU種別・性能の証明ではありません。ソフトウェア描画もドライバーによっては利用できません。通常編集の起動にはタイムアウトや強制終了はありません。

```powershell
.\NODES3D.exe --software-rendering --compact-window
```

診断レポートは指定フォルダー、通常起動のエラーは可能な場合に %LOCALAPPDATA%\NODES\startup-error.log に記録します。診断は別の設定フォルダーを使用します。ネット接続や追加のアプリ実行時依存は不要です。ただし既存のMSVCランタイム条件は維持します。

### BUG ZERO Ω08 検証マトリクス

- Windows 11 / Intel Core Ultra・Arc、AMD、NVIDIA：実機未検証。
- 125/150/200% DPI、複数モニター、スリープ復帰、オフライン、新規環境のDLL確認：未検証。
- ソフトウェア描画指定は既存Glowのコンテキスト要求であり、DirectX/Vulkanバックエンドではありません。
- CLIの引数処理および起動証拠判定の単体テストを追加。現時点では未実行。
- インストーラー、通常起動の自動フォールバック、GPU別性能測定は今回の変更対象外。


## Windows配布候補（静的CRT）

別の Windows distribution candidate ワークフローは、静的CRT指定で構築した
x64 ZIP とユーザー単位の NSIS インストーラーを生成します。
PEの通常/遅延DLLインポート検査、展開ファイルのSHA-256、
インストール・アンインストール検査を行います。通常の開発用ZIPとは区別してください。
静的CRT指定だけで全ての動的ロード依存がなくなるわけではありません。
署名状況は候補成果物の signature-status.json を確認してください。
未署名の開発候補を正式配布やSmartScreen回避の保証として扱わないでください。

## 設定だけを初期状態に戻す（明示操作）

NODES3Dを全て終了してから、PowerShellで展開先またはインストール先から次を実行します。

```powershell
$p = Start-Process -FilePath .\NODES3D.exe -ArgumentList '--reset-settings' -Wait -PassThru
$p.ExitCode
Get-ChildItem -LiteralPath "$env:LOCALAPPDATA\NODES" -Directory -Filter 'settings-backup-*'
```

終了コード0は設定が退避された、または設定が存在しなかったことを示します。
settings.txt は元のバイトのまま settings-backup-... ディレクトリに移動されます。
次回起動は既定設定を使用します。過去のバックアップ、recovery.morph、
favorites.json、保存済み作品は変更しません。設定ファイル以外の復旧は対象外です。
元に戻したい場合はNODES3Dを終了し、新しいsettings.txtを別名で保存した上で
バックアップのsettings.txtを元の位置にコピーしてください。
アクセス拒否や通常ファイルでない設定パスでは処理を中止します。
起動時に勝手に設定を削除したり、別インスタンスを終了したりしません。

## エラー通知・パニックログ

通常のGUI起動・実行が eframe のエラーで終了した場合、Windowsでは日本語の
メッセージを表示し、既存の別プロセスでのソフトウェア描画指定を案内します。
自動再起動はしません。起動診断の子プロセスは通知ダイアログを出しません。
記録先は通常 %LOCALAPPDATA%\NODES\startup-error.log、
Rustパニックは同じフォルダーの panic.log（1プロセス最初のパニック）です。
設定フォルダーへ書けなければWindowsの一時フォルダーに新規ログの作成を試みます。
パニックは捕捉されてアプリが継続する場合もあります。ネイティブ例外、強制終了、
OSローダー段階のDLL不足、電源断、ハングでログが残る保証はありません。
ログにはエラー由来のパス等が含まれる場合があるため、共有前に内容を確認してください。

## 追加のWindows CI確認

配布候補のZIPを日本語・空白のあるフォルダーに展開し、実行ファイルを起動します。
別の日本語設定フォルダーで、設定欠損・不正UTF-8・繰り返し退避・非ファイル拒否・
作品/お気に入りの非変更を必須チェックとします。インストール済みEXEも同じ
設定テストを行います。GUI起動チェックは30秒ずつの既存プローブを利用し、
startup-smoke.json とプローブログに実際の結果を保存します。
ホストされたWindows ServerにGUIやGPUがない場合もあるため、GUI不合格を
CLI成功で置き換えず、候補の証拠に未確認と明記します。
Windows 11クリーン実機、Intel Core Ultra/Arc、125/150/200% DPI、
実際の非管理者ACL、ドライバー不足、SmartScreen、オフラインは別途実機検証が必要です。
