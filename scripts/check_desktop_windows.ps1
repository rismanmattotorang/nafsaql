# Check the Windows installer as a user gets it: checksum, silent install for the current user, version, no DLL that a
# fresh Windows lacks, the app stays open, and uninstalling removes it.
# Not checked here: SmartScreen's first-launch warning (the installer is not signed) and a gateway to talk to.
# Usage: scripts/check_desktop_windows.ps1 <full path of Nafs-Aql-<version>-windows-x64-setup.exe>
param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = "Stop"
$ver = (Select-String -Path "$PSScriptRoot/../desktop/Cargo.toml" -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches.Groups[1].Value
$sum = (Get-Content "$Setup.sha256" -Raw).Trim() -split '\s+'
if ($sum[0] -ne (Get-FileHash $Setup -Algorithm SHA256).Hash.ToLower()) { throw "checksum" }

$dir = "$env:LOCALAPPDATA\Programs\Nafs-Aql"; $exe = "$dir\Nafs-Aql.exe"
$lnk = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Nafs-Aql\Nafs-Aql.lnk"
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Nafs-Aql"
$p = Start-Process $Setup -ArgumentList "/S" -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "the installer ended with $($p.ExitCode)" }
foreach ($f in $exe, "$dir\LICENSE.txt", "$dir\NOTICE.txt", "$dir\Uninstall.exe", $lnk) { if (-not (Test-Path $f)) { throw "missing $f" } }
if ((Get-ItemProperty $key).DisplayVersion -ne $ver) { throw "version in Installed apps" }

$out = New-TemporaryFile
Start-Process $exe -ArgumentList "--version" -Wait -RedirectStandardOutput $out
$said = (Get-Content $out -Raw).Trim()
if ($said -ne "nafs-aql-desktop $ver") { throw "app version: $said" }

$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -find "VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe" | Select-Object -Last 1
$dump = & $vs /headers /dependents $exe
$dlls = $dump | Select-String '^\s+(\S+\.dll)\s*$' | ForEach-Object { $_.Matches.Groups[1].Value }
"needs: " + ($dlls -join ", ")
if (-not $dlls) { throw "could not read the DLL list" }
$bad = $dlls | Where-Object { $_ -match '^(vcruntime|msvcp|concrt)' }
if ($bad) { throw "needs the Visual C++ runtime, which a fresh Windows lacks: $bad" }
if (-not ($dump | Select-String 'subsystem \(Windows GUI\)')) { throw "opens a console window beside the app" }

$app = Start-Process $exe -PassThru
Start-Sleep 15
if ($app.HasExited) { throw "the app closed by itself with $($app.ExitCode)" }
$app.Refresh(); "window: '$($app.MainWindowTitle)'"
if ($app.MainWindowHandle -eq 0) { throw "no window" }
Stop-Process $app -Force; $app.WaitForExit()

Start-Process "$dir\Uninstall.exe" -ArgumentList "/S" -Wait
for ($i = 0; $i -lt 30 -and ((Test-Path $dir) -or (Test-Path $key)); $i++) { Start-Sleep 1 }   # it finishes from a copy of itself
foreach ($f in $exe, $dir, $lnk, $key) { if (Test-Path $f) { throw "left behind: $f" } }
"PASS: $(Split-Path $Setup -Leaf) installs, opens its window and uninstalls"
