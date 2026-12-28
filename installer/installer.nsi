; Z LAG Dock's installer: `makensis /DVERSION=x.y.z[-nightly.n] installer\installer.nsi` after
; `cargo build --release -p zlagdock-dock` (CI: .github/workflows/release.yml). One exe, ZLagDock.exe: the
; bar, and Settings with `--settings`.
;
; It installs where the Tauri-built installers did and writes what they wrote (the same uninstall
; key, install path key, uninstall.exe, shortcut and its AppUserModelId, the "start with Windows"
; value), so it updates any Z LAG Dock installed before, theirs included: their Settings exe
; (ZLagDock-settings.exe) and its WebView2 data are removed. Command line, as theirs (update.rs runs
; `/S /UPDATE /R /ARGS --updated`):
;   /S       silent             /P   passive (progress only)   /NS  no shortcuts
;   /UPDATE  an update: shortcuts and the autostart value stay as they are
;   /R       (silent or passive) start Z LAG Dock when done, with /ARGS "<its arguments>"
Unicode true
ManifestDPIAware true
ManifestDPIAwareness PerMonitorV2
SetCompressor /SOLID lzma

!ifndef VERSION
  !error "makensis /DVERSION=x.y.z installer\installer.nsi"
!endif
; The dock, as cargo builds it (renamed ZLagDock.exe when installed).
!ifndef DOCK
  !define DOCK "..\target\release\ZLagDock.exe"
!endif
!ifndef OUTFILE
  !define OUTFILE "..\target\release\bundle\nsis\ZLagDock_${VERSION}_x64-setup.exe"
!endif
; The Explorer proxy shim (apps/shim): cargo names its output zlagdock_shim.dll; installed as
; ZLagDockShim.dll beside the dock. Registered per-user (ShellServiceObjects) when the dock
; starts with Windows: Explorer loads it at shell start and it starts the dock (no logon wait).
!ifndef SHIM
  !define SHIM "..\target\release\zlagdock_shim.dll"
!endif
!define SHIMCLSID "{7C3A9E52-4D6B-4F1A-9E8D-2B5C6A7D8E9F}"
; Installed under its version: Explorer keeps the loaded DLL mapped and it can't be overwritten, so
; an update writes a new file and a restarted Explorer loads it (autostart.rs finds the newest).
!define SHIMFILE "ZLagDockShim-${VERSION}.dll"

!define PRODUCTNAME "Z LAG Dock"
!define MANUFACTURER "Z LAG Dock"
!define MAINBINARYNAME "ZLagDock"
; Windows' notifications come from this AppUserModelId (crates/core sources/notifications.rs):
; the Start menu shortcut carries it.
!define BUNDLEID "xyz.ZLagDock.app"
!define ICON "..\apps\dock\assets\icon.ico"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"
!define MANUKEY "Software\${MANUFACTURER}"
!define MANUPRODUCTKEY "${MANUKEY}\${PRODUCTNAME}"
!define RUNKEY "Software\Microsoft\Windows\CurrentVersion\Run"

!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
!include nsDialogs.nsh
!include WordFunc.nsh
!include x64.nsh
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"

Name "${PRODUCTNAME}"
BrandingText "${PRODUCTNAME} ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\${PRODUCTNAME}"
InstallDirRegKey HKCU "${MANUPRODUCTKEY}" ""
RequestExecutionLevel user

; Four numbers here: a nightly's build is the fourth.
!searchreplace NUMBERS "${VERSION}" "-nightly." "."
!if "${NUMBERS}" == "${VERSION}"
  VIProductVersion "${VERSION}.0"
!else
  VIProductVersion "${NUMBERS}"
!endif
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "FileDescription" "${PRODUCTNAME}"
VIAddVersionKey "CompanyName" "${MANUFACTURER}"
VIAddVersionKey "LegalCopyright" "MIT License"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

Var PassiveMode
Var UpdateMode
Var NoShortcutMode
; "Start with Windows" as it was before this installer ran (an old uninstaller run first deletes it;
; passive and silent installs have no finish page to ask).
Var ZLagDockRunSaved
Var ZLagDockAutostart
Var DeleteAppDataCheckbox
Var DeleteAppDataCheckboxState
; Start with Windows / the proxy shim are written, and Explorer was restarted to load the shim.
Var ShimOn
Var ShimRestarted

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_WELCOMEFINISHPAGE_BITMAP "sidebar.bmp"
!define MUI_ABORTWARNING

; ---- Installer pages ----
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
; The finish page: start Z LAG Dock, a desktop shortcut, and Z LAG Dock's own box: start with Windows.
!define MUI_FINISHPAGE_NOAUTOCLOSE
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION RunZLagDock
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(createDesktop)"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateDesktopShortcut
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!define MUI_PAGE_CUSTOMFUNCTION_SHOW ZLagDockFinishShow
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE ZLagDockFinishLeave
!insertmacro MUI_PAGE_FINISH

; ---- Uninstaller pages: confirm (with "delete the app data"), progress ----
!define MUI_PAGE_CUSTOMFUNCTION_PRE un.SkipIfPassive
!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.ConfirmShow
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE un.ConfirmLeave
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; Windows' language picks one (the installer and the uninstaller alike); any other: the first.
!insertmacro MUI_LANGUAGE "SpanishInternational"
!insertmacro MUI_LANGUAGE "English"

LangString createDesktop ${LANG_ENGLISH} "Create desktop shortcut"
LangString createDesktop ${LANG_SPANISHINTERNATIONAL} "Crear acceso directo en el escritorio"
LangString zlagdockAutostart ${LANG_ENGLISH} "Start Z LAG Dock with Windows"
LangString zlagdockAutostart ${LANG_SPANISHINTERNATIONAL} "Iniciar Z LAG Dock al arrancar Windows"
LangString deleteAppData ${LANG_ENGLISH} "Delete Z LAG Dock's settings too"
LangString deleteAppData ${LANG_SPANISHINTERNATIONAL} "Eliminar también los ajustes de Z LAG Dock"

; ---- Shell helpers (System plugin: results only in $0-$9) ----

; Registers the proxy shim with Explorer (per user): HKCU ShellServiceObjects (name + AutoStart),
; the delay-load list, and the COM class Explorer creates the object through.
!macro ShimRegister
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\${SHIMCLSID}\InprocServer32"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\${SHIMCLSID}" "" "Z LAG Dock"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\${SHIMCLSID}" "AutoStart" ""
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad" "ZLagDock" "${SHIMCLSID}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad" "${SHIMCLSID}" ""
  WriteRegStr HKCU "Software\Classes\CLSID\${SHIMCLSID}\InprocServer32" "" "$INSTDIR\${SHIMFILE}"
  WriteRegStr HKCU "Software\Classes\CLSID\${SHIMCLSID}\InprocServer32" "ThreadingModel" "Apartment"
!macroend

; Restart Explorer so it loads the (new) proxy shim and the dock runs inside it: no ZLagDock.exe
; process is left running. Windows restarts its shell by itself within a few seconds; wait for its
; desktop (Progman) or taskbar (Shell_TrayWnd) before doing anything. Starting explorer.exe while
; Windows is already bringing the shell back opens only a folder window and leaves the desktop
; empty. Start it ourselves once, and only when Windows did not bring it back (AutoRestartShell off).
; Then wake the dock: the shell's shim starts it, and --autostart wakes it if it is dormant.
!macro RestartExplorer
  nsExec::Exec 'taskkill /F /IM explorer.exe'
  Pop $0
  StrCpy $1 0
  StrCpy $2 0
  ${Do}
    Sleep 250
    FindWindow $0 "Shell_TrayWnd" ""
    FindWindow $3 "Progman" ""
    ${If} $0 <> 0
    ${OrIf} $3 <> 0
      ${Break}
    ${EndIf}
    IntOp $1 $1 + 1
    ${If} $1 >= 60
    ${AndIf} $2 = 0
      Exec '"$WINDIR\explorer.exe"'
      StrCpy $2 1
      StrCpy $1 0
    ${ElseIf} $1 >= 80
      ${Break}
    ${EndIf}
  ${Loop}
  ${If} ${FileExists} "$INSTDIR\ZLagDock.exe"
    Exec '"$INSTDIR\ZLagDock.exe" --autostart'
  ${EndIf}
  Sleep 500
!macroend

; Gives shortcut `lnk` Z LAG Dock's AppUserModelId: Windows shows Z LAG Dock's notifications under it.
!macro SetLnkAppUserModelId lnk
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      Push "${lnk}"
      ${IPersistFile::Load} $1 '(s, ${STGM_READWRITE})'
      ${IUnknown::QueryInterface} $0 '("${IID_IPropertyStore}",.r2)'
      ${If} $2 P<> 0
        System::Call 'Oleaut32::SysAllocString(w "${BUNDLEID}") p.r3'
        System::Call '*${SYSSTRUCT_PROPERTYKEY}(${PKEY_AppUserModel_ID})p.r4'
        System::Call '*${SYSSTRUCT_PROPVARIANT}(${VT_BSTR},,&i${NSIS_PTR_SIZE} $3)p.r5'
        ${IPropertyStore::SetValue} $2 '($4,$5)'
        System::Call 'Oleaut32::SysFreeString(p r3)'
        System::Free $4
        System::Free $5
        ${IPropertyStore::Commit} $2 ""
        ${IUnknown::Release} $2 ""
        Push "${lnk}"
        ${IPersistFile::Save} $1 '(s,1)'
      ${EndIf}
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
!macroend

; Unpins shortcut `lnk` from Start and the taskbar.
!macro UnpinShortcut lnk
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_StartMenuPin} ${IID_IStartMenuPinnedList} r0 ""
  ${If} $0 P<> 0
    System::Call 'SHELL32::SHCreateItemFromParsingName(ws, p0, g "${IID_IShellItem}", *p0r1)' "${lnk}"
    ${If} $1 P<> 0
      ${IStartMenuPinnedList::RemoveFromList} $0 '(r1)'
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
!macroend

; Closes ZLagDock.exe (the bar and Settings) like `taskkill` does (WM_CLOSE: the bar gives the shell
; back), waits up to 5 s, then forces it; then gives the taskbar back (harmless after a clean
; exit). The Tauri-era Settings (ZLagDock-settings.exe, which may be what started this update) goes
; too.
!macro ZLAGDOCK_CLOSE
  ; Suppress auto-restart while the dock is closed for install/update, so a kill mid-install
  ; does not bring an old/new dock back before the files are replaced.
  CreateDirectory "$APPDATA\ZLagDock"
  FileOpen $9 "$APPDATA\ZLagDock\no-restart-until" w
  FileClose $9
  nsExec::Exec 'taskkill /IM ZLagDock-settings.exe'
  Pop $0
  nsExec::Exec 'taskkill /IM ZLagDock.exe'
  Pop $0
  StrCpy $1 0
  ${Do}
    nsExec::Exec 'cmd /c tasklist /FI "IMAGENAME eq ZLagDock.exe" /NH | find /I "ZLagDock.exe"'
    Pop $0
    ${If} $0 <> 0
      ${Break}
    ${EndIf}
    ${If} $1 >= 25
      nsExec::Exec 'taskkill /F /IM ZLagDock.exe'
      Pop $0
      Sleep 500
      ${Break}
    ${EndIf}
    Sleep 200
    IntOp $1 $1 + 1
  ${Loop}
  nsExec::Exec 'taskkill /F /IM ZLagDock-settings.exe'
  Pop $0
  ; The dock hosted inside Explorer has no ZLagDock.exe of its own: close it through its notify
  ; window so it gives the shell back before the files are replaced.
  FindWindow $0 "Z LAG Dock-notify" ""
  ${If} $0 <> 0
    SendMessage $0 16 0 0
    StrCpy $1 0
    ${Do}
      Sleep 100
      FindWindow $0 "Z LAG Dock-notify" ""
      ${If} $0 = 0
        ${Break}
      ${EndIf}
      IntOp $1 $1 + 1
      ${If} $1 >= 20
        ${Break}
      ${EndIf}
    ${Loop}
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\ZLagDock.exe"
    ExecWait '"$INSTDIR\ZLagDock.exe" --restore-taskbar'
  ${EndIf}
!macroend

Function .onInit
  StrCpy $ShimOn 0
  StrCpy $ShimRestarted 0
  ReadRegStr $ZLagDockRunSaved HKCU "${RUNKEY}" "${PRODUCTNAME}"
  ${GetOptions} $CMDLINE "/P" $PassiveMode
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}
  ${GetOptions} $CMDLINE "/NS" $NoShortcutMode
  ${IfNot} ${Errors}
    StrCpy $NoShortcutMode 1
  ${EndIf}
  ${GetOptions} $CMDLINE "/UPDATE" $UpdateMode
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
  SetShellVarContext current
  ${If} ${RunningX64}
    SetRegView 64
  ${EndIf}
FunctionEnd

Section Install
  SetOutPath $INSTDIR
  !insertmacro ZLAGDOCK_CLOSE

  File "/oname=${MAINBINARYNAME}.exe" "${DOCK}"
  File "/oname=${SHIMFILE}" "${SHIM}"

  ; What the Tauri-built Z LAG Dock left: its Settings exe and that exe's WebView2 data (settings.json
  ; and the rest live in %APPDATA%\Z LAG Dock and stay).
  Delete "$INSTDIR\ZLagDock-settings.exe"
  RMDir /r "$LOCALAPPDATA\${BUNDLEID}"

  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "${MANUPRODUCTKEY}" "" $INSTDIR

  ; Add or remove programs.
  WriteRegStr HKCU "${UNINSTKEY}" "MainBinaryName" "${MAINBINARYNAME}.exe"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\""
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" "$\"$INSTDIR$\""
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegStr HKCU "${UNINSTKEY}" "URLInfoAbout" "https://github.com/MrPcGamerYT/ZLagDock"
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" "$0"

  ; The Start menu shortcut: kept up to date when there's one (the Tauri-era one opened its
  ; Settings exe: now ZLagDock.exe, which starts the bar or, running, opens Settings), made on a
  ; fresh install.
  ${If} ${FileExists} "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    Call CreateStartShortcut
  ${ElseIf} $UpdateMode <> 1
  ${AndIf} $NoShortcutMode <> 1
    Call CreateStartShortcut
  ${EndIf}
  ; A desktop one the user has: retargeted the same way. Passive and silent installs (no finish
  ; page) make it on a fresh install.
  ${If} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
    Call CreateDesktopShortcut
  ${ElseIf} $UpdateMode <> 1
  ${AndIf} $NoShortcutMode <> 1
    ${If} $PassiveMode = 1
    ${OrIf} ${Silent}
      Call CreateDesktopShortcut
    ${EndIf}
  ${EndIf}

  ; After a forced close (or an old uninstaller) the taskbar may be hidden: give it back. Then
  ; "start with Windows" as it was; the finish page's box still decides in an interactive install.
  ExecWait '"$INSTDIR\ZLagDock.exe" --restore-taskbar'
  ${If} $ZLagDockRunSaved != ""
    WriteRegStr HKCU "${RUNKEY}" "${PRODUCTNAME}" '"$INSTDIR\ZLagDock.exe" --autostart'
    !insertmacro ShimRegister
    StrCpy $ShimOn 1
  ${ElseIf} $UpdateMode <> 1
    ; A fresh silent or passive install has no finish page: start with Windows (the finish page's
    ; default) and the proxy shim are written here. An interactive install's finish page decides.
    ${If} $PassiveMode = 1
    ${OrIf} ${Silent}
      WriteRegStr HKCU "${RUNKEY}" "${PRODUCTNAME}" '"$INSTDIR\ZLagDock.exe" --autostart'
      !insertmacro ShimRegister
      StrCpy $ShimOn 1
    ${EndIf}
  ${EndIf}

  ; Silent, passive and update installs have no finish page to do it: restart Explorer now so it
  ; loads the new proxy shim (the dock then runs inside Explorer, with no process of its own).
  ${If} $ShimOn = 1
  ${AndIf} $ShimRestarted <> 1
    ${If} $UpdateMode = 1
    ${OrIf} $PassiveMode = 1
    ${OrIf} ${Silent}
      !insertmacro RestartExplorer
      StrCpy $ShimRestarted 1
    ${EndIf}
  ${EndIf}

  ${If} $PassiveMode = 1
    SetAutoClose true
  ${EndIf}
SectionEnd

Function .onInstSuccess
  ; /R: start Z LAG Dock (silent and passive; the interactive finish page has its own box).
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    ${GetOptions} $CMDLINE "/R" $R0
    ${IfNot} ${Errors}
      ${GetOptions} $CMDLINE "/ARGS" $R0
      Exec '"$INSTDIR\${MAINBINARYNAME}.exe" $R0'
    ${EndIf}
  ${EndIf}
FunctionEnd

Function RunZLagDock
  ; With the proxy shim: --autostart wakes the dock hosted in Explorer (or gives its shim time to
  ; start it) and never opens Settings or becomes a second dock when it is already running.
  ${If} $ShimOn = 1
    Exec '"$INSTDIR\${MAINBINARYNAME}.exe" --autostart'
  ${Else}
    Exec '"$INSTDIR\${MAINBINARYNAME}.exe"'
  ${EndIf}
FunctionEnd

Function CreateStartShortcut
  CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
FunctionEnd

Function CreateDesktopShortcut
  CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  !insertmacro SetLnkAppUserModelId "$DESKTOP\${PRODUCTNAME}.lnk"
FunctionEnd

; Under MUI's two boxes (run at 90u, desktop shortcut at 110u), the same look. The value is the
; one Settings › General writes (crates/core/src/shell/autostart.rs): "<exe>" --autostart.
Function ZLagDockFinishShow
  ${NSD_CreateCheckbox} 120u 130u 195u 10u "$(zlagdockAutostart)"
  Pop $ZLagDockAutostart
  SetCtlColors $ZLagDockAutostart "${MUI_TEXTCOLOR}" "${MUI_BGCOLOR}"
  ${NSD_Check} $ZLagDockAutostart
FunctionEnd
Function ZLagDockFinishLeave
  ${NSD_GetState} $ZLagDockAutostart $0
  ${If} $0 = ${BST_CHECKED}
    WriteRegStr HKCU "${RUNKEY}" "${PRODUCTNAME}" '"$INSTDIR\ZLagDock.exe" --autostart'
    !insertmacro ShimRegister
    StrCpy $ShimOn 1
    ; Explorer has to (re)load the shim once: the dock then runs inside Explorer itself.
    ${If} $ShimRestarted <> 1
      !insertmacro RestartExplorer
      StrCpy $ShimRestarted 1
    ${EndIf}
  ${Else}
    StrCpy $ShimOn 0
    DeleteRegValue HKCU "${RUNKEY}" "${PRODUCTNAME}"
    DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\${SHIMCLSID}"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad" "ZLagDock"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad" "${SHIMCLSID}"
    DeleteRegKey HKCU "Software\Classes\CLSID\${SHIMCLSID}"
  ${EndIf}
FunctionEnd

Function SkipIfPassive
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
FunctionEnd

; ---- Uninstaller ----

Function un.onInit
  SetShellVarContext current
  ${If} ${RunningX64}
    SetRegView 64
  ${EndIf}
  ${GetOptions} $CMDLINE "/P" $PassiveMode
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}
  ${GetOptions} $CMDLINE "/UPDATE" $UpdateMode
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
FunctionEnd

Function un.SkipIfPassive
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
FunctionEnd

; A "delete the app data" box on the confirm page.
Function un.ConfirmShow
  FindWindow $1 "#32770" "" $HWNDPARENT
  System::Call "user32::GetDpiForWindow(p r1) i .r2"
  ${If} $2 = 0
    StrCpy $2 96
  ${EndIf}
  IntOp $5 100 * $2
  IntOp $6 400 * $2
  IntOp $7 25 * $2
  IntOp $5 $5 / 96
  IntOp $6 $6 / 96
  IntOp $7 $7 / 96
  System::Call 'user32::CreateWindowEx(i ${__NSD_CheckBox_EXSTYLE}, w "${__NSD_CheckBox_CLASS}", w "$(deleteAppData)", i ${__NSD_CheckBox_STYLE}, i 0, i r5, i r6, i r7, p r1, i0, i0, i0) i .s'
  Pop $DeleteAppDataCheckbox
  SendMessage $HWNDPARENT ${WM_GETFONT} 0 0 $1
  SendMessage $DeleteAppDataCheckbox ${WM_SETFONT} $1 1
FunctionEnd
Function un.ConfirmLeave
  SendMessage $DeleteAppDataCheckbox ${BM_GETCHECK} 0 0 $DeleteAppDataCheckboxState
FunctionEnd

Section Uninstall
  !insertmacro ZLAGDOCK_CLOSE
  ; Z LAG Dock is leaving for good: Explorer's taskbar gets the apps' badges and progress back.
  ExecWait '"$INSTDIR\ZLagDock.exe" --restore-taskband'

  Delete "$INSTDIR\ZLagDock.exe"
  Delete "$INSTDIR\ZLagDockShim*.dll"
  Delete "$INSTDIR\ZLagDock-settings.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  ${If} $UpdateMode <> 1
    !insertmacro UnpinShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    Delete "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    !insertmacro UnpinShortcut "$DESKTOP\${PRODUCTNAME}.lnk"
    Delete "$DESKTOP\${PRODUCTNAME}.lnk"
    ; Started with Windows: the Run value, the proxy shim and the "at log on" task (crates/core/src/shell/autostart.rs).
    DeleteRegValue HKCU "${RUNKEY}" "${PRODUCTNAME}"
    DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\${SHIMCLSID}"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad" "ZLagDock"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad" "${SHIMCLSID}"
    DeleteRegKey HKCU "Software\Classes\CLSID\${SHIMCLSID}"
    ReadEnvStr $0 USERNAME
    nsExec::Exec 'schtasks /delete /tn "Z LAG Dock ($0)" /f'
    Pop $0
    ; The `Z LAG Dock:` links its notifications open (apps/dock/src/intro.rs).
    DeleteRegKey HKCU "Software\Classes\ZLagDock"
  ${EndIf}

  DeleteRegKey HKCU "${UNINSTKEY}"

  ; A shim DLL still there is mapped into Explorer: restart it so it lets go, then delete.
  ${If} ${FileExists} "$INSTDIR\ZLagDockShim*.dll"
    !insertmacro RestartExplorer
    Sleep 500
    Delete "$INSTDIR\ZLagDockShim*.dll"
  ${EndIf}
  RMDir "$INSTDIR"

  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    DeleteRegKey HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"
    RMDir /r "$APPDATA\ZLagDock"
    RMDir /r "$APPDATA\${BUNDLEID}"
    RMDir /r "$LOCALAPPDATA\${BUNDLEID}"
  ${EndIf}

  ${If} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    SetAutoClose true
  ${EndIf}
SectionEnd
