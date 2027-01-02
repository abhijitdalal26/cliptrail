<#
.SYNOPSIS
Measure a running ClipTrail and its WebView2 descendants without reading user content.
.EXAMPLE
pwsh -NoProfile -File tools/measure-windows.ps1 -Seconds 60
.EXAMPLE
Run with -WaitForStartup before starting a fresh dashboard in another terminal.
Startup measures process creation to a visible ClipTrail dashboard.
For tray launches use -WaitForStartup -Tray to time the watcher and hidden
dashboard instead. Neither metric measures first paint or UI interactivity.
#>
[CmdletBinding(DefaultParameterSetName = 'Running')]
param(
    [Parameter(ParameterSetName = 'Running')]
    [ValidateRange(1, 2147483647)][int]$RootProcessId,
    [Parameter(ParameterSetName = 'Startup', Mandatory)][switch]$WaitForStartup,
    [Parameter(ParameterSetName = 'Startup')][switch]$Tray,
    [ValidateRange(1, 3600)][int]$Seconds = 60,
    [ValidateRange(1, 60)][int]$IntervalSeconds = 5
)

$ErrorActionPreference = 'Stop'
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
$query = "SELECT Name,ProcessId,ParentProcessId,CreationDate,KernelModeTime,UserModeTime,WorkingSetSize,PrivatePageCount FROM Win32_Process WHERE SessionId=$session AND (Name='cliptrail.exe' OR Name='msedgewebview2.exe')"

function Get-ClipTrailSample {
    $rows = Get-CimInstance -Query $query
    $roots = @($rows | Where-Object {
        $_.Name -eq 'cliptrail.exe' -and (!$RootProcessId -or $_.ProcessId -eq $RootProcessId)
    })
    if ($roots.Count -ne 1) {
        throw 'Expected one running ClipTrail. For multiple instances specify -RootProcessId.'
    }
    $tree = @{}
    $root = $roots[0]
    $tree[[int]$root.ProcessId] = $root
    # Check creation order to avoid attributing orphaned WebViews to a reused PID.
    do {
        $before = $tree.Count
        foreach ($row in $rows) {
            $parent = $tree[[int]$row.ParentProcessId]
            if ($row.Name -eq 'msedgewebview2.exe' -and $parent -and $row.CreationDate -ge $parent.CreationDate) {
                $tree[[int]$row.ProcessId] = $row
            }
        }
    } while ($tree.Count -gt $before)
    return $tree
}

if (-not ('ClipTrailProbe' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ClipTrailProbe {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    private static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", EntryPoint="GetWindowLongPtrW")]
    private static extern IntPtr GetWindowLongPtr(IntPtr window, int index);
    public static IntPtr Dashboard(int pid, bool visible) {
        IntPtr h=IntPtr.Zero;
        uint owner;
        while ((h=FindWindowEx(IntPtr.Zero,h,null,"ClipTrail"))!=IntPtr.Zero) {
            GetWindowThreadProcessId(h,out owner);
            if (owner==pid && (!visible || IsWindowVisible(h))) return h;
        }
        return IntPtr.Zero;
    }
    public static bool Watcher(int pid) {
        IntPtr h=IntPtr.Zero;
        uint owner;
        while ((h=FindWindowEx(new IntPtr(-3),h,"ClipTrailMessageWindow",null))!=IntPtr.Zero) {
            GetWindowThreadProcessId(h,out owner);
            if (owner==pid && GetWindowLongPtr(h,-21)!=IntPtr.Zero) return true;
        }
        return false;
    }
}
'@
}

$startupMs = $null
if ($WaitForStartup) {
    $armed = [DateTime]::UtcNow
    $timeout = [Diagnostics.Stopwatch]::StartNew()
    do {
        $apps = @(Get-Process -Name cliptrail -ErrorAction SilentlyContinue | Where-Object {
            $_.SessionId -eq $session -and $_.StartTime.ToUniversalTime() -ge $armed
        })
        # MainWindowHandle can point at Tauri's single-instance helper.
        if ($apps.Count -eq 1 -and
            [ClipTrailProbe]::Dashboard($apps[0].Id, !$Tray) -ne [IntPtr]::Zero -and
            (!$Tray -or [ClipTrailProbe]::Watcher($apps[0].Id))) {
            $RootProcessId = $apps[0].Id
            $startupMs = [Math]::Round(([DateTime]::UtcNow - $apps[0].StartTime.ToUniversalTime()).TotalMilliseconds)
            break
        }
        Start-Sleep -Milliseconds 50
    } while ($timeout.Elapsed.TotalSeconds -lt 60)
    if ($null -eq $startupMs) { throw 'No new ClipTrail reached the requested startup state within 60 seconds.' }
}

$previous = Get-ClipTrailSample
if (!$RootProcessId) {
    $RootProcessId = [int]($previous.Values | Where-Object Name -eq 'cliptrail.exe').ProcessId
}
$watch = [Diagnostics.Stopwatch]::StartNew()
$cpuTicks = 0.0
$exits = 0
$peakRss = ($previous.Values | Measure-Object WorkingSetSize -Sum).Sum
do {
    $delay = [Math]::Min($IntervalSeconds * 1000.0, $Seconds * 1000.0 - $watch.Elapsed.TotalMilliseconds)
    if ($delay -gt 0) { Start-Sleep -Milliseconds ([Math]::Ceiling($delay)) }
    $current = Get-ClipTrailSample
    if ($current[$RootProcessId].CreationDate -ne $previous[$RootProcessId].CreationDate) {
        throw 'ClipTrail restarted during measurement.'
    }
    foreach ($id in $previous.Keys) {
        if ($current[$id].CreationDate -ne $previous[$id].CreationDate) {
            $exits++
            continue
        }
        $cpuTicks += ($current[$id].UserModeTime + $current[$id].KernelModeTime) -
                     ($previous[$id].UserModeTime + $previous[$id].KernelModeTime)
    }
    $rss = ($current.Values | Measure-Object WorkingSetSize -Sum).Sum
    $peakRss = [Math]::Max([double]$peakRss, [double]$rss)
    $previous = $current
} while ($watch.Elapsed.TotalSeconds -lt $Seconds)

# CPU counts only matched process lifetimes. Churn makes the result a lower bound.
# Summed working sets include shared pages. Private commit need not be resident.
$elapsed = $watch.Elapsed.TotalSeconds
$oneCorePercent = 100 * $cpuTicks / [TimeSpan]::TicksPerSecond / $elapsed
[pscustomobject]@{
    ObservedWindowMs = if (!$Tray) { $startupMs }
    TrayStartupMs = if ($Tray) { $startupMs }
    WatcherWindow = [ClipTrailProbe]::Watcher($RootProcessId)
    ElapsedSeconds = [Math]::Round($elapsed, 2)
    CpuPercent = [Math]::Round($oneCorePercent / [Environment]::ProcessorCount, 3)
    CpuOneCorePercent = [Math]::Round($oneCorePercent, 3)
    RssMiB = [Math]::Round($rss / 1MB, 2)
    PeakSampledRssMiB = [Math]::Round($peakRss / 1MB, 2)
    PrivateCommitMiB = [Math]::Round(($current.Values | Measure-Object PrivatePageCount -Sum).Sum / 1MB, 2)
    WebViews = $current.Count - 1
    ExitedWebViews = $exits
}
