# Windows 版の実行時ランタイム

Windows MSVC 版の開発用 ZIP に含まれる `NODES.exe` と `nodes-cli.exe` は、Microsoft の `VCRUNTIME140.dll` を参照します。ZIP にこの DLL は同梱していません。対応するランタイムが入っていない PC では、起動前に **Microsoft Visual C++ v14 再頒布可能パッケージ（x64）** が必要です。

## 起動に必要な場合の手順

1. [Microsoft 公式の x64 パッケージ](https://aka.ms/vc14/vc_redist.x64.exe)をダウンロードします。配布先と対応条件は [Microsoft の公式説明](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist)でも確認できます。
2. Microsoft のインストーラーの案内に従って導入します。再起動を求められた場合は、その案内に従ってください。
3. `NODES.exe` または `nodes-cli.exe` を開き直します。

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
Start-Process -FilePath .\NODES.exe -ArgumentList '--startup-check', 'startup-report' -Wait -PassThru
Get-Content .\startup-report\summary.txt
```

通常描画を優先し、失敗時は別プロセスでソフトウェア描画を要求します。各試行は30秒の上限を設け、実アプリのスクリーンショットが単色でないことと正常終了を確認します。これは実操作・描画精度・GPU種別・性能の証明ではありません。ソフトウェア描画もドライバーによっては利用できません。通常編集の起動にはタイムアウトや強制終了はありません。

```powershell
.\NODES.exe --software-rendering --compact-window
```

診断レポートは指定フォルダー、通常起動のエラーは可能な場合に %LOCALAPPDATA%\NODES\startup-error.log に記録します。診断は別の設定フォルダーを使用します。ネット接続や追加のアプリ実行時依存は不要です。ただし既存のMSVCランタイム条件は維持します。

### BUG ZERO Ω08 検証マトリクス

- Windows 11 / Intel Core Ultra・Arc、AMD、NVIDIA：実機未検証。
- 125/150/200% DPI、複数モニター、スリープ復帰、オフライン、新規環境のDLL確認：未検証。
- ソフトウェア描画指定は既存Glowのコンテキスト要求であり、DirectX/Vulkanバックエンドではありません。
- CLIの引数処理および起動証拠判定の単体テストを追加。現時点では未実行。
- インストーラー、通常起動の自動フォールバック、GPU別性能測定は今回の変更対象外。
