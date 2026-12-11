# VROS: SteamVRにVROSドライバーを登録します (Quest互換モード用)
$ErrorActionPreference = "Stop"

$candidates = @("$PSScriptRoot\driver\vros", "$PSScriptRoot\..\driver\vros")
$driver = $candidates | Where-Object { Test-Path "$_\driver.vrdrivermanifest" } | Select-Object -First 1
if (-not $driver) { throw "driver\vros フォルダが見つかりません。" }
$driver = (Resolve-Path $driver).Path
if (-not (Test-Path "$driver\bin\win64\driver_vros.dll")) { throw "driver_vros.dll が見つかりません。ビルド済みのパッケージを使ってください。" }

$steam = (Get-ItemProperty "HKCU:\Software\Valve\Steam" -ErrorAction Stop).SteamPath -replace "/", "\"
$vrpathreg = Join-Path $steam "steamapps\common\SteamVR\bin\win64\vrpathreg.exe"
if (-not (Test-Path $vrpathreg)) { throw "SteamVRが見つかりません。先にSteamからSteamVRをインストールしてください。" }

& $vrpathreg adddriver $driver
Write-Host "ドライバーを登録しました: $driver"

$settingsPath = Join-Path $steam "config\steamvr.vrsettings"
if (Test-Path $settingsPath) {
    Copy-Item $settingsPath "$settingsPath.vros_backup" -Force
    $json = Get-Content $settingsPath -Raw | ConvertFrom-Json
} else {
    $json = [pscustomobject]@{}
}
if (-not $json.PSObject.Properties["steamvr"]) { $json | Add-Member -NotePropertyName steamvr -NotePropertyValue ([pscustomobject]@{}) }
$json.steamvr | Add-Member -NotePropertyName requireHmd -NotePropertyValue $false -Force
$json.steamvr | Add-Member -NotePropertyName forcedDriver -NotePropertyValue "vros" -Force
$json.steamvr | Add-Member -NotePropertyName activateMultipleDrivers -NotePropertyValue $true -Force
$json | ConvertTo-Json -Depth 10 | Set-Content $settingsPath -Encoding UTF8
Write-Host "SteamVRの設定を更新しました (元の設定は .vros_backup に保存しています)"
Write-Host "完了です。VROSホームの「SteamVRモード」をオンにしてから、SteamVRを起動してください。"
