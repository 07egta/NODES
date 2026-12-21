# Build-candidate verification only; the normal application needs no PowerShell.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Evidence,
    [switch]$SkipGui
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'Use only on a disposable Windows Actions runner.'
}
$Exe = (Resolve-Path -LiteralPath $Exe).Path
if (Test-Path -LiteralPath $Evidence) { throw 'Evidence directory must be new.' }
$null = New-Item -ItemType Directory -Path $Evidence
$Evidence = (Resolve-Path -LiteralPath $Evidence).Path
$profile = Join-Path $Evidence '日本語 ユーザー設定'
$data = Join-Path $profile 'NODES'
$null = New-Item -ItemType Directory -Path $data
$settings = Join-Path $data 'settings.txt'
$recovery = Join-Path $data 'recovery.morph'
$favorites = Join-Path $data 'favorites.json'
$oldProfile = $env:LOCALAPPDATA

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}
function Invoke-Nodes([string[]]$Arguments, [int]$TimeoutMs) {
    $process = Start-Process -FilePath $Exe -ArgumentList $Arguments -WorkingDirectory $Evidence -PassThru
    try {
        if (-not $process.WaitForExit($TimeoutMs)) {
            if (-not $process.HasExited) {
                $process.Kill($true)
                $process.WaitForExit()
            }
            throw "NODES process timed out: $Arguments"
        }
        return $process.ExitCode
    } finally {
        $process.Dispose()
    }
}

try {
    # All settings and reports belong to an isolated, disposable profile.
    # No installed user's existing settings, projects or registry are changed.
    $env:LOCALAPPDATA = $profile
    Assert-True ((Invoke-Nodes @('--reset-settings') 15000) -eq 0) 'Missing settings reset failed'
    Assert-True (@(Get-ChildItem -LiteralPath $data -Force).Count -eq 0) 'Missing settings created data'

    [IO.File]::WriteAllBytes($settings, [byte[]]@(255, 254, 128, 0))
    [IO.File]::WriteAllText($recovery, 'project sentinel')
    [IO.File]::WriteAllText($favorites, 'favorites sentinel')
    $corruptHash = (Get-FileHash -LiteralPath $settings).Hash
    $recoveryHash = (Get-FileHash -LiteralPath $recovery).Hash
    $favoritesHash = (Get-FileHash -LiteralPath $favorites).Hash
    Assert-True ((Invoke-Nodes @('--reset-settings') 15000) -eq 0) 'Corrupt settings reset failed'
    Assert-True (-not (Test-Path -LiteralPath $settings)) 'Settings were not reset'
    $backups = @(Get-ChildItem -LiteralPath $data -Directory -Filter 'settings-backup-*')
    Assert-True ($backups.Count -eq 1) 'Expected one backup'
    $backup = Join-Path $backups[0].FullName 'settings.txt'
    Assert-True ((Get-FileHash -LiteralPath $backup).Hash -ceq $corruptHash) 'Corrupt bytes changed'

    [IO.File]::WriteAllText($settings, 'theme=dark')
    $validHash = (Get-FileHash -LiteralPath $settings).Hash
    Assert-True ((Invoke-Nodes @('--reset-settings') 15000) -eq 0) 'Second reset failed'
    $backups = @(Get-ChildItem -LiteralPath $data -Directory -Filter 'settings-backup-*')
    Assert-True ($backups.Count -eq 2) 'Backup was overwritten'
    $hashes = @($backups | ForEach-Object { (Get-FileHash -LiteralPath (Join-Path $_.FullName 'settings.txt')).Hash })
    Assert-True ($hashes -contains $corruptHash -and $hashes -contains $validHash) 'Backup hashes differ'
    Assert-True ((Get-FileHash -LiteralPath $recovery).Hash -ceq $recoveryHash) 'Recovery project changed'
    Assert-True ((Get-FileHash -LiteralPath $favorites).Hash -ceq $favoritesHash) 'Favorites changed'

    # A wrong filesystem object must produce failure, not destructive cleanup.
    $null = New-Item -ItemType Directory -Path $settings
    $sentinel = Join-Path $settings 'keep.txt'
    [IO.File]::WriteAllText($sentinel, 'keep')
    Assert-True ((Invoke-Nodes @('--reset-settings') 15000) -eq 1) 'Non-file settings should fail'
    Assert-True ([IO.File]::ReadAllText($sentinel) -ceq 'keep') 'Non-file settings data changed'
    Assert-True (Test-Path -LiteralPath (Join-Path $data 'startup-error.log') -PathType Leaf) 'No diagnostic log'

    # Hosted Windows Server may not have a usable interactive GPU/desktop.
    # The executable/loader/reset checks above are mandatory; a GUI failure
    # is recorded as such, not substituted with a CLI success.
    $guiPassed = $false
    $guiStatus = 'not attempted (installed candidate)'
    if (-not $SkipGui) {
        $report = Join-Path $Evidence '新規 起動レポート'
        try {
            $exitCode = Invoke-Nodes @('--startup-check', ('"{0}"' -f $report)) 75000
            $summaryPath = Join-Path $report 'summary.txt'
            if (Test-Path -LiteralPath $summaryPath -PathType Leaf) {
                $summary = Get-Content -LiteralPath $summaryPath -Raw -Encoding UTF8
                $guiPassed = $exitCode -eq 0 -and $summary -match '(?m)^recommended mode: (preferred|software)\s*$'
            }
            $guiStatus = "exit=$exitCode; rendered-frame probe passed=$guiPassed"
        } catch {
            $guiStatus = "probe could not complete: $_"
        }
        if (-not $guiPassed) {
            Write-Warning "Hosted desktop GUI startup NOT verified: $guiStatus"
        }
    }
    @{
        loader_and_settings_passed = $true
        unicode_profile_path_tested = $true
        invalid_utf8_preserved = $true
        wrong_object_preserved = $true
        gui_attempted = (-not $SkipGui.IsPresent)
        gui_rendered_frame_verified = $guiPassed
        gui_status = $guiStatus
        windows_11_physical_verified = $false
        intel_arc_verified = $false
        non_admin_acl_verified = $false
        high_dpi_verified = $false
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Evidence 'startup-smoke.json') -Encoding UTF8
} finally {
    $env:LOCALAPPDATA = $oldProfile
}
