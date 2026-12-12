#Requires -Version 5.1
<#
.SYNOPSIS
  Independent, stock-binary NODES startup observation on an interactive Windows desktop.
.DESCRIPTION
  Records process creation, first visible top-level NODES window, and a screenshot
  proxy where available. It does NOT assert input readiness, display presentation,
  or an OS-cold cache. No product source/instrumentation is changed.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][string]$Output,
    [ValidateSet('warm','cold')][string]$Mode = 'warm',
    [ValidateRange(1,100)][int]$Count = 1,
    [ValidateRange(1,120)][int]$TimeoutSeconds = 30,
    [string]$BootId = '',
    [string]$SourceSha = '',
    [switch]$SelfTest
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# High-resolution monotonic elapsed time and OS process creation are sampled
# by the parent. CreateProcess/startup loader work is included from parent Start().
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class NodesStartupWindow {
    public delegate bool Enumerate(IntPtr hwnd, IntPtr param);
    [DllImport("user32.dll")] public static extern bool EnumWindows(Enumerate callback, IntPtr param);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr hwnd, System.Text.StringBuilder text, int count);
    public static bool HasVisibleWindow(int expectedPid) {
        bool found = false;
        EnumWindows((hwnd,param) => {
            uint pid;
            GetWindowThreadProcessId(hwnd, out pid);
            if (pid == (uint)expectedPid && IsWindowVisible(hwnd)) {
                var text = new System.Text.StringBuilder(256);
                GetWindowText(hwnd, text, text.Capacity);
                if (text.ToString().StartsWith("NODES", StringComparison.Ordinal)) {
                    found = true;
                    return false;
                }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
'@ -ErrorAction Stop

function Assert-Result([object]$r) {
    if ($null -eq $r.process_start_ms -or $r.process_start_ms -lt 0) {
        throw 'Invalid process start timestamp'
    }
    if ($null -ne $r.window_visible_ms -and $r.window_visible_ms -lt $r.process_start_ms) {
        throw 'Window timestamp precedes process start'
    }
    if ($r.status -eq 'window-visible' -and $null -eq $r.window_visible_ms) {
        throw 'Visibility reported without a measured window'
    }
    if ($null -ne $r.input_ready_ms) {
        throw 'Stock observer cannot certify input readiness'
    }
}
if ($SelfTest) {
    Assert-Result ([pscustomobject]@{process_start_ms=1;window_visible_ms=3;input_ready_ms=$null;status='window-visible'})
    $rejected = $false
    try {
        Assert-Result ([pscustomobject]@{process_start_ms=2;window_visible_ms=1;input_ready_ms=$null;status='window-visible'})
    } catch { $rejected = $true }
    if (-not $rejected) { throw 'Chronology negative control failed' }
    Write-Output 'Startup stock observer self-test passed'
    return
}
if (-not [Environment]::OSVersion.Platform.Equals([PlatformID]::Win32NT)) {
    throw 'Windows is required for native window enumeration'
}
if ($Mode -eq 'cold' -and ($Count -ne 1 -or [string]::IsNullOrWhiteSpace($BootId))) {
    throw 'Cold protocol requires --Count 1 and a unique --BootId after restart'
}
$binary = (Resolve-Path -LiteralPath $Exe).ProviderPath
if (-not $binary.EndsWith('.exe',[StringComparison]::OrdinalIgnoreCase)) { throw 'Expected a Windows executable' }
$dest = [IO.Path]::GetFullPath($Output)
if (Test-Path -LiteralPath $dest) { throw 'Output directory must not exist (no stale evidence)' }
[IO.Directory]::CreateDirectory($dest) | Out-Null
$hash = (Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash.ToLowerInvariant()
$results = @()
for ($i=0; $i -lt $Count; $i++) {
    $profile = Join-Path $dest ('profile-' + $i)
    [IO.Directory]::CreateDirectory($profile) | Out-Null
    $startInfo = New-Object Diagnostics.ProcessStartInfo
    $startInfo.FileName = $binary
    $startInfo.WorkingDirectory = [IO.Path]::GetDirectoryName($binary)
    $startInfo.UseShellExecute = $false
    $startInfo.EnvironmentVariables['LOCALAPPDATA'] = $profile
    $startInfo.EnvironmentVariables['XDG_DATA_HOME'] = $profile
    $process = New-Object Diagnostics.Process
    $process.StartInfo = $startInfo
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $startedUtc = [DateTime]::UtcNow.ToString('o')
    $started = $false
    $startMs = $null
    $visibleMs = $null
    $status = 'not-started'
    $errorMessage = $null
    try {
        $started = $process.Start()
        if (-not $started) { throw 'Process.Start returned false' }
        $startMs = $clock.Elapsed.TotalMilliseconds
        $status = 'timeout-or-exited'
        $deadline = [TimeSpan]::FromSeconds($TimeoutSeconds)
        while ($clock.Elapsed -lt $deadline) {
            if ($process.HasExited) { $status = 'exited-before-window'; break }
            if ([NodesStartupWindow]::HasVisibleWindow($process.Id)) {
                $visibleMs = $clock.Elapsed.TotalMilliseconds
                $status = 'window-visible'
                break
            }
            Start-Sleep -Milliseconds 10
        }
    } catch {
        $errorMessage = $_.Exception.Message
        $status = 'error'
    } finally {
        if ($started) {
            try {
                if (-not $process.HasExited) { $process.Kill() }
                $null = $process.WaitForExit(5000)
            } catch {
                $status = 'cleanup-error'
                $errorMessage = $_.Exception.Message
            }
        }
        $process.Dispose()
    }
    $sample = [pscustomobject]@{
        sample = $i + 1
        mode = $Mode
        boot_id = $(if ($Mode -eq 'cold') { $BootId } else { $null })
        started_utc = $startedUtc
        process_start_ms = $startMs
        window_visible_ms = $visibleMs
        input_ready_ms = $null
        input_ready_reason = 'Not observable by stock process/window polling'
        first_presented_frame_ms = $null
        first_presented_frame_reason = 'Window visibility is not frame presentation'
        status = $status
        error = $errorMessage
    }
    if ($null -ne $startMs) { Assert-Result $sample }
    $results += $sample
}
$envelope = [pscustomobject]@{
    schema = 1
    source_sha = $(if ($SourceSha) { $SourceSha } else { $null })
    executable_sha256 = $hash
    executable_path = $binary
    os = [Environment]::OSVersion.VersionString
    machine = [Environment]::MachineName
    mode = $Mode
    boot_id = $(if ($Mode -eq 'cold') { $BootId } else { $null })
    profile_policy = 'fresh empty LOCALAPPDATA/XDG_DATA_HOME per attempt'
    sample_interval_ms = 10
    timeout_seconds = $TimeoutSeconds
    warning = 'Visible HWND != rendered or input-ready frame. Cold is operator-labelled, not automatically cache verified.'
    samples = @($results)
}
$filename = Join-Path $dest 'startup-stock.json'
[IO.File]::WriteAllText($filename, ($envelope | ConvertTo-Json -Depth 8), [Text.UTF8Encoding]::new($false))
$ok = @($results | Where-Object { $_.status -eq 'window-visible' })
Write-Output ("Captured {0}/{1} window-visible samples; input readiness UNMEASURED; output: {2}" -f $ok.Count, $results.Count, $filename)
