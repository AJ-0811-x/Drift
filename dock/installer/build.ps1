# Builds the installer of Drift Taskbar: powershell -File dock\installer\build.ps1 [-Exe path] [-Test]
#   -Test   the twin "Drift Taskbar Test", see drift-taskbar.nsi. Its program works in profile\dock\setup.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\drift-taskbar.exe", [switch]$Test, [string]$Out = "$PSScriptRoot\out")
$ErrorActionPreference = 'Stop'
$maker = "$env:LOCALAPPDATA\tauri\NSIS-3.13\makensis.exe", "${env:ProgramFiles(x86)}\NSIS\makensis.exe" | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $maker) { 'NSIS 3 is missing: https://nsis.sourceforge.io'; exit 1 }
# Nobody shall read the account of the builder in it, and a fresh Windows has no VCRUNTIME140.dll. tools\flags.sh takes care of both.
$inside = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes((Resolve-Path $Exe).Path))
foreach ($no in "\Users\$(Split-Path $env:USERPROFILE -Leaf)\", 'VCRUNTIME140') { if ($inside.IndexOf($no, [StringComparison]::OrdinalIgnoreCase) -ge 0) { "NOT BUILT: $Exe holds $no"; exit 1 } }
New-Item -ItemType Directory -Force $Out | Out-Null
$more = @(if ($Test) { "/DTEST=$(Split-Path (Split-Path $PSScriptRoot))\profile\dock\setup" })
Push-Location $PSScriptRoot
try { & $maker /V2 /WX "/DEXE=$((Resolve-Path $Exe).Path)" "/DOUT=$Out" @more drift-taskbar.nsi; $code = $LASTEXITCODE } finally { Pop-Location }
if ($code) { "makensis ended with $code"; exit 1 }
Get-ChildItem $Out -Filter "Drift Taskbar$(if ($Test) { ' Test' })_*" | ForEach-Object { "$($_.FullName), $($_.Length) bytes, $((Get-FileHash $_.FullName).Hash.Substring(0, 12))" }
