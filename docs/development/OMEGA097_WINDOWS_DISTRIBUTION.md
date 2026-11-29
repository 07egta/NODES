# Ω097 Windows 配布・更新
着手: 2026-11-29 JST。基点: c5692ebdcc1f103685b76e97345651e6630872b2 (main)。
担当: Ω097。AI: ChatGPT。実装対象を Windows x64 配布生成・インストーラ・検証に限定する。main の直接変更なし。
 
## 調査と決定
- AGENTS.md、CONTRIBUTING.md、Cargo.toml、NODE_COVERAGE.md、ROADMAP.md、STATUS.md、ARCHITECTURE.md、README.md、WINDOWS_RUNTIME.md、Windows CI、CLI/GUI 起動引数と復旧ファイルの場所を確認。
- #105 (ZIP と CLI)、#111 (再現性)、#118 (起動) は閉じている。現 main の .github/workflows/windows.yml には GUI のみを含む別 ZIP があり、docs/WINDOWS_RUNTIME.md に VCRUNTIME140.dll の外部依存が記録されている。共有 Check は改変せず、独立の配布候補で検証する。#208 の実 GUI は別途必要。
- Rust static CRT の公式説明: https://doc.rust-lang.org/reference/linkage.html 。MSVC x64 target の +crt-static を配布ビルドだけに適用し、PE の依存 DLL を検査する。フラグだけでは動的読み込みやクリーン PC の起動保証にならない。
- Microsoft DLL 配布条件: https://learn.microsoft.com/en-us/cpp/windows/determining-which-dlls-to-redistribute 。DLL の無断同梱はしない。
- インストーラは NSIS (https://nsis.sourceforge.io/Docs/Chapter4.html, https://nsis.sourceforge.io/Docs/AppendixI.html)。zlib 圧縮のみ使用（LZMA の CPL を避ける）。ビルド時のみ使用する専用宣言スクリプト。通常利用に Rust/PowerShell/Python/Node.js/.NET を要求しない。Windows runner に NSIS 3.10 の記載あり: https://github.com/actions/runner-images/blob/main/images/windows/Windows2022-Readme.md 。コンパイラは実際の版を記録。
- Microsoft OpenWithProgids: https://learn.microsoft.com/en-us/windows/win32/shell/how-to-include-an-application-on-the-open-with-dialog-box 。HKCU の関連付け候補のみ登録し、既定アプリ/UserChoice を奪わない。main は .morph 引数のみ GUI で開くので .morphpart は関連付けない。
- インストール先は %LOCALAPPDATA%\\Programs\\NODES 以下。復旧ファイルの %LOCALAPPDATA%\\NODES とは分離。更新は別のビルド ID のディレクトリに並存インストールし、新しいショートカットを登録する。ユーザーの文書、設定、復旧を削除しない。署名なしの自動更新・ダウンロードは行わない。
 
## 検証計画
1. x64 static CRT ビルドと直接 DLL 依存検査、署名状態・SHA-256、ZIP 内容確認。
2. NSIS で GUI/CLI と文書・ライセンスを含め、ユーザー単位のアンインストールと関連付けを実装。
3. Windows CI で同梱 CLI のビルド、保存、STL 出力、インストール/再インストール/アンインストールのスモークテスト。Windows Server CI を一般ユーザーのクリーン Windows 11 実機と同一視しない。
4. GUI 操作、GPU、クリーン Windows、署名・配布ライセンス精査、別アーキテクチャは残る。 
   
現時点: 着手記録。ローカル cargo/rustc/pwsh/makensis/wine が見つからず、直接 Git は DNS 解決不可。GitHub connector のみで保全、未実行試験は未実行と記録する。
