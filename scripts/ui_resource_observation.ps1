param(
    [int]$Cycles = 40,
    [int]$PauseMilliseconds = 40,
    [string]$Output = "$env:RUNNER_TEMP/ui-resource-observation.json"
)
$ErrorActionPreference = 'Stop'
if ($Cycles -lt 2 -or $Cycles -gt 1000) { throw "Cycles must be between 2 and 1000" }
$source = (git rev-parse HEAD).Trim()
if ($LASTEXITCODE -ne 0 -or $source -notmatch '^[0-9a-f]{40}$') { throw "Cannot resolve source SHA" }
$exe = Join-Path $env:SystemRoot 'System32/notepad.exe'
if (!(Test-Path -LiteralPath $exe)) { throw "Windows UI host missing" }
$samples = @()
for ($index = 0; $index -lt $Cycles; $index++) {
    $process = Start-Process -FilePath $exe -PassThru
    try {
        Start-Sleep -Milliseconds $PauseMilliseconds
        $process.Refresh()
        if ($process.HasExited) { throw "UI host exited unexpectedly" }
        $samples += [pscustomobject]@{
            cycle = $index
            private_bytes = [long]$process.PrivateMemorySize64
            working_set_bytes = [long]$process.WorkingSet64
            handle_count = [int]$process.HandleCount
        }
    }
    finally {
        if (!$process.HasExited) {
            $process.Kill()
            $process.WaitForExit()
        }
        $process.Dispose()
    }
}
$first = $samples[0]
$last = $samples[-1]
$report = [ordered]@{
    source_sha = $source
    host = 'notepad.exe'
    provenance = 'Windows process observation, NOT NODES in-process UI'
    limitations = 'Separate short-lived processes; cannot establish NODES UI leakage, graphics handles or memory plateau. No GUI interaction or 24h soak.'
    cycles = $Cycles
    private_bytes_first = $first.private_bytes
    private_bytes_last = $last.private_bytes
    handle_count_first = $first.handle_count
    handle_count_last = $last.handle_count
    samples = $samples
}
$report | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Output -Encoding utf8
Write-Host "Recorded Windows host observations for SHA $source ($Cycles cycles)."
