; Only remove a protocol explicitly registered by this exact copy of AutoDuty.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    ReadRegStr $0 HKCU "Software\Classes\duty" ""
    ReadRegStr $1 HKCU "Software\Classes\duty\shell\open\command" ""
    ${If} $0 == "URL:${BUNDLEID} protocol"
    ${AndIf} $1 == '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
      DeleteRegKey HKCU "Software\Classes\duty"
    ${EndIf}
  ${EndIf}
!macroend
