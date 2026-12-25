; Custom NSIS hooks for Pixel Mirror.
; Ensures pixel-mirror.exe and bundled adb.exe (plus any process running from
; $INSTDIR) are stopped before install/upgrade/uninstall, retries deleting adb
; files after uninstall if handles lingered, and removes %APPDATA%\PixelMirror
; when the user checks "Delete saved configuration and app data".

!macro _PM_StopBundledProcesses
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $R0

  ${If} ${FileExists} "$INSTDIR\adb.exe"
    StrCpy $4 1
    StrCpy $2 0

    !insertmacro RestartManager_StartSession $R0
    ${If} $R0 != ""
      !insertmacro RestartManager_RegisterFile $R0 "$INSTDIR\adb.exe"
      ${If} $0 = 0
        StrCpy $2 1
      ${EndIf}
      ${If} ${FileExists} "$INSTDIR\AdbWinApi.dll"
        !insertmacro RestartManager_RegisterFile $R0 "$INSTDIR\AdbWinApi.dll"
        ${If} $0 = 0
          StrCpy $2 1
        ${EndIf}
      ${EndIf}
      ${If} ${FileExists} "$INSTDIR\AdbWinUsbApi.dll"
        !insertmacro RestartManager_RegisterFile $R0 "$INSTDIR\AdbWinUsbApi.dll"
        ${If} $0 = 0
          StrCpy $2 1
        ${EndIf}
      ${EndIf}

      ${If} $2 = 1
        System::Call 'RSTRTMGR::RmGetList(i $R0, *i .r1, *i .r2, p 0, *i .r3) i .r4'
        ${If} $4 = ${ERROR_MORE_DATA}
          nsExec::ExecToStack '"$INSTDIR\adb.exe" kill-server'
          Pop $1
          Pop $2
          Sleep 300

          System::Call 'RSTRTMGR::RmGetList(i $R0, *i .r1, *i .r2, p 0, *i .r3) i .r4'
          ${If} $4 = ${ERROR_MORE_DATA}
            System::Call 'RSTRTMGR::RmShutdown(i $R0, i ${RmForceShutdown}, p 0) i .r4'
            Sleep 250
          ${EndIf}
        ${EndIf}
      ${EndIf}

      !insertmacro RestartManager_EndSession $R0
    ${EndIf}

    ${If} $4 <> 0
      System::Call 'Kernel32::SetEnvironmentVariable(t "PM_INSTDIR", t "$INSTDIR")'
      nsExec::ExecToStack `powershell.exe -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -Command "$$d = $$env:PM_INSTDIR.TrimEnd([char]92); if ($$d) { Get-CimInstance Win32_Process | Where-Object { $$_.ExecutablePath -and $$_.ExecutablePath -ilike ($$d + [char]92 + '*') -and $$_.ProcessId -ne $$PID -and $$_.Name -ine 'uninstall.exe' } | ForEach-Object { Stop-Process -Id $$_.ProcessId -Force -ErrorAction SilentlyContinue } }"`
      Pop $1
      Pop $2
      System::Call 'Kernel32::SetEnvironmentVariable(t "PM_INSTDIR", p 0)'
      Sleep 250
    ${EndIf}
  ${EndIf}

  Pop $R0
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  Sleep 200
  !insertmacro _PM_StopBundledProcesses
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  Sleep 200
  !insertmacro _PM_StopBundledProcesses
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} ${FileExists} "$INSTDIR\adb.exe"
  ${OrIf} ${FileExists} "$INSTDIR\AdbWinApi.dll"
  ${OrIf} ${FileExists} "$INSTDIR\AdbWinUsbApi.dll"
    Sleep 300
    Delete "$INSTDIR\adb.exe"
    Delete "$INSTDIR\AdbWinApi.dll"
    Delete "$INSTDIR\AdbWinUsbApi.dll"
    RMDir /REBOOTOK "$INSTDIR\resources"
    RMDir "$INSTDIR"
  ${EndIf}

  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    RmDir /r "$APPDATA\PixelMirror"
  ${EndIf}
!macroend
