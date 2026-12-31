Unicode true
!include MUI2.nsh
!include x64.nsh
!ifndef VERSION
 !define VERSION "2.1.0-beta.4"
!endif
Name "AutoDuty 原生测试版"
OutFile "..\release\AutoDuty-Setup-x64.exe"
InstallDir "$LOCALAPPDATA\Programs\AutoDutyNative"
RequestExecutionLevel user
SetCompressor /SOLID lzma
!define MUI_ICON "..\icons\icon.ico"
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\AutoDuty.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
Function .onInit
 ${IfNot} ${RunningX64}
  MessageBox MB_ICONSTOP "AutoDuty 需要 64 位 Windows。"
  Abort
 ${EndIf}
FunctionEnd
Section
 SetOutPath "$INSTDIR"
 File "..\release\AutoDuty.exe"
 File "..\release\NOTICE.txt"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AutoDutyNative" "DisplayVersion" "${VERSION}"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AutoDutyNative" "DisplayIcon" "$INSTDIR\AutoDuty.exe"
 WriteUninstaller "$INSTDIR\Uninstall.exe"
 CreateShortcut "$SMPROGRAMS\AutoDuty 原生测试版.lnk" "$INSTDIR\AutoDuty.exe"
 CreateShortcut "$SMPROGRAMS\AutoDuty 软件渲染模式.lnk" "$INSTDIR\AutoDuty.exe" "--software"
 CreateShortcut "$DESKTOP\AutoDuty 原生测试版.lnk" "$INSTDIR\AutoDuty.exe"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AutoDutyNative" "DisplayName" "AutoDuty 原生测试版"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AutoDutyNative" "UninstallString" '"$INSTDIR\Uninstall.exe"'
SectionEnd
Section "Uninstall"
 ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "AutoDuty"
 StrCmp $0 '"$INSTDIR\AutoDuty.exe" --autostart' 0 +2
 DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "AutoDuty"
 ReadRegStr $0 HKCU "Software\Classes\duty\shell\open\command" ""
 StrCmp $0 '"$INSTDIR\AutoDuty.exe" "%1"' 0 +2
 DeleteRegKey HKCU "Software\Classes\duty"
 Delete "$SMPROGRAMS\AutoDuty 原生测试版.lnk"
 Delete "$SMPROGRAMS\AutoDuty 软件渲染模式.lnk"
 Delete "$DESKTOP\AutoDuty 原生测试版.lnk"
 Delete "$INSTDIR\AutoDuty.exe"
 Delete "$INSTDIR\NOTICE.txt"
 Delete "$INSTDIR\Uninstall.exe"
 DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AutoDutyNative"
 RMDir "$INSTDIR"
SectionEnd
