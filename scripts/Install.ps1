[CmdletBinding()]
param(
    [string]$BinaryPath
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
if (-not $BinaryPath) {
    $BinaryPath = Join-Path $repoRoot 'target\release\EgoistDisplay.exe'
}
$BinaryPath = [IO.Path]::GetFullPath($BinaryPath)
if (-not (Test-Path -LiteralPath $BinaryPath)) {
    throw "Не найден собранный бинарник: $BinaryPath. Сначала выполните 'cargo build --release --workspace'."
}

$installDir = [IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA 'Programs\EgoistDisplay'))
$installedExe = Join-Path $installDir 'EgoistDisplay.exe'

# Останавливаем запущенный экземпляр перед обновлением бинарника.
$running = @(Get-Process -Name EgoistDisplay -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $installedExe })
if ($running.Count -gt 0) {
    $quit = Start-Process -FilePath $installedExe -ArgumentList '--quit' -WindowStyle Hidden -PassThru
    $null = $quit.WaitForExit(8000)
    foreach ($p in $running) {
        if (-not $p.HasExited -and -not $p.WaitForExit(3000)) {
            $p.Kill()
            $null = $p.WaitForExit(5000)
        }
    }
    Start-Sleep -Milliseconds 250
}

New-Item -ItemType Directory -Path $installDir -Force | Out-Null
Copy-Item -LiteralPath $BinaryPath -Destination $installedExe -Force

$licenseSrc = Join-Path $repoRoot 'LICENSE'
if (Test-Path -LiteralPath $licenseSrc) {
    Copy-Item -LiteralPath $licenseSrc -Destination (Join-Path $installDir 'LICENSE.txt') -Force
}

$uninstallSrc = Join-Path $PSScriptRoot 'Uninstall.ps1'
if (Test-Path -LiteralPath $uninstallSrc) {
    Copy-Item -LiteralPath $uninstallSrc -Destination (Join-Path $installDir 'Uninstall.ps1') -Force
}

# Регистрируем автозапуск текущего пользователя и снимаем возможную блокировку StartupApproved.
$runPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
if (-not (Test-Path -LiteralPath $runPath)) {
    New-Item -Path $runPath -Force | Out-Null
}
Set-ItemProperty -LiteralPath $runPath -Name 'EgoistDisplay' -Value ('"' + $installedExe + '"')
$approvedPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
if (Test-Path -LiteralPath $approvedPath) {
    Remove-ItemProperty -LiteralPath $approvedPath -Name 'EgoistDisplay' -ErrorAction SilentlyContinue
}

# Регистрируем удаление в Параметрах Windows -> Приложения.
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\EgoistDisplay'
if (-not (Test-Path -LiteralPath $uninstallKey)) {
    New-Item -Path $uninstallKey -Force | Out-Null
}
Set-ItemProperty -LiteralPath $uninstallKey -Name 'DisplayName' -Value 'Egoist Display'
Set-ItemProperty -LiteralPath $uninstallKey -Name 'DisplayVersion' -Value '1.0.0'
Set-ItemProperty -LiteralPath $uninstallKey -Name 'Publisher' -Value 'Egoist AI'
Set-ItemProperty -LiteralPath $uninstallKey -Name 'InstallLocation' -Value $installDir
Set-ItemProperty -LiteralPath $uninstallKey -Name 'DisplayIcon' -Value $installedExe
Set-ItemProperty -LiteralPath $uninstallKey -Name 'NoModify' -Value 1 -Type DWord
Set-ItemProperty -LiteralPath $uninstallKey -Name 'NoRepair' -Value 1 -Type DWord
Set-ItemProperty -LiteralPath $uninstallKey -Name 'UninstallString' -Value ("powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"" + (Join-Path $installDir 'Uninstall.ps1') + "`"")

# Ярлык в меню Пуск.
$startMenuDir = Join-Path ([Environment]::GetFolderPath('Programs')) 'Egoist Display'
New-Item -ItemType Directory -Path $startMenuDir -Force | Out-Null
$wsh = New-Object -ComObject WScript.Shell
$shortcut = $wsh.CreateShortcut((Join-Path $startMenuDir 'Egoist Display.lnk'))
$shortcut.TargetPath = $installedExe
$shortcut.WorkingDirectory = $installDir
$shortcut.Description = 'Управление яркостью мониторов по DDC/CI'
$shortcut.Save()

Write-Host "Установлено в $installDir"
