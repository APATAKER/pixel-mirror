<#
.SYNOPSIS
    Downloads official Google Android Platform-Tools (adb) and scrcpy-server
    into desktop/src-tauri/ for self-contained Windows packaging.
#>
param(
    [string]$ScrcpyVersion = "v3.1"
)

$ErrorActionPreference = "Stop"

$DesktopRoot = Split-Path -Parent $PSScriptRoot
$BinDir = Join-Path $DesktopRoot "src-tauri\binaries"
$ResDir = Join-Path $DesktopRoot "src-tauri\resources"
$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) "pixel-mirror-sidecars"

New-Item -ItemType Directory -Force -Path $BinDir, $ResDir, $TmpDir | Out-Null

# 1. Google Android Platform-Tools (adb.exe + DLLs)
$AdbTarget = Join-Path $BinDir "adb-x86_64-pc-windows-msvc.exe"
if (-not (Test-Path $AdbTarget)) {
    Write-Host "Downloading official Google Android Platform-Tools for Windows..."
    $PlatformToolsZip = Join-Path $TmpDir "platform-tools-latest-windows.zip"
    Invoke-WebRequest -Uri "https://dl.google.com/android/repository/platform-tools-latest-windows.zip" -OutFile $PlatformToolsZip

    $ExtractDir = Join-Path $TmpDir "platform-tools-extract"
    if (Test-Path $ExtractDir) { Remove-Item -Recurse -Force $ExtractDir }
    Expand-Archive -Path $PlatformToolsZip -DestinationPath $ExtractDir -Force

    $PtDir = Join-Path $ExtractDir "platform-tools"
    Copy-Item (Join-Path $PtDir "adb.exe") $AdbTarget -Force
    Copy-Item (Join-Path $PtDir "AdbWinApi.dll") (Join-Path $BinDir "AdbWinApi.dll") -Force
    Copy-Item (Join-Path $PtDir "AdbWinUsbApi.dll") (Join-Path $BinDir "AdbWinUsbApi.dll") -Force
    Write-Host "Installed adb sidecar to $BinDir"
} else {
    Write-Host "adb sidecar already present at $AdbTarget"
}

# 2. Official scrcpy-server (Apache 2.0)
$ScrcpyTarget = Join-Path $ResDir "scrcpy-server"
if (-not (Test-Path $ScrcpyTarget)) {
    $ScrcpyUrl = "https://github.com/Genymobile/scrcpy/releases/download/$ScrcpyVersion/scrcpy-server-$ScrcpyVersion"
    Write-Host "Downloading scrcpy-server $ScrcpyVersion from $ScrcpyUrl..."
    Invoke-WebRequest -Uri $ScrcpyUrl -OutFile $ScrcpyTarget
    Write-Host "Installed scrcpy-server to $ScrcpyTarget"
} else {
    Write-Host "scrcpy-server already present at $ScrcpyTarget"
}

Write-Host "All sidecars are ready."
