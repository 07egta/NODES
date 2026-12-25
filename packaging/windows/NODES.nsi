Unicode true
; Shown names and file names are NODES3D. The install folder, the uninstall key and
; the file class keep the former name, so this replaces an installed NODES in place.
Name "NODES3D"
OutFile "NODES3D-Setup-x64.exe"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\NODES"
SetCompressor zlib
!include "MUI2.nsh"
!include "x64.nsh"
!ifndef PAYLOAD
  !error "Define PAYLOAD as the staged distribution directory"
!endif
!if /FileExists "${PAYLOAD}\nodes-agent.exe"
  !define NODES_INCLUDE_AGENT
!endif
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\NODES"
!define CLASS "Software\Classes\NODES.Project"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Japanese"

Function .onInit
  ${IfNot} ${RunningX64}
    Abort "Windows x64 is required."
  ${EndIf}
  SetRegView 64
  SetShellVarContext current
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\NODES"
FunctionEnd

Section
  SetOutPath "$INSTDIR"
  SetOverwrite on
  ClearErrors
  File "${PAYLOAD}\NODES3D.exe"
  IfErrors failed
  ; The same application before the December 2026 rename. Fails while it is running.
  Delete "$INSTDIR\NODES.exe"
  IfErrors failed
  File "${PAYLOAD}\nodes-cli.exe"
  !ifdef NODES_INCLUDE_AGENT
    File "${PAYLOAD}\nodes-agent.exe"
  !endif
  File "${PAYLOAD}\LICENSE-MIT"
  File "${PAYLOAD}\LICENSE-APACHE"
  File "${PAYLOAD}\BUILD-INFO.txt"
  File "${PAYLOAD}\README.md"
  File "${PAYLOAD}\SHA256SUMS.txt"
  SetOutPath "$INSTDIR\distribution"
  File /r "${PAYLOAD}\licenses"
  File /r "${PAYLOAD}\docs"
  ; An installed example can become a user project. Never overwrite it.
  SetOverwrite off
  File /r "${PAYLOAD}\examples"
  SetOverwrite on
  IfErrors failed
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  IfErrors failed
  WriteRegStr HKCU "${CLASS}" "" "NODES3D Project"
  WriteRegStr HKCU "${CLASS}\DefaultIcon" "" "$INSTDIR\NODES3D.exe,0"
  WriteRegStr HKCU "${CLASS}\shell\open\command" "" '"$INSTDIR\NODES3D.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\.morph\OpenWithProgids" "NODES.Project" ""
  WriteRegStr HKCU "${UNKEY}" "DisplayName" "NODES3D"
  WriteRegStr HKCU "${UNKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "DisplayIcon" "$INSTDIR\NODES3D.exe"
  WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UNKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNKEY}" "NoRepair" 1
  CreateShortCut "$SMPROGRAMS\NODES3D.lnk" "$INSTDIR\NODES3D.exe"
  Delete "$SMPROGRAMS\NODES.lnk"
  IfErrors failed
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  Goto done
failed:
  SetErrorLevel 1
  Abort "Installation failed. Close NODES3D and retry."
done:
SectionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext current
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\NODES"
FunctionEnd

Section "Uninstall"
  ClearErrors
  Delete "$INSTDIR\NODES3D.exe"
  Delete "$INSTDIR\nodes-cli.exe"
  !ifdef NODES_INCLUDE_AGENT
    Delete "$INSTDIR\nodes-agent.exe"
  !endif
  IfErrors failed
  Delete "$INSTDIR\LICENSE-MIT"
  Delete "$INSTDIR\LICENSE-APACHE"
  Delete "$INSTDIR\BUILD-INFO.txt"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\SHA256SUMS.txt"
  ; Distribution assets deliberately retained rather than recursively deleting
  ; potentially user-modified examples or arbitrary files.
  Delete "$SMPROGRAMS\NODES3D.lnk"
  DeleteRegValue HKCU "Software\Classes\.morph\OpenWithProgids" "NODES.Project"
  DeleteRegKey HKCU "${CLASS}"
  DeleteRegKey HKCU "${UNKEY}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  Goto done
failed:
  SetErrorLevel 1
  Abort "Close NODES3D before uninstalling."
done:
SectionEnd
