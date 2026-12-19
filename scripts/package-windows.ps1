# Build Windows release artifacts: a portable zip and (when Inno Setup is
# installed) an installer with Start Menu / desktop shortcuts and a .nes file
# association.
#
# Usage:
#   pwsh scripts/package-windows.ps1 [-Version 0.1.0] [-OutDir dist\windows] [-SkipBuild] [-RequireInstaller]
#
# Requires Python 3 (used by scripts/check-pe-imports.py) and, for the
# installer, Inno Setup 6.3+ (ISCC.exe on PATH or in the default location).
param(
    [string]$Version = "",
    [string]$OutDir = "",
    [switch]$SkipBuild,
    [switch]$RequireInstaller
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot

if (-not $Version) {
    $line = Select-String -Path (Join-Path $Root "Cargo.toml") -Pattern '^version = "(.+)"' |
        Select-Object -First 1
    if (-not $line) { throw "could not determine version from Cargo.toml" }
    $Version = $line.Matches[0].Groups[1].Value
}
if (-not $OutDir) { $OutDir = Join-Path $Root "dist\windows" }
if (-not [System.IO.Path]::IsPathRooted($OutDir)) {
    $OutDir = Join-Path (Get-Location).Path $OutDir
}
$OutDir = [System.IO.Path]::GetFullPath($OutDir)

if (-not $SkipBuild) {
    cargo build --release -p nes-app --manifest-path (Join-Path $Root "Cargo.toml")
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}
$Exe = Join-Path $Root "target\release\nes-app.exe"
if (-not (Test-Path $Exe)) { throw "missing binary: $Exe" }

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$Stage = Join-Path $OutDir "app"
Remove-Item -Recurse -Force $Stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Stage | Out-Null
Copy-Item $Exe $Stage
Copy-Item (Join-Path $Root "assets\icon\nes-app.ico") $Stage
# The exe links the dynamic MSVC runtime; ship the (redistributable) runtime
# DLL app-local so a clean Windows 10+ install works without the VC++ redist.
$VcRuntime = Join-Path $env:SystemRoot "System32\vcruntime140.dll"
if (Test-Path $VcRuntime) {
    Copy-Item $VcRuntime $Stage
} else {
    Write-Warning "vcruntime140.dll not found; the app will require the VC++ Redistributable"
}
$Zip = Join-Path $OutDir "NES-Emulator-$Version-windows-x64.zip"
Remove-Item -Force $Zip -ErrorAction SilentlyContinue
Compress-Archive -Path (Join-Path $Stage "*") -DestinationPath $Zip -Force
Write-Host "built $Zip"

# Verify every non-system DLL import is shipped next to the exe.
python (Join-Path $Root "scripts\check-pe-imports.py") $Exe --shipped $Stage
if ($LASTEXITCODE -ne 0) { throw "unexpected DLL imports (see above)" }

$Iscc = $env:ISCC
if (-not $Iscc) {
    $Candidates = @(
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe"
    )
    $Iscc = $Candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if ($Iscc) {
    & $Iscc "/DAppVersion=$Version" "/DSourceDir=$Stage" "/DOutDir=$OutDir" `
        (Join-Path $Root "assets\windows\nes-app.iss")
    if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE" }
    Write-Host "built installer in $OutDir"
} elseif ($RequireInstaller) {
    throw "Inno Setup (ISCC.exe) not found and -RequireInstaller was requested"
} else {
    Write-Warning "Inno Setup (ISCC.exe) not found; skipping installer"
}

Get-ChildItem $OutDir | Format-Table Name, Length
