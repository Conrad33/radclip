# Measures how long two RadClip builds take to show a video, from outside the app: it starts each in
# turn and watches the screen until the magenta test video appears in the window. For changes CI can't
# judge, like starting on a real graphics card. Starts RadClip again and again, so not while you're
# using the PC.
#
#   ./tools/measure-startup.ps1 -Old C:\main\radclip.exe -New target\release\radclip.exe
#
# Each exe needs radclip-av.dll next to it. Close any RadClip first: a running copy is handed the video.
param(
    [Parameter(Mandatory)] [string]$Old,
    [Parameter(Mandatory)] [string]$New,
    [string]$Video = "$PSScriptRoot\..\test\media\magenta.mp4",
    [int]$Runs = 10
)
$ErrorActionPreference = 'Stop'
$Video = (Resolve-Path $Video).Path
Add-Type -TypeDefinition @"
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;
public static class Startup {
  [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
  [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
  [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc, int x, int y);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr p);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  delegate bool EnumProc(IntPtr h, IntPtr p);
  public struct RECT { public int L, T, R, B; }
  // the process's biggest visible window
  static IntPtr Find(int pid) {
    IntPtr best = IntPtr.Zero; int area = 0;
    EnumWindows((h, p) => {
      uint wp; GetWindowThreadProcessId(h, out wp);
      if (wp == pid && IsWindowVisible(h)) {
        RECT r; GetWindowRect(h, out r);
        int a = (r.R - r.L) * (r.B - r.T);
        if (a > area) { area = a; best = h; }
      }
      return true;
    }, IntPtr.Zero);
    return best;
  }
  // ms from starting the exe until two points in its window show magenta; -1 if not within 8 s
  public static double Run(string exe, string video) {
    var sw = Stopwatch.StartNew();
    var p = Process.Start(new ProcessStartInfo(exe, "\"" + video + "\"") { UseShellExecute = false });
    IntPtr dc = GetDC(IntPtr.Zero);
    double hit = -1;
    try {
      while (sw.ElapsedMilliseconds < 8000) {
        IntPtr h = Find(p.Id);
        if (h != IntPtr.Zero) {
          RECT r; GetWindowRect(h, out r);
          int cx = (r.L + r.R) / 2, cy = (r.T + r.B) / 2;
          if (Magenta(GetPixel(dc, cx, cy - 40)) && Magenta(GetPixel(dc, cx - 60, cy - 40))) { hit = sw.Elapsed.TotalMilliseconds; break; }
        }
        Thread.Sleep(1);
      }
    } finally { ReleaseDC(IntPtr.Zero, dc); }
    try { p.CloseMainWindow(); if (!p.WaitForExit(3000)) p.Kill(); p.WaitForExit(); } catch {}
    return hit;
  }
  static bool Magenta(uint c) {
    int r = (int)(c & 0xff), g = (int)((c >> 8) & 0xff), b = (int)((c >> 16) & 0xff);
    return r > 200 && g < 70 && b > 200;
  }
}
"@
$times = @{ old = @(); new = @() }
# the first start of each only warms up the disk cache
foreach ($i in 0..$Runs) {
    foreach ($k in 'old', 'new') {
        $t = [Startup]::Run($(if ($k -eq 'old') { $Old } else { $New }), $Video)
        "{0} {1}: {2:N0} ms" -f $k, $i, $t
        if ($i -gt 0 -and $t -ge 0) { $times[$k] += $t }
        Start-Sleep -Milliseconds 1500
    }
}
foreach ($k in 'old', 'new') {
    $s = $times[$k] | Sort-Object
    if ($s.Count) { "{0}: median {1:N0} ms, fastest {2:N0}, slowest {3:N0}" -f $k, $s[[int][math]::Floor($s.Count / 2)], $s[0], $s[-1] }
}
