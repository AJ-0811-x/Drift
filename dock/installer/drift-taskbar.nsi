; The installer of Drift Taskbar, for this Windows account only and without administrator rights. Build it with build.ps1.
; With /DTEST it builds a twin called "Drift Taskbar Test". That one has other names, folders and keys, and its program uses a test profile.
; So installing, updating and removing can be tried for real, and the real app stays as it is.
Unicode true
!ifndef EXE
  !error "build.ps1 says which program goes in"
!endif
!getdllversion "${EXE}" V_
!define VERSION "${V_1}.${V_2}.${V_3}"
!define PROGRAM "drift-taskbar.exe"
!define GUARD "drift-taskbar-guard.exe" ; the same program again, see guard() in main.rs
!ifdef TEST
  !define NAME "Drift Taskbar Test"
  !define DATA "${TEST}" ; the test profile
  !define RUN "Software\Drift test\Run"
  !define CLASS "Drift Taskbar test"
  !define DESK "${TEST}" ; the real desktop belongs to the person
!else
  !define NAME "Drift Taskbar"
  !define DATA "$LOCALAPPDATA\app.drift.wallpaper" ; the one that Drift has too, so that nobody loses anything
  !define RUN "Software\Microsoft\Windows\CurrentVersion\Run"
  !define CLASS "Drift Taskbar"
  !define DESK "$DESKTOP"
!endif
!define LIST "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"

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
!include WinVer.nsh
!include x64.nsh
!include FileFunc.nsh
!define MUI_ICON "..\taskbar.ico"
!define MUI_UNICON "..\taskbar.ico"
!include MUI2.nsh

Var Update ; 1 when it is installed already
Var Ran    ; 1 when it runs now
Var Box
Var Forget ; 1 when the person wants the choices deleted too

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

  ; Waits until no program uses the files any more. The watchdog can be there a moment longer than the app. $0 is 1 when they are free.
  Function ${un}Free
    ${For} $1 1 100
      StrCpy $0 1
      !insertmacro Busy "${PROGRAM}"
      !insertmacro Busy "${GUARD}"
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
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastBuild} 17763
    MessageBox MB_OK|MB_ICONEXCLAMATION "This version of Windows can't run ${NAME}. It needs 64-bit Windows 10, version 1809 or newer.$\r$\n$\r$\nUpdate Windows, then start this again." /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}
  Call Prepare
  ${If} ${FileExists} "$INSTDIR\${PROGRAM}"
    StrCpy $Update 1
  ${EndIf}
FunctionEnd

Function Hello
  !insertmacro MUI_HEADER_TEXT "${NAME} ${VERSION}" "A dock and other looks for the Windows taskbar"
  nsDialogs::Create 1018
  Pop $0
  ${If} $Update = 1
    ${NSD_CreateLabel} 0 0 100% 60u "${NAME} is installed already. It closes for a moment, gets version ${VERSION}, and starts again.$\r$\n$\r$\nYour look, your pinned apps and your other choices stay."
  ${Else}
    ${NSD_CreateLabel} 0 0 100% 60u "It installs for your Windows account only and needs no administrator rights.$\r$\n$\r$\nYour taskbar stays as it is until you choose a look."
  ${EndIf}
  Pop $0
  nsDialogs::Show
FunctionEnd

Section
  FindWindow $0 "${CLASS}"
  ${If} $0 <> 0
    StrCpy $Ran 1
  ${EndIf}
  ; The new program ends the old one the normal way, also the one that came with Drift. Then the Windows taskbar is normal while the files change.
  InitPluginsDir
  File "/oname=$PLUGINSDIR\${PROGRAM}" "${EXE}"
  ClearErrors
  ExecWait '"$PLUGINSDIR\${PROGRAM}" --quit' $7
  ${If} ${Errors}
    StrCpy $7 "error" ; Windows did not start it
  ${EndIf}
  StrCpy $1 ""
  ${If} $7 U>= 0xC0000000 ; Windows ended it, for example before its first line, because a part of Windows is missing
    IntFmt $1 "$\r$\n$\r$\nError code: 0x%08X" $7
    StrCpy $7 "error"
  ${EndIf}
  ${If} $7 == "error"
    MessageBox MB_OK|MB_ICONEXCLAMATION "${NAME} can't run on this computer, so nothing was changed.$\r$\n$\r$\nInstall all Windows updates, and check that your virus scanner didn't block it. Then start this again.$1" /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}
  Call Free
  ${If} $7 <> 0
  ${OrIf} $0 = 0
    MessageBox MB_OK|MB_ICONEXCLAMATION "${NAME} does not close, so nothing was changed.$\r$\n$\r$\nSign out of Windows and in again. Then start this once more." /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}

  SetOutPath "$INSTDIR"
  File "/oname=${PROGRAM}" "${EXE}"
  File "/oname=${GUARD}" "${EXE}"
  File "/oname=Recovery steps.txt" "recovery.txt"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; In a folder of its own, because removing an older Drift deletes the one it made. Two entries with one name would be one too many.
  CreateDirectory "$SMPROGRAMS\${NAME}"
  !ifdef TEST
    CreateShortcut "$SMPROGRAMS\${NAME}\${NAME}.lnk" "$SYSDIR\cmd.exe" '/c "set DRIFT_DATA=${DATA}&& start $\"$\" $\"$INSTDIR\${PROGRAM}$\""' "$INSTDIR\${PROGRAM}" 0 SW_SHOWMINIMIZED
  !else
    CreateShortcut "$SMPROGRAMS\${NAME}\${NAME}.lnk" "$INSTDIR\${PROGRAM}"
    Delete "$SMPROGRAMS\${NAME}.lnk"
  !endif

  ; Starting with the computer: when there is an entry it opens this program from now on, also when it is switched off in Task Manager.
  ReadRegStr $0 HKCU "${RUN}" "Drift Taskbar"
  ${If} $0 != ""
    WriteRegStr HKCU "${RUN}" "Drift Taskbar" '"$INSTDIR\${PROGRAM}" --hidden'
  ${EndIf}

  WriteRegStr HKCU "${LIST}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${LIST}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${LIST}" "DisplayIcon" "$INSTDIR\${PROGRAM}"
  WriteRegStr HKCU "${LIST}" "Publisher" "Drift"
  WriteRegStr HKCU "${LIST}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${LIST}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${LIST}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${LIST}" "NoModify" 1
  WriteRegDWORD HKCU "${LIST}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${LIST}" "EstimatedSize" $0

  ; The first time it shows its window. After an update it is there again as it was, and one that the person had closed stays closed.
  ${If} $Update <> 1
  ${AndIfNot} ${Silent}
    Exec '"$INSTDIR\${PROGRAM}"'
  ${ElseIf} $Update <> 1
  ${OrIf} $Ran = 1
  ${OrIfNot} ${Silent}
    Exec '"$INSTDIR\${PROGRAM}" --hidden'
  ${EndIf}
SectionEnd

Function un.onInit
  Call un.Prepare
FunctionEnd

Function un.Ask
  !insertmacro MUI_HEADER_TEXT "Remove ${NAME}" "The normal Windows taskbar comes back"
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateLabel} 0 0 100% 40u "${NAME} closes and puts back everything it changed in Windows. Then its files and its startup entry are removed."
  Pop $0
  ${NSD_CreateCheckbox} 0 46u 100% 12u "Also delete my pinned apps, calendars and other choices"
  Pop $Box
  nsDialogs::Show
FunctionEnd

Function un.Asked
  ${NSD_GetState} $Box $Forget
FunctionEnd

; Is every Windows taskbar there, and not cut? An own look, because the word of the program is not enough here. $0 is 1 when all is well.
!macro Look class
  StrCpy $1 0
  ${Do}
    FindWindow $1 "${class}" "" 0 $1
    ${If} $1 = 0
      ${ExitDo}
    ${EndIf}
    System::Call 'user32::IsWindowVisible(p r1) i .r2'
    System::Call 'user32::GetWindowRgnBox(p r1, p r3) i .r4'
    StrCpy $8 0
    !ifdef TEST
      FindWindow $8 "Drift Taskbar" ; the real one can run beside the twin, and then the shapes are its work
    !endif
    ${If} $2 = 0
      StrCpy $0 0
    ${ElseIf} $8 = 0
    ${AndIf} $4 <> 0 ; no shape
    ${AndIf} $4 <> 2 ; a plain rectangle
      StrCpy $0 0
    ${EndIf}
  ${Loop}
!macroend
; Shows what Glass has hidden, for when the program is gone and cannot do it.
!macro Show class
  StrCpy $1 0
  StrCpy $8 0
  !ifdef TEST
    FindWindow $8 "Drift Taskbar" ; the real one can run beside the twin, and then the taskbars are its work
  !endif
  ${DoWhile} $8 = 0
    FindWindow $1 "${class}" "" 0 $1
    ${If} $1 = 0
      ${ExitDo}
    ${EndIf}
    System::Call 'user32::SetWindowRgn(p r1, p 0, i 1)'
    System::Call 'user32::ShowWindowAsync(p r1, i 8)' ; without taking the keyboard
  ${Loop}
!macroend
Function un.Normal
  System::Call '*(i, i, i, i) p .r3'
  ${For} $5 1 25
    StrCpy $0 1
    !insertmacro Look "Shell_TrayWnd"
    !insertmacro Look "Shell_SecondaryTrayWnd"
    ${If} $0 = 1
      ${ExitFor}
    ${EndIf}
    Sleep 200
  ${Next}
  System::Free $3
FunctionEnd

Section "Uninstall"
  ; First Windows, then the files: while something is not put back, the program that can do it has to stay.
  ${For} $6 1 2
    StrCpy $7 1
    ClearErrors
    ExecWait '"$INSTDIR\${PROGRAM}" --undo' $7
    ${If} ${Errors}
    ${OrIf} $7 U>= 0xC0000000
      StrCpy $7 1 ; there is no program, or it does not start
      !insertmacro Show "Shell_TrayWnd"
      !insertmacro Show "Shell_SecondaryTrayWnd"
    ${EndIf}
    Call un.Normal
    ${If} $7 = 0
    ${AndIf} $0 = 1
      ${ExitFor}
    ${EndIf}
  ${Next}
  ${If} $7 <> 0
  ${OrIf} $0 = 0
    CopyFiles /SILENT "$INSTDIR\Recovery steps.txt" "${DESK}\${NAME}, recovery steps.txt"
    MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "Not everything in Windows went back to normal.$\r$\n$\r$\nIf your taskbar is gone or cut, press Ctrl + Shift + Esc, right-click Windows Explorer and choose Restart. All steps are in $\"${NAME}, recovery steps$\" on your desktop.$\r$\n$\r$\nRemove ${NAME} anyway?" /SD IDNO IDYES anyway
    SetErrorLevel 1
    Quit
    anyway:
  ${EndIf}
  ${If} $Forget = 1
    ClearErrors
    ExecWait '"$INSTDIR\${PROGRAM}" --forget' $7 ; the links of the calendars, in Windows' password store
    ${If} ${Errors}
    ${OrIf} $7 <> 0
      MessageBox MB_OK|MB_ICONEXCLAMATION "The links to your calendars could not be deleted. In the Control Panel open Credential Manager, then Windows Credentials, and remove the entries with Drift Taskbar in their name." /SD IDOK
    ${EndIf}
  ${EndIf}

  Call un.Free
  Delete "$INSTDIR\${PROGRAM}"
  Delete "$INSTDIR\${GUARD}"
  Delete "$INSTDIR\Recovery steps.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}\${NAME}.lnk"
  RMDir "$SMPROGRAMS\${NAME}"
  DeleteRegKey HKCU "${LIST}"

  ${If} $Forget = 1
    Delete "${DATA}\dock.json"
    Delete "${DATA}\dock.tmp"
    Delete "${DATA}\dock.damaged.json"
    Delete "${DATA}\taskbar-changes.json"
    Delete "${DATA}\taskbar-changes.tmp"
    Delete "${DATA}\taskbar-changes.bak"
    Delete "${DATA}\taskbar-crash.txt"
    Delete "${DATA}\taskbar-window.json"
    Delete "${DATA}\island.json"
    Delete "${DATA}\island.tmp"
    Delete "${DATA}\island.damaged.json"
    Delete "${DATA}\island-muted.json"
    Delete "${DATA}\island-muted.tmp"
    Delete "${DATA}\island-buttons.dat"
    Delete "${DATA}\island-buttons.tmp"
    Delete "${DATA}\island-buttons-damaged.dat"
    Delete "${DATA}\island-icons\*.bmp"
    Delete "${DATA}\island-icons\*.tmp"
    RMDir "${DATA}\island-icons"
    Delete "${DATA}\island-version.json"
    Delete "${DATA}\island-version.tmp"
    Delete "${DATA}\widgets.json"
    Delete "${DATA}\widgets.tmp"
    Delete "${DATA}\widgets.damaged.json"
    Delete "${DATA}\taskbar.damaged.json"
    ; Drift, the wallpaper app, reads this one too. Without it an old one looks for the look in its library.
    ${IfNot} ${FileExists} "${DATA}\library.json"
      Delete "${DATA}\taskbar.json"
      Delete "${DATA}\taskbar.tmp"
      RMDir "${DATA}" ; only when nothing else is in it. A link to another disk would go also when it is full, and Drift would not find its library.
    ${EndIf}
  ${EndIf}
SectionEnd
