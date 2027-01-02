Unicode true
!include MUI2.nsh
!include x64.nsh
!include FileFunc.nsh
!include StrFunc.nsh
${Using:StrFunc} StrStr

!ifndef VERSION
 !define VERSION "2.1.3"
!endif
!define UNINSTALL_ROOT "Software\Microsoft\Windows\CurrentVersion\Uninstall"
!define NATIVE_KEY "${UNINSTALL_ROOT}\AutoDutyNative"
!define PROTOCOL_KEY "Software\Classes\duty"
!define PROTOCOL_BACKUP "Software\AutoDuty\ProtocolBackup"
!define DEFAULT_DIR "$LOCALAPPDATA\Programs\AutoDutyNative"

; PROCESSENTRY32W layout follows the bitness of the NSIS stub.
!if ${NSIS_PTR_SIZE} == 8
 !define PROCESS_ENTRY_SIZE 568
 !define PROCESS_NAME_OFFSET 44
!else
 !define PROCESS_ENTRY_SIZE 556
 !define PROCESS_NAME_OFFSET 36
!endif

Name "AutoDuty 原生版"
!searchparse "${VERSION}-" "" VERSION_BASE "-"
VIProductVersion "${VERSION_BASE}.0"
VIAddVersionKey "ProductName" "AutoDuty"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "AutoDuty 安装程序"
VIAddVersionKey "LegalCopyright" "AutoDuty contributors"
OutFile "..\release\AutoDuty-Setup-x64.exe"
InstallDir "${DEFAULT_DIR}"
RequestExecutionLevel user
SetCompressor /SOLID lzma

Var NativeDir
Var InstallDirConfirmed
Var LegacyDir
Var LegacyVersion
Var LegacyUninstaller
Var LegacyScope
Var DuplicateList
Var DuplicateText
Var DuplicateCount

!define MUI_ICON "..\icons\icon.ico"
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE ConfirmInstallDirectory
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\AutoDuty.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

; Tauri quoted InstallLocation and DisplayIcon. Some installers append an icon index.
!macro ReadInstalledPath ROOT KEY PREFIX
 ReadRegStr $R3 ${ROOT} "${KEY}" "InstallLocation"
 Call CleanRegistryPath
 StrCmp $R3 "" ${PREFIX}_icon
 IfFileExists "$R3\AutoDuty.exe" ${PREFIX}_done
 IfFileExists "$R3\autoduty.exe" ${PREFIX}_done
 ${PREFIX}_icon:
 ReadRegStr $R3 ${ROOT} "${KEY}" "DisplayIcon"
 Call RegistryFileParent
 IfFileExists "$R3\AutoDuty.exe" ${PREFIX}_done
 IfFileExists "$R3\autoduty.exe" ${PREFIX}_done
 ReadRegStr $R3 ${ROOT} "${KEY}" "UninstallString"
 Call RegistryFileParent
 IfFileExists "$R3\AutoDuty.exe" ${PREFIX}_done
 IfFileExists "$R3\autoduty.exe" ${PREFIX}_done
 StrCpy $R3 ""
 ${PREFIX}_done:
!macroend

Function CleanRegistryPath
 StrCmp $R3 "" done
 StrCpy $R4 $R3 1
 StrCmp $R4 '"' 0 absolute
 StrCpy $R3 $R3 "" 1
 StrCpy $R4 0
 next_char:
 StrCpy $R5 $R3 1 $R4
 StrCmp $R5 '"' end_quote
 StrCmp $R5 "" invalid
 IntOp $R4 $R4 + 1
 Goto next_char
 end_quote:
 StrCpy $R3 $R3 $R4
 absolute:
 StrCpy $R4 $R3 2 1
 StrCmp $R4 ':\' 0 invalid
 GetFullPathName $R3 "$R3"
 StrCpy $R4 $R3 1 -1
 StrCmp $R4 '\' 0 done
 StrCpy $R3 $R3 -1
 Return
 invalid:
 StrCpy $R3 ""
 done:
FunctionEnd

Function RegistryFileParent
 Call CleanRegistryPath
 StrCmp $R3 "" done
 ; The parent is unchanged by an unquoted icon index or uninstall argument.
 ${GetParent} "$R3" $R3
 done:
FunctionEnd

!macro ScanUninstall ROOT PREFIX
 StrCpy $R8 0
 ${PREFIX}_loop:
 EnumRegKey $R0 ${ROOT} "${UNINSTALL_ROOT}" $R8
 StrCmp $R0 "" ${PREFIX}_done
 IntOp $R8 $R8 + 1
 ReadRegStr $R1 ${ROOT} "${UNINSTALL_ROOT}\$R0" "DisplayName"
 StrCpy $R2 $R1 8
 StrCmp $R2 "AutoDuty" 0 ${PREFIX}_loop
 StrCpy $R2 $R1 1 8
 ${If} $R2 != ""
 ${AndIf} $R2 != " "
  Goto ${PREFIX}_loop
 ${EndIf}
 !insertmacro ReadInstalledPath ${ROOT} "${UNINSTALL_ROOT}\$R0" ${PREFIX}Path
 Call AddCandidate
 Goto ${PREFIX}_loop
 ${PREFIX}_done:
!macroend

Function AddCandidate
 StrCmp $R3 "" done
 IfFileExists "$R3\AutoDuty.exe" found
 IfFileExists "$R3\autoduty.exe" found
 Goto done
 found:
 StrCmp $R3 $INSTDIR done
 ${StrStr} $R9 "$DuplicateList" "|$R3|"
 StrCmp $R9 "" 0 done
 StrCpy $R9 "$DuplicateList$R3|"
 ; Keep the dialog within NSIS's string capacity.
 StrLen $R4 $R9
 ${If} $R4 < 740
  StrCpy $DuplicateList $R9
  StrCpy $DuplicateText "$DuplicateText$\r$\n$R3"
 ${EndIf}
 IntOp $DuplicateCount $DuplicateCount + 1
 done:
FunctionEnd

Function FindOtherInstalls
 StrCpy $DuplicateList "|"
 StrCpy $DuplicateText ""
 StrCpy $DuplicateCount 0
 !insertmacro ScanUninstall HKCU User32
 !insertmacro ScanUninstall HKLM Machine32
 SetRegView 64
 !insertmacro ScanUninstall HKCU User64
 !insertmacro ScanUninstall HKLM Machine64
 SetRegView 32
 StrCpy $R3 "${DEFAULT_DIR}"
 Call AddCandidate
 StrCpy $R3 "$LOCALAPPDATA\Programs\AutoDuty"
 Call AddCandidate
 StrCpy $R3 "$LOCALAPPDATA\AutoDuty"
 Call AddCandidate
 StrCpy $R3 "$PROGRAMFILES32\AutoDuty"
 Call AddCandidate
 StrCpy $R3 "$PROGRAMFILES64\AutoDuty"
 Call AddCandidate
FunctionEnd

; $R6 is empty for default selection, or the exact directory to upgrade.
!macro FindLegacyIn ROOT PREFIX SCOPE
 StrCmp $LegacyDir "" 0 ${PREFIX}_done
 StrCpy $R8 0
 ${PREFIX}_loop:
 EnumRegKey $R0 ${ROOT} "${UNINSTALL_ROOT}" $R8
 StrCmp $R0 "" ${PREFIX}_done
 IntOp $R8 $R8 + 1
 ReadRegStr $R1 ${ROOT} "${UNINSTALL_ROOT}\$R0" "DisplayName"
 StrCmp $R1 "AutoDuty" 0 ${PREFIX}_loop
 !insertmacro ReadInstalledPath ${ROOT} "${UNINSTALL_ROOT}\$R0" ${PREFIX}Path
 StrCmp $R3 "" ${PREFIX}_loop
 ${If} $R6 != ""
 ${AndIf} $R6 != $R3
  Goto ${PREFIX}_loop
 ${EndIf}
 StrCpy $LegacyDir $R3
 StrCpy $LegacyScope "${SCOPE}"
 ReadRegStr $LegacyVersion ${ROOT} "${UNINSTALL_ROOT}\$R0" "DisplayVersion"
 ReadRegStr $R3 ${ROOT} "${UNINSTALL_ROOT}\$R0" "UninstallString"
 Call CleanRegistryPath
 IfFileExists "$R3" 0 ${PREFIX}_done
 ${GetParent} "$R3" $R7
 ${If} $R7 == $LegacyDir
  StrCpy $LegacyUninstaller $R3
 ${EndIf}
 Goto ${PREFIX}_done
 ${PREFIX}_done:
!macroend

Function FindLegacyInstall
 StrCpy $LegacyDir ""
 StrCpy $LegacyVersion ""
 StrCpy $LegacyUninstaller ""
 StrCpy $LegacyScope ""
 !insertmacro FindLegacyIn HKCU LegacyUser user
 SetRegView 64
 !insertmacro FindLegacyIn HKCU LegacyUser64 user
 SetRegView 32
 !insertmacro FindLegacyIn HKLM LegacyMachine32 machine
 SetRegView 64
 !insertmacro FindLegacyIn HKLM LegacyMachine64 machine
 SetRegView 32
FunctionEnd

Function ReadNativeInstall
 !insertmacro ReadInstalledPath HKCU "${NATIVE_KEY}" InstalledNative
 ${If} $R3 == ""
  SetRegView 64
  !insertmacro ReadInstalledPath HKCU "${NATIVE_KEY}" InstalledNative64
  SetRegView 32
 ${EndIf}
 StrCpy $NativeDir $R3
FunctionEnd

Function .onInit
 ${IfNot} ${RunningX64}
  MessageBox MB_ICONSTOP "AutoDuty 需要 64 位 Windows。" /SD IDOK
  ${If} ${Silent}
   SetErrorLevel 9
  ${EndIf}
  Abort
 ${EndIf}
 SetShellVarContext current
 SetRegView 32
 ; NSIS supplies /D before .onInit.
 ${If} $INSTDIR != ""
 ${AndIf} $INSTDIR != "${DEFAULT_DIR}"
  Goto init_done
 ${EndIf}
 Call ReadNativeInstall
 ${If} $NativeDir != ""
  StrCpy $INSTDIR $NativeDir
  Goto init_done
 ${EndIf}
 StrCpy $R6 ""
 Call FindLegacyInstall
 ${If} $LegacyScope == "user"
 ${AndIf} $LegacyUninstaller != ""
  StrCpy $INSTDIR $LegacyDir
 ${EndIf}
 init_done:
FunctionEnd

Function ConfirmInstallDirectory
 StrCmp $InstallDirConfirmed 1 done
 ; Normalize a trailing separator so registry paths compare consistently.
 StrCpy $R4 $INSTDIR 1 -1
 StrCmp $R4 "\" 0 path_normalized
 StrLen $R5 $INSTDIR
 ${If} $R5 > 3
  StrCpy $INSTDIR $INSTDIR -1
 ${EndIf}
 path_normalized:
 Call ReadNativeInstall
 StrCpy $R7 "after-read-native"
 Call WriteInstallerTrace
 StrCpy $LegacyUninstaller ""
 ${If} $INSTDIR != $NativeDir
  StrCpy $R6 $INSTDIR
  Call FindLegacyInstall
  StrCpy $R7 "after-find-legacy"
  Call WriteInstallerTrace
  ${If} $LegacyScope == "machine"
   MessageBox MB_ICONSTOP "所选目录里有为所有用户安装的 AutoDuty。请先在 Windows 的「已安装的应用」中卸载该版本，或选择其他目录。" /SD IDOK
   ${If} ${Silent}
    SetErrorLevel 5
   ${EndIf}
   Abort
  ${ElseIf} $LegacyDir != ""
  ${AndIf} $LegacyUninstaller == ""
   MessageBox MB_ICONSTOP "所选目录里有旧版 AutoDuty，但找不到它的卸载程序。请先卸载旧版，或选择其他目录。" /SD IDOK
   ${If} ${Silent}
    SetErrorLevel 6
   ${EndIf}
   Abort
  ${EndIf}
 ${EndIf}

 ; A portable or unregistered older copy has no safe uninstaller to invoke.
 ; Require an explicit choice before replacing its executable.
 ${If} $INSTDIR != $NativeDir
 ${AndIf} $LegacyDir != $INSTDIR
  IfFileExists "$INSTDIR\AutoDuty.exe" target_has_unregistered_app
  IfFileExists "$INSTDIR\autoduty.exe" target_has_unregistered_app
  Goto target_checked
  target_has_unregistered_app:
  MessageBox MB_ICONEXCLAMATION|MB_YESNO|MB_DEFBUTTON2 "所选目录已经有 AutoDuty 程序，但没有找到可安全调用的卸载程序。继续会覆盖该目录中的程序文件。请先确认已退出旧版并备份重要文件。$\r$\n$INSTDIR$\r$\n$\r$\n仍要继续吗？" /SD IDNO IDYES target_checked
  ${If} ${Silent}
   SetErrorLevel 3
  ${EndIf}
  Abort
 ${EndIf}
 target_checked:

 Call FindOtherInstalls
 StrCpy $R7 "after-find-others"
 Call WriteInstallerTrace
 StrCpy $R6 ""
 ${If} $DuplicateCount > 0
  StrCpy $R6 "以下目录仍有 AutoDuty。若要卸载这些副本，请先在 Windows 的「已安装的应用」中处理。$DuplicateText$\r$\n$\r$\n"
 ${EndIf}
 ${If} $LegacyUninstaller != ""
  MessageBox MB_ICONEXCLAMATION|MB_YESNO|MB_DEFBUTTON2 "$R6将运行 AutoDuty $LegacyVersion 的卸载程序，然后在原目录安装新版。$\r$\n$INSTDIR$\r$\n$\r$\n要继续吗？" /SD IDYES IDYES confirmed
  ${If} ${Silent}
   SetErrorLevel 7
  ${EndIf}
  Abort
 ${ElseIf} $DuplicateCount > 0
  MessageBox MB_ICONEXCLAMATION|MB_YESNO|MB_DEFBUTTON2 "$R6要继续安装到以下目录吗？$\r$\n$INSTDIR" /SD IDYES IDYES confirmed
  ${If} ${Silent}
   SetErrorLevel 8
  ${EndIf}
  Abort
 ${EndIf}
 confirmed:
 StrCpy $InstallDirConfirmed 1
 done:
FunctionEnd

; Enumerate the current Windows session, including apps hidden in the tray.
Function EnsureAutoDutyClosed
 retry:
 System::Call 'kernel32::GetCurrentProcessId() i.r0'
 System::Call 'kernel32::ProcessIdToSessionId(i r0, *i .r1) i.r7'
 StrCmp $7 0 check_failed
 System::Call 'kernel32::CreateToolhelp32Snapshot(i 2, i 0) p.r2'
 StrCmp $2 -1 check_failed
 System::Alloc ${PROCESS_ENTRY_SIZE}
 Pop $3
 StrCmp $3 0 close_failed
 System::Call '*$3(i ${PROCESS_ENTRY_SIZE})'
 System::Call 'kernel32::Process32FirstW(p r2, p r3) i.r4'
 StrCmp $4 0 first_failed
 scan:
 IntPtrOp $5 $3 + ${PROCESS_NAME_OFFSET}
 System::Call '*$5(&w260 .r6)'
 StrCmp $6 "AutoDuty.exe" candidate_process
 StrCmp $6 "autoduty.exe" 0 next_process
 candidate_process:
 IntPtrOp $5 $3 + 8
 System::Call '*$5(i .r0)'
 System::Call 'kernel32::ProcessIdToSessionId(i r0, *i .r5) i.r4'
 StrCmp $4 0 next_process
 StrCmp $5 $1 0 next_process
 ; A process can exit after the snapshot was taken. Verify the matched PID
 ; still has a live kernel process object before blocking installation.
 System::Call 'kernel32::OpenProcess(i 0x00100000, i 0, i r0) p.r7'
 StrCmp $7 0 process_open_failed
 System::Call 'kernel32::WaitForSingleObject(p r7, i 0) i.r8'
 System::Call 'kernel32::CloseHandle(p r7)'
 StrCmp $8 0 next_process
 StrCmp $8 258 process_is_running
 Goto check_failed
 process_open_failed:
 System::Call 'kernel32::GetLastError() i.r8'
 StrCmp $8 5 process_is_running
 StrCmp $8 87 next_process
 Goto process_check_failed
 process_is_running:
 System::Free $3
 System::Call 'kernel32::CloseHandle(p r2)'
 StrCpy $7 $0
 StrCpy $0 "AutoDuty 仍在运行。请保存编辑，再从任务栏右下角的托盘菜单选择「退出」。退出后，点击「重试」继续安装。"
 StrCpy $9 2
 ; CI can request the matched PID through the silent-install exit code.
 ReadEnvStr $8 "AUTODUTY_INSTALLER_TRACE_PID"
 StrCmp $8 "1" 0 process_status_ready
 IntOp $9 $7 + 1000000
 process_status_ready:
 Goto ask_retry
 next_process:
 System::Call 'kernel32::Process32NextW(p r2, p r3) i.r4'
 StrCmp $4 0 scan_done
 Goto scan
 scan_done:
 System::Free $3
 System::Call 'kernel32::CloseHandle(p r2)'
 Goto done ; Process32NextW returned false at the end of this snapshot.
 process_check_failed:
 System::Free $3
 System::Call 'kernel32::CloseHandle(p r2)'
 Goto check_failed
 first_failed:
 System::Free $3
 System::Call 'kernel32::CloseHandle(p r2)'
 Goto check_failed
 close_failed:
 System::Call 'kernel32::CloseHandle(p r2)'
 check_failed:
 StrCpy $9 4
 StrCpy $0 "无法检查 AutoDuty 是否在运行。请关闭程序，再点击「重试」。"
 ask_retry:
 MessageBox MB_ICONEXCLAMATION|MB_RETRYCANCEL "$0" /SD IDCANCEL IDRETRY retry
 ${If} ${Silent}
  SetErrorLevel $9
 ${EndIf}
 Abort
 done:
FunctionEnd

!macro RestoreProtocolValue LABEL PATH NAME
 ReadRegDWORD $0 HKCU "${PROTOCOL_BACKUP}" "${LABEL}Present"
 ${If} $0 == 1
  ReadRegStr $1 HKCU "${PROTOCOL_BACKUP}" "${LABEL}"
  ReadRegStr $2 HKCU "${PROTOCOL_BACKUP}" "${LABEL}Type"
  ${If} $2 == "ExpandString"
   WriteRegExpandStr HKCU "${PATH}" "${NAME}" "$1"
  ${Else}
   WriteRegStr HKCU "${PATH}" "${NAME}" "$1"
  ${EndIf}
 ${Else}
  DeleteRegValue HKCU "${PATH}" "${NAME}"
 ${EndIf}
!macroend

Function un.RestoreProtocol
 SetRegView 64
 StrCpy $3 0
 ReadRegStr $1 HKCU "${PROTOCOL_KEY}\shell" ""
 StrCmp $1 "" restore_open_command
 ReadRegStr $0 HKCU "${PROTOCOL_KEY}\shell\$1\command" ""
 Goto check_protocol_owner
 restore_open_command:
 ReadRegStr $0 HKCU "${PROTOCOL_KEY}\shell\open\command" ""
 check_protocol_owner:
 StrCmp $0 '"$INSTDIR\AutoDuty.exe" "%1"' 0 cleanup_app_registration
 ReadRegDWORD $0 HKCU "${PROTOCOL_BACKUP}" "Active"
 ${If} $0 == 1
  ReadRegDWORD $0 HKCU "${PROTOCOL_BACKUP}" "HadUserKey"
  ${If} $0 == 1
   !insertmacro RestoreProtocolValue "Description" "${PROTOCOL_KEY}" ""
   !insertmacro RestoreProtocolValue "Verb" "${PROTOCOL_KEY}\shell" ""
   !insertmacro RestoreProtocolValue "UrlProtocol" "${PROTOCOL_KEY}" "URL Protocol"
   !insertmacro RestoreProtocolValue "Command" "${PROTOCOL_KEY}\shell\open\command" ""
   !insertmacro RestoreProtocolValue "DelegateExecute" "${PROTOCOL_KEY}\shell\open\command" "DelegateExecute"
   ; Older releases did not touch this value.
   ClearErrors
   ReadRegDWORD $0 HKCU "${PROTOCOL_BACKUP}" "ExplorerCommandHandlerPresent"
   IfErrors skip_explorer_handler
   !insertmacro RestoreProtocolValue "ExplorerCommandHandler" "${PROTOCOL_KEY}\shell\open" "ExplorerCommandHandler"
   skip_explorer_handler:
   ReadRegDWORD $0 HKCU "${PROTOCOL_BACKUP}" "HadCommandKey"
   ${If} $0 != 1
    DeleteRegKey /ifempty HKCU "${PROTOCOL_KEY}\shell\open\command"
   ${EndIf}
   ReadRegDWORD $0 HKCU "${PROTOCOL_BACKUP}" "HadOpenKey"
   ${If} $0 != 1
    DeleteRegKey /ifempty HKCU "${PROTOCOL_KEY}\shell\open"
   ${EndIf}
   ReadRegDWORD $0 HKCU "${PROTOCOL_BACKUP}" "HadShellKey"
   ${If} $0 != 1
    DeleteRegKey /ifempty HKCU "${PROTOCOL_KEY}\shell"
   ${EndIf}
  ${Else}
   DeleteRegKey HKCU "${PROTOCOL_KEY}"
  ${EndIf}
  StrCpy $3 1
 ${Else}
  DeleteRegKey HKCU "${PROTOCOL_KEY}"
 ${EndIf}
 cleanup_app_registration:
 ReadRegStr $0 HKCU "Software\Classes\AutoDuty.URL\shell\open\command" ""
 ; A portable copy may already own the application declaration.
 StrCmp $0 '"$INSTDIR\AutoDuty.exe" "%1"' 0 cleanup_backup
 DeleteRegKey HKCU "Software\Classes\AutoDuty.URL"
 ReadRegStr $0 HKCU "Software\RegisteredApplications" "AutoDuty"
 StrCmp $0 "Software\AutoDuty\Capabilities" 0 cleanup_backup
 DeleteRegKey HKCU "Software\AutoDuty\Capabilities"
 ReadRegDWORD $0 HKCU "${PROTOCOL_BACKUP}" "RegisteredAppPresent"
 StrCmp $0 1 0 forget_registered_app
 ReadRegStr $0 HKCU "${PROTOCOL_BACKUP}" "RegisteredApp"
 StrCmp $0 "Software\AutoDuty\Capabilities" forget_registered_app
 !insertmacro RestoreProtocolValue "RegisteredApp" "Software\RegisteredApplications" "AutoDuty"
 Goto cleanup_backup
 forget_registered_app:
 DeleteRegValue HKCU "Software\RegisteredApplications" "AutoDuty"
 cleanup_backup:
 StrCmp $3 1 0 cleanup_notify
 DeleteRegKey HKCU "${PROTOCOL_BACKUP}"
 cleanup_notify:
 System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x3000, p 0, p 0)'
 SetRegView 32
FunctionEnd

Function WriteInstallerTrace
 ReadEnvStr $R8 "AUTODUTY_INSTALLER_TRACE_PATH"
 StrCmp $R8 "" done
 System::Call 'kernel32::GetLastError() i.r6'
 System::Call 'kernel32::GetCommandLineW() p.r4'
 System::Call '*$4(&w1024 .r5)'
 ClearErrors
 FileOpen $R9 "$R8" a
 IfErrors done
 FileWrite $R9 "stage=$R7 path=$INSTDIR legacy=$LegacyDir duplicates=$DuplicateCount win32=$6 command=$5$\r$\n"
 FileClose $R9
 done:
FunctionEnd

!macro ReportInstallWriteError CODE
 StrCpy $R7 ${CODE}
 Call WriteInstallerTrace
 MessageBox MB_ICONSTOP "无法写入安装目录。请退出正在运行的 AutoDuty，确认有目录写入权限后重试。" /SD IDOK
 ${If} ${Silent}
  SetErrorLevel ${CODE}
 ${EndIf}
 Abort
!macroend

Section
 Call ConfirmInstallDirectory
 StrCpy $R7 0
 Call WriteInstallerTrace
 Call EnsureAutoDutyClosed
 ${If} $LegacyUninstaller != ""
  ClearErrors
  ExecWait '"$LegacyUninstaller" /S _?=$LegacyDir' $0
  ${If} ${Errors}
  ${OrIf} $0 != 0
  ${OrIf} ${FileExists} "$LegacyDir\AutoDuty.exe"
   MessageBox MB_ICONSTOP "旧版卸载没有完成。请先退出并手动卸载旧版，再重新运行安装程序。" /SD IDOK
   ${If} ${Silent}
    SetErrorLevel 11
   ${EndIf}
   Abort
  ${EndIf}
 ${EndIf}
 ClearErrors
 SetOutPath "$INSTDIR"
 ${If} ${Errors}
  !insertmacro ReportInstallWriteError 12
 ${EndIf}
 ClearErrors
 SetOverwrite on
 File "..\release\AutoDuty.exe"
 ${If} ${Errors}
  !insertmacro ReportInstallWriteError 13
 ${EndIf}
 ClearErrors
 File "..\release\NOTICE.txt"
 ${If} ${Errors}
  !insertmacro ReportInstallWriteError 14
 ${EndIf}
 ClearErrors
 WriteUninstaller "$INSTDIR\Uninstall.exe"
 ${If} ${Errors}
  !insertmacro ReportInstallWriteError 15
 ${EndIf}
 ReadRegStr $0 HKCU "${NATIVE_KEY}" "DisplayIcon"
 StrCmp $0 "$INSTDIR\AutoDuty.exe" 0 +3
 Delete "$SMPROGRAMS\AutoDuty 原生测试版.lnk"
 Delete "$DESKTOP\AutoDuty 原生测试版.lnk"
 WriteRegStr HKCU "${NATIVE_KEY}" "DisplayVersion" "${VERSION}"
 WriteRegStr HKCU "${NATIVE_KEY}" "DisplayIcon" "$INSTDIR\AutoDuty.exe"
 WriteRegStr HKCU "${NATIVE_KEY}" "InstallLocation" "$INSTDIR"
 CreateShortcut "$SMPROGRAMS\AutoDuty 原生版.lnk" "$INSTDIR\AutoDuty.exe"
 CreateShortcut "$SMPROGRAMS\AutoDuty 软件渲染模式.lnk" "$INSTDIR\AutoDuty.exe" "--software"
 CreateShortcut "$DESKTOP\AutoDuty 原生版.lnk" "$INSTDIR\AutoDuty.exe"
 WriteRegStr HKCU "${NATIVE_KEY}" "DisplayName" "AutoDuty 原生版"
 WriteRegStr HKCU "${NATIVE_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
SectionEnd

Section "Uninstall"
 SetRegView 64
 ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "AutoDuty"
 StrCmp $0 '"$INSTDIR\AutoDuty.exe" --autostart' 0 +2
 DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "AutoDuty"
 Call un.RestoreProtocol
 SetRegView 32
 ReadRegStr $0 HKCU "${NATIVE_KEY}" "DisplayIcon"
 ${If} $0 == "$INSTDIR\AutoDuty.exe"
  Delete "$SMPROGRAMS\AutoDuty 原生版.lnk"
  Delete "$SMPROGRAMS\AutoDuty 软件渲染模式.lnk"
  Delete "$DESKTOP\AutoDuty 原生版.lnk"
  DeleteRegKey HKCU "${NATIVE_KEY}"
 ${EndIf}
 Delete "$INSTDIR\AutoDuty.exe"
 Delete "$INSTDIR\NOTICE.txt"
 Delete "$INSTDIR\Uninstall.exe"
 RMDir "$INSTDIR"
SectionEnd
