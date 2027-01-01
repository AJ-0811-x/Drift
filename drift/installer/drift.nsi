; The installer of Drift, for this Windows account only and without administrator rights. Build it with build.ps1.
; With /DTEST it builds a twin called "Drift Test". That one has other names, folders and keys, and its program uses a test profile.
; So installing, updating and removing can be tried for real, and the real app stays as it is.
Unicode true
!ifndef EXE
  !error "build.ps1 says which program goes in"
!endif
!getdllversion "${EXE}" V_
!define VERSION "${V_1}.${V_2}.${V_3}"
!ifdef TEST
  !define NAME "Drift Test"
  !define DATA "${TEST}" ; the test profile
  !define RUN "Software\Drift test\Run"
!else
  !define NAME "Drift"
  !define DATA "$LOCALAPPDATA\app.drift.wallpaper"
  !define RUN "Software\Microsoft\Windows\CurrentVersion\Run"
!endif
!define LIST "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"
!define APP "drift-wallpaper.exe"
!define OLD "drift.exe" ; before 1.0.0. NVIDIA's driver takes that name for a game, and writes "Press Alt+Z" on the desktop
!define BAR "drift-taskbar.exe" ; came with Drift before 1.0.0. Now Drift Taskbar is an app with an installer of its own.

Name "${NAME}"
OutFile "${OUT}\${NAME}_${VERSION}_x64-setup.exe"
InstallDir "$LOCALAPPDATA\${NAME}"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
SetFont "Segoe UI" 9
ShowInstDetails nevershow
ShowUninstDetails nevershow
AutoCloseWindow true
BrandingText " "
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "FileDescription" "${NAME}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" ""

!include LogicLib.nsh
!include FileFunc.nsh
!include x64.nsh
!include WinVer.nsh
!define MUI_ICON "..\icons\icon.ico"
!define MUI_UNICON "..\icons\icon.ico"
!include MUI2.nsh

Var Update  ; 1 when it is installed already
Var Box1
Var Box2
Var Library ; 1 when the person wants the library deleted too
Var Keys    ; the same for the keys

Page custom Hello
!insertmacro MUI_PAGE_INSTFILES
UninstPage custom un.Ask un.Asked
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; $0 becomes 0 when a program uses this file.
!macro Busy file
  ${If} ${FileExists} "$INSTDIR\${file}"
    ClearErrors
    FileOpen $2 "$INSTDIR\${file}" a
    ${If} ${Errors}
      StrCpy $0 0
    ${Else}
      FileClose $2
    ${EndIf}
  ${EndIf}
!macroend

; What the person reads while it works. Without this it is the path of each file.
!macro Say text
  SetDetailsPrint textonly
  DetailPrint "${text}"
  SetDetailsPrint none
  SetDetailsPrint none ; twice: InitPluginsDir and every plugin go back to the setting before the last one
!macroend

; Runs a program for at most a minute. $7 is "0" when it worked.
!macro Do line
  nsExec::Exec /TIMEOUT=60000 '${line}'
  Pop $7
!macroend

!macro Start un
  Function ${un}Prepare
    SetShellVarContext current
    !ifdef TEST
      System::Call 'kernel32::SetEnvironmentVariable(t "DRIFT_DATA", t "${DATA}")'
    !endif
    ; Two at a time would take each other's files away.
    System::Call 'kernel32::CreateMutex(p 0, i 0, t "Local\${NAME} setup") p .r0 ?e'
    Pop $1
    ${If} $1 = 183
      MessageBox MB_OK|MB_ICONEXCLAMATION "${NAME} is being installed or removed already. Wait until that is done." /SD IDOK
      SetErrorLevel 2
      Quit
    ${EndIf}
  FunctionEnd

  ; Waits until no program uses the files any more. $0 is 1 when they are free.
  Function ${un}Free
    ${For} $1 1 50
      StrCpy $0 1
      !insertmacro Busy "${APP}"
      !insertmacro Busy "${OLD}"
      !insertmacro Busy "${BAR}"
      ${If} $0 = 1
        ${ExitFor}
      ${EndIf}
      Sleep 200
    ${Next}
  FunctionEnd
!macroend
!insertmacro Start ""
!insertmacro Start "un."

Function .onInit
  Call Prepare
  ; Version 1809 is build 17763. An ARM processor runs programs for x64 only since Windows 11, build 22000.
  StrCpy $0 17763
  ${If} ${IsNativeARM64}
    StrCpy $0 22000
  ${EndIf}
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastBuild} $0
    MessageBox MB_OK|MB_ICONEXCLAMATION "${NAME} can't run on this version of Windows, so nothing was installed.$\r$\n$\r$\nIt needs Windows 11, or a 64-bit Windows 10 from version 1809 on. With an ARM processor it needs Windows 11.$\r$\n$\r$\nIf Windows Update offers a newer version, install it. Then start this once more." /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}
  ; Windows N comes without the parts that play videos. This setup has 32 bits, so it has to ask for the real System32.
  ${DisableX64FSRedirection}
  StrCpy $0 0
  ${If} ${FileExists} "$SYSDIR\mfplat.dll"
    StrCpy $0 1
  ${EndIf}
  ${EnableX64FSRedirection}
  ${If} $0 = 0
    MessageBox MB_OK|MB_ICONEXCLAMATION "This Windows came without the parts that play videos, and ${NAME} needs them. Nothing was installed.$\r$\n$\r$\nOpen Settings, search for $\"optional features$\" and add the Media Feature Pack. Restart the computer. Then start this once more." /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}
  ; Where it is already. Drift before 1.0.0 wrote its folder in quotes.
  ReadRegStr $0 HKCU "${LIST}" "InstallLocation"
  StrCpy $1 $0 1
  ${If} $1 == '"'
    StrCpy $0 $0 -1 1
  ${EndIf}
  ${If} $0 != ""
    ${If} ${FileExists} "$0\${APP}"
    ${OrIf} ${FileExists} "$0\${OLD}"
      StrCpy $INSTDIR $0
    ${EndIf}
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\${APP}"
  ${OrIf} ${FileExists} "$INSTDIR\${OLD}"
    StrCpy $Update 1
  ${EndIf}
FunctionEnd

Function Hello
  !insertmacro MUI_HEADER_TEXT "${NAME} ${VERSION}" "Live and still wallpapers in 4K"
  nsDialogs::Create 1018
  Pop $0
  ${If} $Update = 1
    ${NSD_CreateLabel} 0 0 100% 60u "${NAME} is installed already. It closes for a moment, gets version ${VERSION}, and starts again.$\r$\n$\r$\nYour wallpapers, your keys and your settings stay."
  ${Else}
    ${NSD_CreateLabel} 0 0 100% 60u "It installs for your Windows account only and needs no administrator rights.$\r$\n$\r$\nYour normal wallpaper is not changed. It is back whenever you quit ${NAME}."
  ${EndIf}
  Pop $0
  nsDialogs::Show
FunctionEnd

; $0 becomes the program that this shortcut opens.
!macro Target link
  StrCpy $0 ""
  System::Call 'ole32::CoCreateInstance(g "{00021401-0000-0000-C000-000000000046}", p 0, i 1, g "{000214F9-0000-0000-C000-000000000046}", *p .r1) i .r2'
  ${If} $2 = 0
    System::Call '$1->0(g "{0000010b-0000-0000-C000-000000000046}", *p .r3) i .r2'
    ${If} $2 = 0
      System::Call '$3->5(w "${link}", i 0) i .r2'
      ${If} $2 = 0
        System::Call '$1->3(w .r0, i ${NSIS_MAX_STRLEN}, p 0, i 4) i .r2'
      ${EndIf}
      System::Call '$3->2()'
    ${EndIf}
    System::Call '$1->2()'
  ${EndIf}
!macroend

; A shortcut that opened the program under its old name opens it under the new one.
!macro Follow link
  ${If} ${FileExists} "${link}"
    !insertmacro Target "${link}"
    ${If} $0 == "$INSTDIR\${OLD}"
      CreateShortcut "${link}" "$INSTDIR\${APP}"
    ${EndIf}
  ${EndIf}
!macroend

Section
  !insertmacro Say "Closing ${NAME} if it is open"
  ; The new program ends the old one the normal way, whatever version that is. It answers when that one is really gone.
  InitPluginsDir
  File "/oname=$PLUGINSDIR\${APP}" "${EXE}"
  !insertmacro Do '"$PLUGINSDIR\${APP}" quit'
  StrCpy $6 $7
  ; Windows did not let it start, or ended it before its first line. So nothing was closed yet.
  ${If} $6 == "error"
  ${OrIf} $6 U>= 0xC0000000
    StrCpy $0 "Windows did not let it start."
    ${If} $6 != "error"
      IntFmt $0 "Windows gives the code 0x%08X." $6
    ${EndIf}
    MessageBox MB_OK|MB_ICONEXCLAMATION "${NAME} can't run on this computer, so nothing was changed. $0$\r$\n$\r$\nInstall what Windows Update offers and restart the computer. If a virus scanner or a rule of your company blocks ${NAME}, allow it there. Then start this once more." /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}

  ; The taskbar app that came with older ones. It ends with --quit, because --undo would also delete the look and the startup entry that the
  ; person has chosen. When the new one is there already and this one does not run, it is left alone: --quit would end the new one.
  ${If} ${FileExists} "$INSTDIR\${BAR}"
    StrCpy $0 1
    !insertmacro Busy "${BAR}"
    ${If} $0 = 0
    ${OrIfNot} ${FileExists} "$LOCALAPPDATA\Drift Taskbar\${BAR}"
      !insertmacro Do '"$INSTDIR\${BAR}" --quit'
    ${EndIf}
  ${EndIf}
  Call Free
  ${If} $6 != "0"
  ${OrIf} $0 = 0
    ${If} ${FileExists} "$INSTDIR\${APP}"
      Exec '"$INSTDIR\${APP}" --hidden' ; the one from before goes on
    ${ElseIf} ${FileExists} "$INSTDIR\${OLD}"
      Exec '"$INSTDIR\${OLD}" --hidden'
    ${EndIf}
    MessageBox MB_OK|MB_ICONEXCLAMATION "${NAME} does not close, so nothing was changed.$\r$\n$\r$\nRestart the computer. Then start this once more." /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}

  !insertmacro Say "Installing version ${VERSION}"
  SetOutPath "$INSTDIR"
  File "/oname=${APP}" "${EXE}"
  File "/oname=Recovery steps.txt" "recovery.txt"
  !ifdef TEST
    FileOpen $0 "$INSTDIR\test profile.txt" w
    FileWrite $0 "${DATA}"
    FileClose $0
  !endif
  WriteUninstaller "$INSTDIR\uninstall.exe"
  Delete "$INSTDIR\${BAR}"
  Delete "$INSTDIR\${OLD}"

  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\${APP}"
  Delete "$SMPROGRAMS\${NAME} Taskbar.lnk" ; its program has just gone
  ; Whatever opened the program under its old name goes on: the shortcut on the desktop (before 1.0.0), the one in the taskbar, the start with Windows.
  !insertmacro Follow "$DESKTOP\${NAME}.lnk"
  !insertmacro Follow "$QUICKLAUNCH\User Pinned\TaskBar\${NAME}.lnk"
  ReadRegStr $0 HKCU "${RUN}" "Drift"
  ${If} $0 == '"$INSTDIR\${OLD}" --hidden'
    WriteRegStr HKCU "${RUN}" "Drift" '"$INSTDIR\${APP}" --hidden'
  ${EndIf}

  WriteRegStr HKCU "${LIST}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${LIST}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${LIST}" "DisplayIcon" "$INSTDIR\${APP}"
  WriteRegStr HKCU "${LIST}" "Publisher" "Drift"
  WriteRegStr HKCU "${LIST}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${LIST}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${LIST}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${LIST}" "NoModify" 1
  WriteRegDWORD HKCU "${LIST}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${LIST}" "EstimatedSize" $0
  !insertmacro Say "Starting ${NAME}"

  SetOutPath "$TEMP" ; or the program would hold its own folder
  ${If} ${Silent}
    Exec '"$INSTDIR\${APP}" --hidden'
  ${Else}
    Exec '"$INSTDIR\${APP}"'
  ${EndIf}
SectionEnd

Function un.onInit
  Call un.Prepare
FunctionEnd

Function un.Ask
  !insertmacro MUI_HEADER_TEXT "Remove ${NAME}" "Your normal wallpaper comes back"
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateLabel} 0 0 100% 40u "${NAME} closes and undoes everything it changed in Windows. Then its program is removed.$\r$\n$\r$\nYour wallpapers and your keys stay, in case you install it again."
  Pop $0
  ${NSD_CreateCheckbox} 0 46u 100% 12u "Also delete my wallpapers and my library"
  Pop $Box1
  !insertmacro Do '"$INSTDIR\${APP}" --count-keys'
  ${If} $7 > 0
    ${NSD_CreateCheckbox} 0 62u 100% 12u "Also delete my saved keys and the Google sign-in"
    Pop $Box2
  ${EndIf}
  nsDialogs::Show
FunctionEnd

Function un.Asked
  ${NSD_GetState} $Box1 $Library
  ${If} $Box2 != ""
    ${NSD_GetState} $Box2 $Keys
  ${EndIf}
FunctionEnd

Section "Uninstall"
  !insertmacro Say "Closing ${NAME} and undoing its changes in Windows"
  ; First Windows, then the files.
  !insertmacro Do '"$INSTDIR\${APP}" --undo'
  StrCpy $6 $7
  Call un.Free
  ${If} $0 = 0
    MessageBox MB_OK|MB_ICONEXCLAMATION "${NAME} does not close, so nothing was removed.$\r$\n$\r$\nRestart the computer. Then try to remove it once more." /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}
  ${If} $6 != "0"
    ; The program is damaged. The one thing that it changes in Windows is this entry.
    ReadRegStr $0 HKCU "${RUN}" "Drift"
    ${If} $0 == '"$INSTDIR\${APP}" --hidden'
      DeleteRegValue HKCU "${RUN}" "Drift"
    ${EndIf}
  ${EndIf}
  ; It is only still there when Windows did not take it.
  ${If} ${FileExists} "${DATA}\lock\before.*"
    MessageBox MB_OK|MB_ICONEXCLAMATION "Your old lock screen picture could not be put back. Choose one in Windows Settings. A copy of the old one is in this folder:$\r$\n$\r$\n${DATA}\lock" /SD IDOK
  ${EndIf}
  ${If} $Library = 1
    !insertmacro Do '"$INSTDIR\${APP}" --delete-library'
    ${If} $7 != "0"
      MessageBox MB_OK|MB_ICONEXCLAMATION "Some wallpapers could not be deleted. You can delete them yourself. They are in this folder:$\r$\n$\r$\n${DATA}" /SD IDOK
    ${EndIf}
  ${EndIf}
  ${If} $Keys = 1
    !insertmacro Do '"$INSTDIR\${APP}" --forget-keys'
    ${If} $7 != "0"
      MessageBox MB_OK|MB_ICONEXCLAMATION "The keys could not be deleted. In the Control Panel open Credential Manager, then Windows Credentials, and remove the entries with Drift in their name." /SD IDOK
    ${EndIf}
  ${EndIf}

  !insertmacro Say "Removing the program"
  Delete "$INSTDIR\${APP}"
  Delete "$INSTDIR\Recovery steps.txt"
  Delete "$INSTDIR\test profile.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}.lnk"
  ; Drift before 1.0.0 also made one on the desktop. Another app can have the same name.
  ${If} ${FileExists} "$DESKTOP\${NAME}.lnk"
    !insertmacro Target "$DESKTOP\${NAME}.lnk"
    ${If} $0 == "$INSTDIR\${APP}"
      Delete "$DESKTOP\${NAME}.lnk"
    ${EndIf}
  ${EndIf}
  DeleteRegKey HKCU "${LIST}"
  !ifndef TEST
    DeleteRegKey HKCU "Software\drift\Drift" ; from before 1.0.0
    DeleteRegKey /ifempty HKCU "Software\drift"
  !endif
SectionEnd
