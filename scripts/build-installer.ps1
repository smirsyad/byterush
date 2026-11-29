# Builds the release exe and the Windows installer (dist\ByteRush-<version>-setup-x64.exe).
# Needs Inno Setup 6.7+:  winget install JRSoftware.InnoSetup
# -Label preview.1 builds dist\ByteRush-<version>-preview.1-setup-x64.exe instead, for test
# builds between releases (the version number itself is left alone).
param([switch]$SkipBuild, [string]$Label)
# Native tools (cargo, ISCC) report progress on stderr; check their exit codes instead of
# letting Windows PowerShell 5.1 turn that output into errors.
$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $SkipBuild) {
    cargo build --release
    if ($LASTEXITCODE) { throw 'cargo build failed' }
}
# Find the exe wherever the target dir is (it may be set in .cargo/config.toml).
$targetDir = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory
$exe = Get-ChildItem -Path $targetDir -Recurse -Filter byterush.exe |
    Where-Object { $_.Directory.Name -eq 'release' } | Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $exe) { throw "release byterush.exe not found under $targetDir" }

$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup not found. Install it with: winget install JRSoftware.InnoSetup' }

$display = if ($Label) { "$version-$Label" } else { $version }
& $iscc /Q "/DAppVersion=$display" "/DFileVersion=$version" "/DExePath=$($exe.FullName)" installer\byterush.iss
if ($LASTEXITCODE) { throw 'installer build failed' }
Get-Item "dist\ByteRush-$display-setup-x64.exe" | Select-Object Name, Length
