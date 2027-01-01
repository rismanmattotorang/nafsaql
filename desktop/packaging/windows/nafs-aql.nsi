; Nafs-Aql desktop installer for Windows (Phase 45), built in CI by .github/workflows/desktop.yml:
;   makensis /DVERSION=0.3.0 /DSRC=desktop\target\release desktop\packaging\windows\nafs-aql.nsi
; Installs the desktop app for the current user (no administrator rights), a Start menu entry and an uninstaller.
; The app talks to a Nafs-Aql gateway (Settings > Connection, default http://127.0.0.1:8080); the gateway and the
; models run on macOS or Linux, or in Docker (deploy/docker), and are not part of this installer.
Unicode true
!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!ifndef SRC
  !define SRC "..\..\target\release"
!endif
!define APP "Nafs-Aql"
Name "${APP} ${VERSION}"
OutFile "Nafs-Aql-${VERSION}-windows-x64-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
InstallDirRegKey HKCU "Software\${APP}" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
Icon "nafs-aql.ico"
UninstallIcon "nafs-aql.ico"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "Dirac R&D Team"
VIAddVersionKey "LegalCopyright" "Apache-2.0"
VIAddVersionKey "FileDescription" "${APP} desktop"

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Section "Install"
  SetOutPath "$INSTDIR"
  File "/oname=Nafs-Aql.exe" "${SRC}\nafs-aql-desktop.exe"
  File "nafs-aql.ico"
  File "/oname=LICENSE.txt" "..\..\..\LICENSE"
  File "/oname=NOTICE.txt" "..\..\..\NOTICE"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateDirectory "$SMPROGRAMS\${APP}"
  CreateShortcut "$SMPROGRAMS\${APP}\${APP}.lnk" "$INSTDIR\Nafs-Aql.exe" "" "$INSTDIR\nafs-aql.ico"
  CreateShortcut "$SMPROGRAMS\${APP}\Uninstall ${APP}.lnk" "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\${APP}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\${APP}" "Version" "${VERSION}"
  !define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP}"
  WriteRegStr HKCU "${UNINST}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${UNINST}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST}" "Publisher" "Dirac R&D Team"
  WriteRegStr HKCU "${UNINST}" "DisplayIcon" "$INSTDIR\nafs-aql.ico"
  WriteRegStr HKCU "${UNINST}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UNINST}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\Nafs-Aql.exe"
  Delete "$INSTDIR\nafs-aql.ico"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\NOTICE.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APP}\${APP}.lnk"
  Delete "$SMPROGRAMS\${APP}\Uninstall ${APP}.lnk"
  RMDir "$SMPROGRAMS\${APP}"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP}"
  DeleteRegKey HKCU "Software\${APP}"
SectionEnd
