# Checks how long RadClip takes to show a video's first frame, from the times it logs in startup.txt.
# CI runs it on every build; it works on any PC, but starts RadClip again and again, so not while
# you're using it.
#
#   -New exe -Old exe    starts the two in turn and fails if New is clearly slower than Old: its median
#                        over -Runs starts is more than 15 ms and more than 15% above Old's
#   -New exe -Before ms  fails unless every start shows the early picture (the one painted before the
#                        graphics device is ready) and the interface over it within that many ms; set
#                        RADCLIP_SLOW_GPU_MS to make the device slower than that
param(
    [Parameter(Mandatory)] [string]$New,
    [string]$Old,
    [int]$Before,
    [string]$Video = "$PSScriptRoot\..\test\media\alpha.mp4",
    [int]$Runs = 7
)
$ErrorActionPreference = 'Stop'
$log = "$env:LOCALAPPDATA\RadClip\startup.txt"
$Video = (Resolve-Path $Video).Path

# Starts the exe with the video, waits for its startup line, closes it. Returns the line.
function Start-Once([string]$exe) {
    $was = if (Test-Path $log) { (Get-Item $log).LastWriteTimeUtc } else { [datetime]::MinValue }
    $p = Start-Process $exe "`"$Video`"" -PassThru
    $t = [Diagnostics.Stopwatch]::StartNew()
    try {
        while (-not ((Test-Path $log) -and (Get-Item $log).LastWriteTimeUtc -gt $was)) {
            if ($p.HasExited) { throw "$exe closed by itself" }
            if ($t.Elapsed.TotalSeconds -gt 20) { throw "$exe didn't show the first frame" }
            Start-Sleep -Milliseconds 50
        }
        # written off RadClip's main thread: wait until it can be read whole
        Start-Sleep -Milliseconds 100
        return (Get-Content $log -TotalCount 1)
    } finally {
        # the next start mustn't find this one still running, or it hands the video over to it
        Stop-Process $p -ErrorAction SilentlyContinue
        $p.WaitForExit(10000) | Out-Null
        Start-Sleep -Milliseconds 300
    }
}

function Get-Ms([string]$line) { [double]($line -split ' ')[0] }
function Get-Median([double[]]$v) { $s = $v | Sort-Object; $s[[int][math]::Floor($s.Count / 2)] }

if ($Old) {
    $times = @{ new = @(); old = @() }
    # the first start of each only warms up the disk cache
    foreach ($i in 0..$Runs) {
        foreach ($k in 'old', 'new') {
            $line = Start-Once $(if ($k -eq 'old') { $Old } else { $New })
            "$k $i`: $line"
            if ($i -gt 0) { $times[$k] += Get-Ms $line }
        }
    }
    $o, $n = (Get-Median $times.old), (Get-Median $times.new)
    "median: main $o ms, this build $n ms"
    if ($n -gt $o + 15 -and $n -gt $o * 1.15) { throw "Starting is slower than on main: $n ms against $o ms" }
} elseif ($Before) {
    foreach ($i in 1..$Runs) {
        $line = Start-Once $New
        "$i`: $line"
        if ($line -notmatch 'early picture') { throw "The early picture wasn't made" }
        if ((Get-Ms $line) -ge $Before) { throw "The first frame took $(Get-Ms $line) ms, not under $Before" }
        # the interface is drawn on the CPU over the early picture (first.rs), so it comes before the device too
        if ($line -notmatch 'interface (\d+)' -or [int]$matches[1] -ge $Before) { throw "The interface didn't show before the graphics device was ready" }
    }
} else {
    throw 'Give -Old to compare with, or -Before'
}
