; The Windows installer: a wizard that puts the VST3 and CLAP plugins where hosts look for them
; and the app in Program Files, with Start menu shortcuts and an uninstaller, then says how to find
; the plugin in a DAW and where dancers go, and can start the app, which opens its own guide. It
; speaks Turkish on a Windows that does, and English otherwise. Build it with NSIS 3 (on Linux, the
; nsis package) from an unpacked Windows release archive:
;
;   makensis -INPUTCHARSET UTF8 -DVERSION=0.9.0 \
;     -DSOURCE=path/to/fossy-dancer-0.9.0-windows-x86_64 \
;     -DOUTFILE=path/to/fossy-dancer-0.9.0-windows-x86_64-setup.exe packaging/windows/installer.nsi
;
; scripts/package.sh windows-installer does that.

Unicode true
!include "MUI2.nsh"
!include "nsDialogs.nsh"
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
!define MANUAL "https://github.com/utku-helvaci/fossy-dancer#using-it"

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
!define MUI_WELCOMEPAGE_TITLE "$(WelcomeTitle)"
!define MUI_WELCOMEPAGE_TEXT "$(WelcomeText)"
!insertmacro MUI_PAGE_WELCOME
!define MUI_LICENSEPAGE_TEXT_TOP "$(LicenseText)"
!insertmacro MUI_PAGE_LICENSE "${SOURCE}\LICENSE"
!define MUI_COMPONENTSPAGE_TEXT_TOP "$(ComponentsText)"
!insertmacro MUI_PAGE_COMPONENTS
!define MUI_DIRECTORYPAGE_TEXT_TOP "$(DirectoryText)"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
Page custom NextStepsPage
!define MUI_FINISHPAGE_TITLE "$(FinishTitle)"
!define MUI_FINISHPAGE_TEXT "$(FinishText)"
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "$(FinishStart)"
!define MUI_FINISHPAGE_RUN_FUNCTION StartApp
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(FinishManual)"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION OpenManual
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; The first is for every Windows in a language not listed here.
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Turkish"

LangString WelcomeTitle ${LANG_ENGLISH} "Welcome to ${NAME} ${VERSION}"
LangString WelcomeTitle ${LANG_TURKISH} "${NAME} ${VERSION} kurulumuna hoş geldiniz"
LangString WelcomeText ${LANG_ENGLISH} "${NAME} is a character that dances in time with your music, in your DAW or on its own.$\r$\n$\r$\nThis wizard installs the VST3 and CLAP plugins and the app. It takes four steps: the license, what to install, where to put the app, and a page on what to do next.$\r$\n$\r$\nClose your DAW before you continue, so it picks up the plugins when it starts again."
LangString WelcomeText ${LANG_TURKISH} "${NAME}, DAW'ınızda ya da tek başına, müziğinizin ritmine ayak uydurarak dans eden bir karakterdir.$\r$\n$\r$\nBu sihirbaz VST3 ve CLAP eklentileri ile uygulamayı kurar. Dört adım sürer: lisans, neyin kurulacağı, uygulamanın nereye konacağı ve sonrasında ne yapacağınızı anlatan bir sayfa.$\r$\n$\r$\nDevam etmeden önce DAW'ınızı kapatın; böylece yeniden açıldığında eklentileri bulur."
LangString LicenseText ${LANG_ENGLISH} "${NAME} is free software: you may use, share and change it under the GPL."
LangString LicenseText ${LANG_TURKISH} "${NAME} özgür yazılımdır: GPL koşullarıyla kullanabilir, paylaşabilir ve değiştirebilirsiniz."
LangString ComponentsText ${LANG_ENGLISH} "Pick the plugin formats your DAW loads. Not sure? Keep both: a DAW lists the one it supports."
LangString ComponentsText ${LANG_TURKISH} "DAW'ınızın desteklediği eklenti biçimlerini seçin. Emin değilseniz ikisini de bırakın: DAW'ınız desteklediğini listeler."
LangString DirectoryText ${LANG_ENGLISH} "The app goes in this folder. The plugins always go in Windows' shared VST3 and CLAP folders, where every DAW looks for them."
LangString DirectoryText ${LANG_TURKISH} "Uygulama bu klasöre kurulur. Eklentiler ise her DAW'ın baktığı yere, Windows'un ortak VST3 ve CLAP klasörlerine kurulur."
LangString FinishTitle ${LANG_ENGLISH} "${NAME} is installed"
LangString FinishTitle ${LANG_TURKISH} "${NAME} kuruldu"
LangString FinishText ${LANG_ENGLISH} "Start the app to try the dancer without a DAW. The first time, it shows a short guide."
LangString FinishText ${LANG_TURKISH} "Dansçıyı DAW olmadan denemek için uygulamayı başlatın. İlk açılışta kısa bir rehber gösterir."
LangString FinishStart ${LANG_ENGLISH} "Start ${NAME}"
LangString FinishStart ${LANG_TURKISH} "${NAME} uygulamasını başlat"
LangString FinishManual ${LANG_ENGLISH} "Open the manual"
LangString FinishManual ${LANG_TURKISH} "Kılavuzu aç (İngilizce)"

LangString NextTitle ${LANG_ENGLISH} "Next steps"
LangString NextTitle ${LANG_TURKISH} "Sonraki adımlar"
LangString NextSubtitle ${LANG_ENGLISH} "Finding ${NAME} in your DAW, and adding dancers."
LangString NextSubtitle ${LANG_TURKISH} "${NAME} eklentisini DAW'ınızda bulma ve dansçı ekleme."
LangString NextText ${LANG_ENGLISH} "1.  Start your DAW. Most DAWs find new plugins when they start. If yours does not list ${NAME}, rescan plugins in its plugin settings.$\r$\n$\r$\n2.  Add ${NAME} to a track that plays audio, after its instrument, or to the master bus. It dances to the song while it plays and to the beat it hears while it is stopped. Notes sent to it pick its moves.$\r$\n$\r$\n3.  Open the plugin's window. The first time, a short guide shows you around.$\r$\n$\r$\n4.  The stick figure dancer is built in. Put sprite sheets, VRM and MMD models and dance motions in the dancer folder: Settings > Open dancer folder in the plugin's window."
LangString NextText ${LANG_TURKISH} "1.  DAW'ınızı başlatın. Çoğu DAW yeni eklentileri açılışta bulur. ${NAME} listede yoksa eklenti ayarlarından eklentileri yeniden taratın.$\r$\n$\r$\n2.  ${NAME} eklentisini ses çalan bir kanala (track), enstrümandan sonraya ya da ana çıkışa (master) ekleyin. Şarkı çalarken şarkıya, çalma durduğunda duyduğu ritme göre dans eder. Gönderdiğiniz notalar hareketlerini seçer.$\r$\n$\r$\n3.  Eklentinin penceresini açın. İlk açılışta kısa bir rehber size programı tanıtır.$\r$\n$\r$\n4.  Çöp adam hazır gelir. Sprite sayfalarını, VRM ve MMD modellerini ve dans hareketlerini dansçı klasörüne koyun: eklentinin penceresinde Ayarlar > Dansçı klasörünü aç."

LangString Needs64Bit ${LANG_ENGLISH} "${NAME} needs 64-bit Windows."
LangString Needs64Bit ${LANG_TURKISH} "${NAME} için 64 bit Windows gerekir."

LangString AppName ${LANG_ENGLISH} "${NAME} app"
LangString AppName ${LANG_TURKISH} "${NAME} uygulaması"
LangString AppText ${LANG_ENGLISH} "The app: the dancer in a window of its own, without a DAW. The plugins use it to show the dancer on the desktop."
LangString AppText ${LANG_TURKISH} "Uygulama: DAW olmadan, kendi penceresinde dansçı. Eklentiler, dansçıyı masaüstünde göstermek için onu kullanır."
LangString Vst3Name ${LANG_ENGLISH} "VST3 plugin"
LangString Vst3Name ${LANG_TURKISH} "VST3 eklentisi"
LangString Vst3Text ${LANG_ENGLISH} "For DAWs that load VST3 plugins, in Common Files\VST3."
LangString Vst3Text ${LANG_TURKISH} "VST3 eklentilerini yükleyen DAW'lar için, Common Files\VST3 klasöründe."
LangString ClapName ${LANG_ENGLISH} "CLAP plugin"
LangString ClapName ${LANG_TURKISH} "CLAP eklentisi"
LangString ClapText ${LANG_ENGLISH} "For DAWs that load CLAP plugins, in Common Files\CLAP."
LangString ClapText ${LANG_TURKISH} "CLAP eklentilerini yükleyen DAW'lar için, Common Files\CLAP klasöründe."
LangString ShortcutName ${LANG_ENGLISH} "Desktop shortcut"
LangString ShortcutName ${LANG_TURKISH} "Masaüstü kısayolu"
LangString ShortcutText ${LANG_ENGLISH} "A shortcut to the app on the desktop."
LangString ShortcutText ${LANG_TURKISH} "Masaüstünde uygulamanın bir kısayolu."

LangString InUse ${LANG_ENGLISH} "${NAME} is still in use. Close your DAW and ${NAME}, then try again."
LangString InUse ${LANG_TURKISH} "${NAME} hâlâ kullanılıyor. DAW'ınızı ve ${NAME} uygulamasını kapatıp yeniden deneyin."

; The Start menu shortcuts, by language, so that the uninstaller finds them whatever it speaks.
!define ON_DESKTOP_ENGLISH "${NAME} on the desktop"
!define ON_DESKTOP_TURKISH "${NAME} masaüstünde"
!define UNINSTALL_ENGLISH "Uninstall ${NAME}"
!define UNINSTALL_TURKISH "${NAME} uygulamasını kaldır"
LangString OnDesktop ${LANG_ENGLISH} "${ON_DESKTOP_ENGLISH}"
LangString OnDesktop ${LANG_TURKISH} "${ON_DESKTOP_TURKISH}"
LangString Uninstall ${LANG_ENGLISH} "${UNINSTALL_ENGLISH}"
LangString Uninstall ${LANG_TURKISH} "${UNINSTALL_TURKISH}"

!macro DeleteShortcuts
  Delete "$SMPROGRAMS\${NAME}\${NAME}.lnk"
  Delete "$SMPROGRAMS\${NAME}\${ON_DESKTOP_ENGLISH}.lnk"
  Delete "$SMPROGRAMS\${NAME}\${ON_DESKTOP_TURKISH}.lnk"
  Delete "$SMPROGRAMS\${NAME}\${UNINSTALL_ENGLISH}.lnk"
  Delete "$SMPROGRAMS\${NAME}\${UNINSTALL_TURKISH}.lnk"
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "$(Needs64Bit)"
    Abort
  ${EndIf}
  SetRegView 64
  SetShellVarContext all
FunctionEnd

; What to do next: find the plugin in the DAW, and where dancers go.
Function NextStepsPage
  !insertmacro MUI_HEADER_TEXT "$(NextTitle)" "$(NextSubtitle)"
  nsDialogs::Create 1018
  Pop $0
  ${If} $0 == error
    Abort
  ${EndIf}
  ${NSD_CreateLabel} 0 0 100% 100% "$(NextText)"
  Pop $0
  nsDialogs::Show
FunctionEnd

; The installer runs as an administrator; Explorer starts the app and the manual as the user.
Function StartApp
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\${APP}"'
FunctionEnd

Function OpenManual
  Exec '"$WINDIR\explorer.exe" "${MANUAL}"'
FunctionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext all
FunctionEnd

; Waits until nothing uses a file. Windows would keep it otherwise, and the uninstaller would be
; gone without having removed it.
!macro WaitUntilFree FILE
  ${DoWhile} ${FileExists} "${FILE}"
    ClearErrors
    FileOpen $0 "${FILE}" a
    ${IfNot} ${Errors}
      FileClose $0
      ${ExitDo}
    ${EndIf}
    ${If} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(InUse)" /SD IDCANCEL IDCANCEL`
      SetErrorLevel 1
      Abort
    ${EndIf}
  ${Loop}
!macroend

Section "$(AppName)" SecApp
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "${SOURCE}\${APP}"
  File "${SOURCE}\README.md"
  File "${SOURCE}\LICENSE"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; An earlier version may have left some in another language.
  !insertmacro DeleteShortcuts
  CreateDirectory "$SMPROGRAMS\${NAME}"
  CreateShortcut "$SMPROGRAMS\${NAME}\${NAME}.lnk" "$INSTDIR\${APP}"
  CreateShortcut "$SMPROGRAMS\${NAME}\$(OnDesktop).lnk" "$INSTDIR\${APP}" "--desktop"
  CreateShortcut "$SMPROGRAMS\${NAME}\$(Uninstall).lnk" "$INSTDIR\Uninstall.exe"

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

Section "$(Vst3Name)" SecVst3
  SetOutPath "$COMMONFILES64\VST3\${NAME}.vst3\Contents\x86_64-win"
  File "${SOURCE}\${NAME}.vst3\Contents\x86_64-win\${NAME}.vst3"
  SetOutPath "$COMMONFILES64\VST3\${NAME}.vst3\Contents\Resources"
  File "${SOURCE}\${NAME}.vst3\Contents\Resources\${APP}"
SectionEnd

Section "$(ClapName)" SecClap
  SetOutPath "$COMMONFILES64\CLAP"
  File "${SOURCE}\${NAME}.clap"
SectionEnd

Section /o "$(ShortcutName)" SecShortcut
  CreateShortcut "$DESKTOP\${NAME}.lnk" "$INSTDIR\${APP}"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecApp} "$(AppText)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecVst3} "$(Vst3Text)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecClap} "$(ClapText)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecShortcut} "$(ShortcutText)"
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  !insertmacro WaitUntilFree "$COMMONFILES64\CLAP\${NAME}.clap"
  !insertmacro WaitUntilFree "$COMMONFILES64\VST3\${NAME}.vst3\Contents\x86_64-win\${NAME}.vst3"
  !insertmacro WaitUntilFree "$COMMONFILES64\VST3\${NAME}.vst3\Contents\Resources\${APP}"
  !insertmacro WaitUntilFree "$INSTDIR\${APP}"

  Delete "$COMMONFILES64\CLAP\${NAME}.clap"
  RMDir /r "$COMMONFILES64\VST3\${NAME}.vst3"

  Delete "$INSTDIR\${APP}"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  !insertmacro DeleteShortcuts
  RMDir "$SMPROGRAMS\${NAME}"
  Delete "$DESKTOP\${NAME}.lnk"

  DeleteRegKey HKLM "${UNINSTALL_KEY}"
SectionEnd
