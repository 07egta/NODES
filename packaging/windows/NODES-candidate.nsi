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

!define ARP "Software\Microsoft\Windows\CurrentVersion\Uninstall\07egta.NODES.${BUILD_ID}"
!define PROG "Software\Classes\07egta.NODES.Morph"
!define OPENWITH "Software\Classes\.morph\OpenWithProgids"
!define SHORTCUT "NODES (${BUILD_ID}).lnk"

Name "NODES (${BUILD_ID})"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\NODES\${BUILD_ID}"
!define MUI_ICON "${PAYLOAD}\NODES.ico"
!define MUI_UNICON "${PAYLOAD}\NODES.ico"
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
    MessageBox MB_ICONSTOP|MB_OK "このビルドは既に存在します。先にアンインストールしてください。" /SD IDOK
    SetErrorLevel 2
    Abort
FunctionEnd

Section "NODES" SEC_APP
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
  CreateShortcut "$SMPROGRAMS\${SHORTCUT}" "$INSTDIR\NODES.exe" "" "$INSTDIR\NODES.ico"
  IfErrors failed

  ; Offer NODES in Open With; never modify UserChoice or the default extension value.
  WriteRegStr HKCU "${PROG}" "" "NODES project"
  WriteRegStr HKCU "${PROG}\DefaultIcon" "" '"$INSTDIR\NODES.ico",0'
  WriteRegStr HKCU "${PROG}\shell\open\command" "" '"$INSTDIR\NODES.exe" "%1"'
  WriteRegStr HKCU "${OPENWITH}" "07egta.NODES.Morph" ""
  WriteRegStr HKCU "${ARP}" "DisplayName" "NODES (${BUILD_ID})"
  WriteRegStr HKCU "${ARP}" "Publisher" "07egta"
  WriteRegStr HKCU "${ARP}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${ARP}" "DisplayIcon" "$INSTDIR\NODES.ico"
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

Section "Uninstall"
  SetShellVarContext current
  SetRegView 64
  ; Only delete our exact manifest, never recursively delete user directories.
  SetOutPath "$TEMP"
  ClearErrors
  !insertmacro RemovePayload
  IfErrors busy
  Delete "$INSTDIR\Uninstall.exe"
  IfErrors busy
  Delete "$SMPROGRAMS\${SHORTCUT}"
  ReadRegStr $0 HKCU "${PROG}\shell\open\command" ""
  StrCmp $0 '"$INSTDIR\NODES.exe" "%1"' 0 preserve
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
    Abort "NODES を終了してから再試行してください。"
  done:
SectionEnd
