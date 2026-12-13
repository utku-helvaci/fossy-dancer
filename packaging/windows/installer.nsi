; The Windows installer: puts the VST3 and CLAP plugins where hosts look for them and the app in
; Program Files, with Start menu shortcuts and an uninstaller. Build it with NSIS 3 (on Linux, the
; nsis package) from an unpacked Windows release archive:
;
;   makensis -DVERSION=0.5.0 -DSOURCE=path/to/fossy-dancer-0.5.0-windows-x86_64 \
;     -DOUTFILE=path/to/fossy-dancer-0.5.0-windows-x86_64-setup.exe packaging/windows/installer.nsi
;
; scripts/package.sh windows-installer does that.

Unicode true
!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !error "Pass the version: -DVERSION=x.y.z"
!endif
!ifndef SOURCE
  !error "Pass the unpacked Windows release folder: -DSOURCE=..."
!endif
!ifndef OUTFILE
  !define OUTFILE "fossy-dancer-${VERSION}-windows-x86_64-setup.exe"
!endif

!define NAME "Fossy Dancer"
!define APP "${NAME}.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"

Name "${NAME} ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\${NAME}"
InstallDirRegKey HKLM "${UNINSTALL_KEY}" "InstallLocation"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
ManifestDPIAware true
BrandingText "${NAME} ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${NAME} installer"
VIAddVersionKey "LegalCopyright" "GPL-3.0-or-later"

!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "This installs ${NAME} ${VERSION}: the VST3 and CLAP plugins, and the app, which also shows the dancer on the desktop.$\r$\n$\r$\nClose your DAW before you continue."
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${SOURCE}\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP}"
!define MUI_FINISHPAGE_RUN_TEXT "Start ${NAME}"
!define MUI_FINISHPAGE_RUN_NOTCHECKED
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "${NAME} needs 64-bit Windows."
    Abort
  ${EndIf}
  SetRegView 64
  SetShellVarContext all
FunctionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext all
FunctionEnd

Section "${NAME} app" SecApp
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "${SOURCE}\${APP}"
  File "${SOURCE}\README.md"
  File "${SOURCE}\LICENSE"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateDirectory "$SMPROGRAMS\${NAME}"
  CreateShortcut "$SMPROGRAMS\${NAME}\${NAME}.lnk" "$INSTDIR\${APP}"
  CreateShortcut "$SMPROGRAMS\${NAME}\${NAME} on the desktop.lnk" "$INSTDIR\${APP}" "--desktop"
  CreateShortcut "$SMPROGRAMS\${NAME}\Uninstall ${NAME}.lnk" "$INSTDIR\Uninstall.exe"

  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayName" "${NAME}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "Publisher" "${NAME}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKLM "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegStr HKLM "${UNINSTALL_KEY}" "URLInfoAbout" "https://github.com/utku-helvaci/fossy-dancer"
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "VST3 plugin" SecVst3
  SetOutPath "$COMMONFILES64\VST3\${NAME}.vst3\Contents\x86_64-win"
  File "${SOURCE}\${NAME}.vst3\Contents\x86_64-win\${NAME}.vst3"
  SetOutPath "$COMMONFILES64\VST3\${NAME}.vst3\Contents\Resources"
  File "${SOURCE}\${NAME}.vst3\Contents\Resources\${APP}"
SectionEnd

Section "CLAP plugin" SecClap
  SetOutPath "$COMMONFILES64\CLAP"
  File "${SOURCE}\${NAME}.clap"
SectionEnd

Section /o "Desktop shortcut" SecShortcut
  CreateShortcut "$DESKTOP\${NAME}.lnk" "$INSTDIR\${APP}"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecApp} "The app: the dancer in a window of its own, without a DAW. The plugins use it to show the dancer on the desktop."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecVst3} "For DAWs that load VST3 plugins, in Common Files\VST3."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecClap} "For DAWs that load CLAP plugins, in Common Files\CLAP."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecShortcut} "A shortcut to the app on the desktop."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  Delete "$COMMONFILES64\CLAP\${NAME}.clap"
  RMDir /r "$COMMONFILES64\VST3\${NAME}.vst3"

  Delete "$INSTDIR\${APP}"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${NAME}\${NAME}.lnk"
  Delete "$SMPROGRAMS\${NAME}\${NAME} on the desktop.lnk"
  Delete "$SMPROGRAMS\${NAME}\Uninstall ${NAME}.lnk"
  RMDir "$SMPROGRAMS\${NAME}"
  Delete "$DESKTOP\${NAME}.lnk"

  DeleteRegKey HKLM "${UNINSTALL_KEY}"
SectionEnd
