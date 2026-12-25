# Read-only native UI Automation evidence from an explicitly selected NODES process.
# Run on an interactive Windows desktop, with a disposable project/profile.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateRange(1, 2147483647)][int]$ProcessId,
    [Parameter(Mandatory)][ValidateSet('add', 'wire', 'value', 'error', 'save')][string]$Stage,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{40}$')][string]$SourceSha,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [ValidateRange(0, 30)][int]$DelaySeconds = 5,
    [ValidateRange(2, 10000)][int]$MaxNodes = 5000,
    [ValidateRange(1, 64)][int]$MaxDepth = 32
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Limit-Text([string]$Text) {
    if ($Text.Length -gt 4096) {
        throw 'UIA text exceeded the evidence limit; capture aborted.'
    }
    return $Text
}

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$outputPath = (Resolve-Path -LiteralPath $OutputDirectory).ProviderPath
if (-not [IO.Directory]::Exists($outputPath)) {
    throw 'OutputDirectory must be an existing dedicated evidence directory.'
}
$stageName = $Stage.ToLowerInvariant()
$target = Join-Path $outputPath ($stageName + '.json')
if (Test-Path -LiteralPath $target) {
    throw 'Evidence already exists; use a new directory, not an overwrite.'
}
Write-Host "Switch focus to the requested NODES3D control now ($DelaySeconds seconds)."
Start-Sleep -Seconds $DelaySeconds

$process = Get-Process -Id $ProcessId
$process.Refresh()
if ($process.ProcessName -inotin @('NODES3D', 'NODES') -or $process.MainWindowHandle -eq [IntPtr]::Zero) {
    throw 'Select the PID of a running NODES3D desktop window.'
}
$exe = $process.Path
if (-not $exe) { throw 'Cannot determine the executable path.' }
$exeHash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
$startUtc = $process.StartTime.ToUniversalTime().ToString('o')
$capturedUtc = [DateTime]::UtcNow.ToString('o')
$root = [System.Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
if ($null -eq $root) { throw 'No UIA root for the selected window.' }
$focused = [System.Windows.Automation.AutomationElement]::FocusedElement
if ($null -eq $focused -or $focused.Current.ProcessId -ne $ProcessId) {
    throw 'Focus is outside the selected NODES process.'
}
$focusId = $focused.GetRuntimeId() -join ','
if (-not $focusId) { throw 'Focused element has no runtime identity.' }
$walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
$queue = [System.Collections.Generic.Queue[object]]::new()
$rows = [System.Collections.Generic.List[object]]::new()
$queue.Enqueue([pscustomobject]@{ element = $root; parent = $null; depth = 0 })
$truncated = $false

while ($queue.Count -gt 0) {
    $entry = $queue.Dequeue()
    $element = $entry.element
    $current = $element.Current
    if ($current.ProcessId -ne $ProcessId) {
        throw 'UIA crossed the selected process boundary; capture aborted.'
    }

    if ($current.IsPassword) { throw 'Password field found; use a disposable project.' }
    $value = $null
    $pattern = $null
    if ($element.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
        $value = Limit-Text $pattern.Current.Value
    } elseif ($element.TryGetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern, [ref]$pattern)) {
        $value = $pattern.Current.Value.ToString('R', [Globalization.CultureInfo]::InvariantCulture)
    }
    $index = $rows.Count
    $rows.Add([pscustomobject]@{
        parent = $entry.parent
        process_id = $current.ProcessId
        runtime_id = Limit-Text ($element.GetRuntimeId() -join ',')
        automation_id = Limit-Text $current.AutomationId
        control_type = [string]$current.ControlType.ProgrammaticName
        name = Limit-Text $current.Name
        help_text = Limit-Text $current.HelpText
        value = $value
        is_enabled = [bool]$current.IsEnabled
        is_offscreen = [bool]$current.IsOffscreen
        is_keyboard_focusable = [bool]$current.IsKeyboardFocusable
        has_keyboard_focus = [bool]$current.HasKeyboardFocus
    })

    $child = $walker.GetFirstChild($element)
    while ($null -ne $child) {
        if ($entry.depth -ge $MaxDepth -or ($rows.Count + $queue.Count) -ge $MaxNodes) {
            $truncated = $true
            break
        }
        $queue.Enqueue([pscustomobject]@{ element = $child; parent = $index; depth = ($entry.depth + 1) })
        $child = $walker.GetNextSibling($child)
    }
}
# A moving focus cannot produce a consistent snapshot.
$focusedAfter = [System.Windows.Automation.AutomationElement]::FocusedElement
if ($null -eq $focusedAfter -or $focusedAfter.Current.ProcessId -ne $ProcessId -or ($focusedAfter.GetRuntimeId() -join ',') -cne $focusId) {
    throw 'Keyboard focus changed during capture.'
}
# Reject a PID that vanished/restarted during traversal.
$process.Refresh()
if ($process.HasExited -or $process.StartTime.ToUniversalTime().ToString('o') -cne $startUtc) {
    throw 'Process changed during capture.'
}
$report = [pscustomobject]@{
    schema = 1
    stage = $stageName
    source_sha = $SourceSha.ToLowerInvariant()
    exe_sha256 = $exeHash
    process_id = $ProcessId
    process_start_utc = $startUtc
    captured_utc = $capturedUtc
    focused_runtime_id = $focusId
    truncated = $truncated
    nodes = $rows.ToArray()
}
# CreateNew, UTF-8 without BOM: never destroy existing evidence, even on a race.
$stream = [IO.File]::Open($target, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
try {
    $writer = [IO.StreamWriter]::new($stream, [Text.UTF8Encoding]::new($false))
    try { $writer.WriteLine(($report | ConvertTo-Json -Depth 8)) }
    finally { $writer.Dispose() }
} finally { $stream.Dispose() }

Write-Host "Captured $($rows.Count) UIA elements: $target"
if ($truncated -or $rows.Count -le 1) {
    throw 'Incomplete or root-only UIA tree. Evidence was saved; this is NOT a pass.'
}
