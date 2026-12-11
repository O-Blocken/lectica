; Lectica - per-user Windows installer (NSIS 3, zlib/libpng licence).
;
; Installs for the current user only - no admin rights, no autostart registration
; (starting with Windows is opt-in from the app's own settings):
;   %LOCALAPPDATA%\Programs\Lectica\Lectica.exe
;   Start Menu shortcut (plus a desktop shortcut only when the optional task is ticked;
;   unchecked by default)
;   Uninstaller + HKCU uninstall entry (Settings > Apps)
;
; Build it with packaging/windows/package.py, or directly:
;   makensis /DLECTICA_VERSION=0.1.0 /DLECTICA_VERSION_4=0.1.0.0 ^
;            /DLECTICA_EXE=<path to the release lectica.exe> ^
;            /DLECTICA_OUT=<output setup.exe> packaging/windows/lectica.nsi
; Optional defines: LECTICA_ICO, LECTICA_LICENSE, LECTICA_README (default to the
; repository copies). Close Lectica before installing over it: running executables
; cannot be replaced.

!include "MUI2.nsh"
!include "FileFunc.nsh"

!ifndef LECTICA_VERSION
  !define LECTICA_VERSION "0.0.0-dev"
!endif
!ifndef LECTICA_VERSION_4
  !define LECTICA_VERSION_4 "0.0.0.0"
!endif
!ifndef LECTICA_EXE
  !error "Pass /DLECTICA_EXE=<path to the release lectica.exe> (see packaging/windows/README.md)"
!endif
!ifndef LECTICA_ICO
  !define LECTICA_ICO "${__FILEDIR__}\..\..\assets\icons\lectica.ico"
!endif
!ifndef LECTICA_LICENSE
  !define LECTICA_LICENSE "${__FILEDIR__}\..\..\LICENSE"
!endif
!ifndef LECTICA_README
  !define LECTICA_README "${__FILEDIR__}\..\..\README.md"
!endif
!ifndef LECTICA_OUT
  !define LECTICA_OUT "Lectica-Setup-${LECTICA_VERSION}.exe"
!endif

Name "Lectica ${LECTICA_VERSION}"
OutFile "${LECTICA_OUT}"
InstallDir "$LOCALAPPDATA\Programs\Lectica"
InstallDirRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectica" "InstallLocation"
; Per-user install: never triggers UAC.
RequestExecutionLevel user
SetCompressor /SOLID lzma
Unicode true
ManifestDPIAware true
ShowInstDetails show
ShowUnInstDetails show

; Version resource for the setup executable itself.
VIProductVersion "${LECTICA_VERSION_4}"
VIAddVersionKey /LANG=0 "ProductName" "Lectica"
VIAddVersionKey /LANG=0 "ProductVersion" "${LECTICA_VERSION}"
VIAddVersionKey /LANG=0 "FileDescription" "Lectica installer (per-user)"
VIAddVersionKey /LANG=0 "CompanyName" "Lectica contributors"
VIAddVersionKey /LANG=0 "LegalCopyright" "Copyright (C) Lectica contributors"
VIAddVersionKey /LANG=0 "FileVersion" "${LECTICA_VERSION}"

!define MUI_ABORTWARNING
!define MUI_ICON "${LECTICA_ICO}"
!define MUI_UNICON "${LECTICA_ICO}"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Lectica.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch Lectica"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Section "Lectica" SEC_MAIN
  SectionIn RO
  SetOutPath "$INSTDIR"
  SetOverwrite on
  ; Cargo emits `lectica.exe`; install it as `Lectica.exe`.
  File /oname=Lectica.exe "${LECTICA_EXE}"
  File /oname=lectica.ico "${LECTICA_ICO}"
  File "${LECTICA_LICENSE}"
  File "${LECTICA_README}"
  WriteUninstaller "$INSTDIR\Uninstall Lectica.exe"

  ; Use the packaged icon even when Lectica.exe has no embedded icon resource.
  CreateDirectory "$SMPROGRAMS\Lectica"
  CreateShortCut "$SMPROGRAMS\Lectica\Lectica.lnk" "$INSTDIR\Lectica.exe" "" "$INSTDIR\lectica.ico" 0
  CreateShortCut "$SMPROGRAMS\Lectica\Uninstall Lectica.lnk" "$INSTDIR\Uninstall Lectica.exe"

  ; HKCU uninstall entry (Settings > Apps). No HKLM, no Run key: the installer never
  ; registers autostart - that stays opt-in in the app's settings.
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectica" "DisplayName" "Lectica"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectica" "DisplayVersion" "${LECTICA_VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectica" "DisplayIcon" "$INSTDIR\lectica.ico"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectica" "Publisher" "Lectica contributors"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectica" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectica" "UninstallString" '"$INSTDIR\Uninstall Lectica.exe"'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectica" "QuietUninstallString" '"$INSTDIR\Uninstall Lectica.exe" /S'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectica" "URLInfoAbout" "https://github.com/O-Blocken/lectica"
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectica" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectica" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectica" "EstimatedSize" "$0"
SectionEnd

Section /o "Desktop shortcut" SEC_DESKTOP
  CreateShortCut "$DESKTOP\Lectica.lnk" "$INSTDIR\Lectica.exe" "" "$INSTDIR\lectica.ico" 0
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\Lectica.exe"
  Delete "$INSTDIR\lectica.ico"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\Uninstall Lectica.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\Lectica\Lectica.lnk"
  Delete "$SMPROGRAMS\Lectica\Uninstall Lectica.lnk"
  RMDir "$SMPROGRAMS\Lectica"
  Delete "$DESKTOP\Lectica.lnk"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Lectica"
  ; User data (%LOCALAPPDATA%\lectica: settings and the schedule cache) is kept on
  ; purpose: an uninstall must not destroy a student's local data.
SectionEnd
