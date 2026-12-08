# Installs RadClip with the given installer and checks it, then updates it the way the updater does
# and uninstalls it. For CI's Build workflow, on a clean machine: it really installs RadClip for the
# current user, so don't run it on your own PC. Exits non-zero if any check fails.
param([Parameter(Mandatory)][string]$Installer)
$ErrorActionPreference = 'Stop'

$app = Join-Path $env:LOCALAPPDATA 'Programs\RadClip'
$exe = Join-Path $app 'RadClip.exe'
$data = Join-Path $env:LOCALAPPDATA 'RadClip'
$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\RadClip.lnk'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\RadClip_is1'
$exts = 'mp4', 'm4v', 'mkv', 'webm', 'mov', 'ogv'
$script:fails = 0

function Check([string]$name, [bool]$ok) {
    if ($ok) { Write-Host "ok    $name" } else { Write-Host "FAIL  $name"; $script:fails++ }
}

# waits up to $secs for $cond to be true
function Wait-Until([scriptblock]$cond, [int]$secs = 20) {
    $t = [Diagnostics.Stopwatch]::StartNew()
    while (-not (& $cond)) {
        if ($t.Elapsed.TotalSeconds -gt $secs) { return $false }
        Start-Sleep -Milliseconds 250
    }
    $true
}

function Get-RadClip { @(Get-Process RadClip -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) }

function Get-Value([string]$key, [string]$name) {
    (Get-ItemProperty -Path $key -Name $name -ErrorAction SilentlyContinue).$name
}

# the updater's arguments (src/update.rs). Start-Process -Wait would also wait for the RadClip the
# installer starts, so this waits for the installer alone
function Install-RadClip([string]$what) {
    $p = Start-Process $Installer -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -PassThru
    $null = $p.Handle  # keeps the exit code readable after it exits
    $done = $p.WaitForExit(180000)
    Check "$what finishes" $done
    Check "$what exits with 0 (got $($p.ExitCode))" ($done -and $p.ExitCode -eq 0)
}

Write-Host "=== install"
Install-RadClip 'install'
foreach ($f in 'RadClip.exe', 'radclip-av.dll', 'ffmpeg.exe', 'LICENSE.txt', 'THIRD-PARTY-NOTICES.txt', 'COPYING.GPLv3.txt', 'COPYING.LGPLv2.1.txt', 'unins000.exe') {
    Check "installed $f" (Test-Path (Join-Path $app $f))
}
Check 'Start menu shortcut' (Test-Path $shortcut)
Check 'in Apps (uninstall entry)' ((Get-Value $uninstallKey 'DisplayName') -eq 'RadClip')
$open = "`"$exe`" `"%1`""
Check 'opens videos with RadClip' ((Get-Value 'HKCU:\Software\Classes\RadClip.Video\shell\open\command' '(default)') -eq $open)
Check 'in Default apps' ((Get-Value 'HKCU:\Software\RegisteredApplications' 'RadClip') -eq 'Software\RadClip\Capabilities')
foreach ($e in $exts) {
    Check "in .$e's Open with list" ($null -ne (Get-Value "HKCU:\Software\Classes\.$e\OpenWithProgids" 'RadClip.Video'))
    Check ".$e in Default apps" ((Get-Value 'HKCU:\Software\RadClip\Capabilities\FileAssociations' ".$e") -eq 'RadClip.Video')
}
& (Join-Path $app 'ffmpeg.exe') -hide_banner -version | Out-Null
Check 'the installed ffmpeg runs' ($LASTEXITCODE -eq 0)

Write-Host "=== RadClip starts after installing"
Check 'RadClip is running' (Wait-Until { (Get-RadClip).Count -gt 0 })
Start-Sleep -Seconds 3
$first = Get-RadClip
Check 'and still running 3 s later' ($first.Count -eq 1)

Write-Host "=== update over the running app, as the updater does"
Install-RadClip 'update'
Check 'the old RadClip was closed' (Wait-Until { $first | ForEach-Object { $_.Refresh() }; @($first | Where-Object { -not $_.HasExited }).Count -eq 0 })
Check 'the new RadClip is running' (Wait-Until { @(Get-RadClip | Where-Object { $first.Id -notcontains $_.Id }).Count -gt 0 })
Check 'still one uninstall entry' (@(Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall' | Where-Object { $_.PSChildName -like 'RadClip*' }).Count -eq 1)

Write-Host "=== uninstall"
Get-RadClip | Stop-Process -Force
$null = Wait-Until { (Get-RadClip).Count -eq 0 }
# what RadClip leaves in its data folder: settings and thumbnails go, crash logs stay
New-Item -ItemType Directory -Force (Join-Path $data 'thumbs'), (Join-Path $data 'crashes') | Out-Null
Set-Content (Join-Path $data 'settings.json') '{}'
Set-Content (Join-Path $data 'thumbs\a.jpg') 'x'
Set-Content (Join-Path $data 'crashes\a.txt') 'x'
# the uninstaller copies itself to the temp folder and runs from there, so wait for what it removes
Start-Process (Join-Path $app 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'
Check 'the install folder is gone' (Wait-Until { -not (Test-Path $app) } 60)
Check 'the uninstall entry is gone' (Wait-Until { -not (Test-Path $uninstallKey) } 30)
Check 'the shortcut is gone' (-not (Test-Path $shortcut))
Check 'RadClip.Video is gone' (-not (Test-Path 'HKCU:\Software\Classes\RadClip.Video'))
Check 'Applications\RadClip.exe is gone' (-not (Test-Path 'HKCU:\Software\Classes\Applications\RadClip.exe'))
Check 'out of Default apps' ($null -eq (Get-Value 'HKCU:\Software\RegisteredApplications' 'RadClip'))
Check 'Software\RadClip is gone' (-not (Test-Path 'HKCU:\Software\RadClip'))
foreach ($e in $exts) {
    Check "out of .$e's Open with list" ($null -eq (Get-Value "HKCU:\Software\Classes\.$e\OpenWithProgids" 'RadClip.Video'))
}
Check 'settings deleted' (-not (Test-Path (Join-Path $data 'settings.json')))
Check 'thumbnails deleted' (-not (Test-Path (Join-Path $data 'thumbs')))
Check 'crash logs kept' (Test-Path (Join-Path $data 'crashes\a.txt'))

Write-Host ''
if ($script:fails -gt 0) { Write-Host "$($script:fails) check(s) failed"; exit 1 }
Write-Host 'all checks passed'
