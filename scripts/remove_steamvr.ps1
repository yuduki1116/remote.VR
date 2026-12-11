# VROS: SteamVRからVROSドライバーを外します
$ErrorActionPreference = "Stop"
$candidates = @("$PSScriptRoot\driver\vros", "$PSScriptRoot\..\driver\vros")
$driver = $candidates | Where-Object { Test-Path "$_\driver.vrdrivermanifest" } | Select-Object -First 1
$steam = (Get-ItemProperty "HKCU:\Software\Valve\Steam").SteamPath -replace "/", "\"
$vrpathreg = Join-Path $steam "steamapps\common\SteamVR\bin\win64\vrpathreg.exe"
if ($driver) { & $vrpathreg removedriver (Resolve-Path $driver).Path }
$settingsPath = Join-Path $steam "config\steamvr.vrsettings"
if (Test-Path "$settingsPath.vros_backup") { Copy-Item "$settingsPath.vros_backup" $settingsPath -Force; Write-Host "SteamVRの設定を元に戻しました" }
