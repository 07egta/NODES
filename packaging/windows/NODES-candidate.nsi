Unicode true
RequestExecutionLevel user
SetCompressor zlib
!include "MUI2.nsh"
!include "x64.nsh"

!ifndef BUILD_ID
  !error "BUILD_ID must be supplied by packaging"
!endif
!ifndef PAYLOAD
  !error "PAYLOAD must be supplied by packaging"
!endif
!ifndef OUTPUT
  !error "OUTPUT must be supplied by packaging"
!endif
!ifndef PAYLOAD_INCLUDE
  !error "PAYLOAD_INCLUDE must be supplied by packaging"
!endif
!include "${PAYLOAD_INCLUDE}"

; The install folder and registry identifiers keep the former name (NODES) so that
; builds from before and after the December 2026 rename can be installed side by side.
!define ARP "Software\Microsoft\Windows\CurrentVersion\Uninstall\07egta.NODES.${BUILD_ID}"
!define PROG "Software\Classes\07egta.NODES.Morph"
!define OPENWITH "Software\Classes\.morph\OpenWithProgids"
!define SHORTCUT "NODES3D (${BUILD_ID}).lnk"

Name "NODES3D (${BUILD_ID})"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\NODES\${BUILD_ID}"
!define MUI_ICON "${PAYLOAD}\NODES3D.ico"
!define MUI_UNICON "${PAYLOAD}\NODES3D.ico"
ShowInstDetails show
ShowUninstDetails show

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Japanese"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP|MB_OK "このパッケージには64ビットWindowsが必要です。" /SD IDOK
    SetErrorLevel 6
    Abort
  ${EndIf}
  SetShellVarContext current
  SetRegView 64
  ; Do not honor /D: isolate files from data and other builds.
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\NODES\${BUILD_ID}"
  ReadRegStr $0 HKCU "${ARP}" "InstallLocation"
  StrCmp $0 "" +2
    Goto existing
  IfFileExists "$INSTDIR\*.*" existing
  IfFileExists "$INSTDIR" existing
  Return
  existing:
    MessageBox MB_ICONSTOP|MB_OK "このビルドは既に存在するか、作品などが残っています。インストール済みの場合は先にアンインストールし、残った作品は別のフォルダーに移してから再試行してください。" /SD IDOK
    SetErrorLevel 2
    Abort
FunctionEnd

Section "NODES3D" SEC_APP
  SetShellVarContext current
  SetRegView 64
  ClearErrors
  SetOutPath "$INSTDIR"
  IfErrors failed
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  IfErrors failed
  !insertmacro InstallPayload
  IfErrors failed
  SetOutPath "$INSTDIR"
  IfErrors failed
  CreateShortcut "$SMPROGRAMS\${SHORTCUT}" "$INSTDIR\NODES3D.exe" "" "$INSTDIR\NODES3D.ico"
  IfErrors failed

  ; Offer NODES3D in Open With; never modify UserChoice or the default extension value.
  WriteRegStr HKCU "${PROG}" "" "NODES3D project"
  WriteRegStr HKCU "${PROG}\DefaultIcon" "" '"$INSTDIR\NODES3D.ico",0'
  WriteRegStr HKCU "${PROG}\shell\open\command" "" '"$INSTDIR\NODES3D.exe" "%1"'
  WriteRegStr HKCU "${OPENWITH}" "07egta.NODES.Morph" ""
  WriteRegStr HKCU "${ARP}" "DisplayName" "NODES3D (${BUILD_ID})"
  WriteRegStr HKCU "${ARP}" "Publisher" "07egta"
  WriteRegStr HKCU "${ARP}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${ARP}" "DisplayIcon" "$INSTDIR\NODES3D.ico"
  WriteRegStr HKCU "${ARP}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${ARP}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${ARP}" "NoModify" 1
  WriteRegDWORD HKCU "${ARP}" "NoRepair" 1
  IfErrors failed
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  Goto done
  failed:
    SetErrorLevel 3
    Abort "インストールに失敗しました。配布物と残存ファイルを確認してください。"
  done:
SectionEnd

Function un.onInit
  SetShellVarContext current
  SetRegView 64
  ; Refuse a moved uninstaller or a caller-supplied arbitrary _?= directory.
  StrCmp $INSTDIR "$LOCALAPPDATA\Programs\NODES\${BUILD_ID}" valid
    SetErrorLevel 4
    Abort
  valid:
FunctionEnd

; Compare an installed project with the exact embedded original.
; Only delete a byte-for-byte match. Missing/unreadable/changed files are kept.
; The caller must keep NODES3D closed; this is not a concurrent-edit transaction.
Function un.RemoveUnchangedExample
  Pop $0
  ClearErrors
  FileOpen $1 "$0" r
  IfErrors preserve
  FileOpen $2 "$PLUGINSDIR\original-example.morph" r
  IfErrors close_installed
  FileSeek $1 0 END $3
  IfErrors close_both
  FileSeek $2 0 END $4
  IfErrors close_both
  StrCmp $3 $4 0 close_both
  FileSeek $1 0 SET
  IfErrors close_both
  FileSeek $2 0 SET
  IfErrors close_both
  StrCpy $5 0
  compare:
    IntCmp $5 $4 matched read_byte close_both
  read_byte:
    FileReadByte $1 $6
    IfErrors close_both
    FileReadByte $2 $7
    IfErrors close_both
    StrCmp $6 $7 0 close_both
    IntOp $5 $5 + 1
    Goto compare
  matched:
    ; Also require EOF (FileSeek positions are limited by NSIS).
    FileReadByte $1 $6
    IfErrors end_of_file close_both
  end_of_file:
    ClearErrors
    FileClose $2
    FileClose $1
    Delete "$0"
    Return
  close_both:
    FileClose $2
  close_installed:
    FileClose $1
  preserve:
    DetailPrint "Preserving user project: $0"
    ClearErrors
FunctionEnd

Section "Uninstall"
  SetShellVarContext current
  SetRegView 64
  ; Only delete owned files; editable examples need an exact byte comparison.
  SetOutPath "$TEMP"
  ClearErrors
  InitPluginsDir
  IfErrors busy
  !insertmacro RemovePayload
  IfErrors busy
  Delete "$INSTDIR\Uninstall.exe"
  IfErrors busy
  Delete "$SMPROGRAMS\${SHORTCUT}"
  ReadRegStr $0 HKCU "${PROG}\shell\open\command" ""
  StrCmp $0 '"$INSTDIR\NODES3D.exe" "%1"' 0 preserve
    DeleteRegValue HKCU "${OPENWITH}" "07egta.NODES.Morph"
    DeleteRegKey HKCU "${PROG}"
  preserve:
  DeleteRegKey HKCU "${ARP}"
  RMDir "$INSTDIR"
  RMDir "$LOCALAPPDATA\Programs\NODES"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  Goto done
  busy:
    SetErrorLevel 5
    Abort "NODES3D を終了してから再試行してください。"
  done:
SectionEnd
