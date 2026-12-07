#Requires -Version 5.1
# Disposable Windows CI only. Two archive encodings of identical source, not a real upgrade.
param([Parameter(Mandatory)][string]$Archive, [Parameter(Mandatory)][string]$Source,
      [Parameter(Mandatory)][string]$Evidence)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_OS -ne 'Windows') { throw 'CI only' }
$updater = Join-Path $PSScriptRoot 'windows-portable-update.ps1'
$root = Join-Path $env:RUNNER_TEMP ('NODES update ' + [char]0x65e5 + [char]0x672c + ' ' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $root | Out-Null
New-Item -ItemType Directory -Path $Evidence | Out-Null
$sentinel = Join-Path $root 'project.morph'
Set-Content -LiteralPath $sentinel -Value 'must survive' -Encoding UTF8
$sentinelHash = (Get-FileHash -LiteralPath $sentinel).Hash
$sourceZip = (Resolve-Path -LiteralPath $Archive).Path
$initialHash = (Get-FileHash -LiteralPath $sourceZip).Hash
function Expect-Failure([scriptblock]$Call, [string]$Pattern) {
    $failed = $false
    try { & $Call | Out-Null } catch {
        if ($Pattern -and $_.Exception.Message -notlike $Pattern) { throw }
        $failed = $true
    }
    if (-not $failed) { throw 'Expected rejection did not happen' }
}
function Repack([string]$Destination, [bool]$Tamper, [bool]$Traversal, [string]$GuiReplacement,
                [switch]$MissingImports, [switch]$AlternateTimestamp) {
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archiveIn = [IO.Compression.ZipFile]::OpenRead($sourceZip)
    try {
        if ($GuiReplacement -or $MissingImports) {
            $reader = [IO.StreamReader]::new($archiveIn.GetEntry('MANIFEST.json').Open())
            try { $manifest = $reader.ReadToEnd() | ConvertFrom-Json } finally { $reader.Dispose() }
            if ($GuiReplacement) {
                $records = @($manifest.files | Where-Object { $_.path -ceq 'NODES.exe' })
                if ($records.Count -ne 1) { throw 'Missing fixture manifest GUI record' }
                $records[0].bytes = (Get-Item -LiteralPath $GuiReplacement).Length
                $records[0].sha256 = (Get-FileHash -LiteralPath $GuiReplacement -Algorithm SHA256).Hash.ToLowerInvariant()
                $guiBytes = [IO.File]::ReadAllBytes($GuiReplacement)
            }
            if ($MissingImports) { $manifest.PSObject.Properties.Remove('pe_imports') }
            $manifestBytes = [Text.Encoding]::UTF8.GetBytes((ConvertTo-Json -InputObject $manifest -Depth 100))
        }
        $out = [IO.Compression.ZipFile]::Open($Destination, [IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($entry in $archiveIn.Entries) {
                $new = $out.CreateEntry($entry.FullName, [IO.Compression.CompressionLevel]::NoCompression)
                $new.ExternalAttributes = $entry.ExternalAttributes
                if ($AlternateTimestamp) { $new.LastWriteTime = [DateTimeOffset]::new(2001,1,1,0,0,0,[TimeSpan]::Zero) }
                $write = $new.Open()
                try {
                    if ($GuiReplacement -and $entry.FullName -ceq 'NODES.exe') {
                        $write.Write($guiBytes, 0, $guiBytes.Length)
                    } elseif (($GuiReplacement -or $MissingImports) -and $entry.FullName -ceq 'MANIFEST.json') {
                        $write.Write($manifestBytes, 0, $manifestBytes.Length)
                    } elseif ($Tamper -and $entry.FullName -eq 'BUILD-INFO.txt') {
                        $data = [Text.Encoding]::UTF8.GetBytes('tampered')
                        $write.Write($data,0,$data.Length)
                    } else {
                        $read = $entry.Open()
                        try { $read.CopyTo($write) } finally { $read.Dispose() }
                    }
                } finally { $write.Dispose() }
            }
            if ($Traversal) {
                $bad = $out.CreateEntry('../escape.txt')
                $bad.ExternalAttributes = -2119958528 # 0100644 << 16
                $bad.Open().Dispose()
            }
        } finally { $out.Dispose() }
    } finally { $archiveIn.Dispose() }
}
$common = @{Channel='development'; TestRoot=$root}
$first = & $updater @common -Action Install -Archive $sourceZip -ExpectedSource $Source -ExpectedSha256 $initialHash
$state = Join-Path $root 'development\current.json'
$firstStateHash = (Get-FileHash -LiteralPath $state).Hash
Expect-Failure { & $updater @common -Action Install -Archive $sourceZip -ExpectedSource $Source -ExpectedSha256 ('0'*64) }
Expect-Failure { & $updater @common -Action Install -Archive $sourceZip -ExpectedSource $Source -ExpectedSha256 $initialHash }
Expect-Failure { & $updater -Channel stable -TestRoot $root -Action Install -Archive $sourceZip -ExpectedSource $Source -ExpectedSha256 $initialHash }
Expect-Failure { & $updater -Channel stable -TestRoot $root -Action Install -Archive $sourceZip -ExpectedSource $Source -ExpectedSha256 $initialHash -SignerThumbprint ('0'*40) }
$truncated = Join-Path $root 'truncated.zip'
[IO.File]::WriteAllBytes($truncated, [byte[]]@(80,75,3,4))
Expect-Failure { & $updater @common -Action Install -Archive $truncated -ExpectedSource $Source -ExpectedSha256 (Get-FileHash -LiteralPath $truncated).Hash }
$bad = Join-Path $root 'tampered.zip'
Repack $bad $true $false
Expect-Failure { & $updater @common -Action Install -Archive $bad -ExpectedSource $Source -ExpectedSha256 (Get-FileHash -LiteralPath $bad).Hash }
$traversal = Join-Path $root 'traversal.zip'
Repack $traversal $false $true
Expect-Failure { & $updater @common -Action Install -Archive $traversal -ExpectedSource $Source -ExpectedSha256 (Get-FileHash -LiteralPath $traversal).Hash }
# A hash-consistent manifest missing diagnostics must fail before activation.
$missingImportsZip = Join-Path $root 'missing-imports.zip'
Repack $missingImportsZip $false $false -MissingImports
$missingImportsHash = (Get-FileHash -LiteralPath $missingImportsZip -Algorithm SHA256).Hash
Expect-Failure { & $updater @common -Action Install -Archive $missingImportsZip -ExpectedSource $Source -ExpectedSha256 $missingImportsHash } 'Invalid PE import inventory'
# Real, exit-zero Rust fixtures with independently updated payload hashes.
# This reaches the launch gate, rather than only testing checksum rejection.
$fixtures = @(
    @{ name='empty'; source='fn main() {}'; error='Invalid GUI catalog response' },
    @{ name='malformed'; source='fn main() { println!("not JSON"); }'; error='Invalid GUI catalog response' },
    @{ name='mismatch'; source='fn main() { println!("{}", r#"{"wrong":true}"#); }'; error='GUI/CLI catalog mismatch' }
)
foreach ($fixture in $fixtures) {
    $fixtureSource = Join-Path $root ($fixture.name + '.rs')
    $fixtureExe = Join-Path $root ($fixture.name + '.exe')
    $fixtureZip = Join-Path $root ($fixture.name + '.zip')
    Set-Content -LiteralPath $fixtureSource -Value $fixture.source -Encoding ASCII
    & rustc --edition=2024 --target x86_64-pc-windows-msvc -C target-feature=+crt-static -o $fixtureExe $fixtureSource
    if ($LASTEXITCODE -ne 0) { throw 'Startup fixture compilation failed' }
    Repack $fixtureZip $false $false $fixtureExe
    $fixtureHash = (Get-FileHash -LiteralPath $fixtureZip -Algorithm SHA256).Hash
    Expect-Failure { & $updater @common -Action Install -Archive $fixtureZip -ExpectedSource $Source -ExpectedSha256 $fixtureHash } $fixture.error
    if ((Get-FileHash -LiteralPath $state).Hash -cne $firstStateHash) { throw 'Launch rejection changed current pointer' }
}
if ((Get-FileHash -LiteralPath $state).Hash -cne $firstStateHash) { throw 'Failed update changed current pointer' }
if (Test-Path -LiteralPath (Join-Path $root 'development\escape.txt')) { throw 'Traversal escaped staging' }
if (Test-Path -LiteralPath (Join-Path $root 'stable\current.json')) { throw 'Stable channel was activated' }
# Force File.Replace to fail after the verified new slot has been moved.
# A handle permitting reads but denying delete/rename simulates a busy pointer.
$lockedZip = Join-Path $root 'pointer-locked.zip'
Repack $lockedZip $false $false -AlternateTimestamp
$lockedHash = (Get-FileHash -LiteralPath $lockedZip -Algorithm SHA256).Hash.ToLowerInvariant()
$orphan = Join-Path $root ('development\' + $Source.Substring(0,12) + '-' + $lockedHash.Substring(0,16))
if (Test-Path -LiteralPath $orphan) { throw 'Pointer-failure fixture slot already exists' }
$stateLock = [IO.File]::Open($state, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
try {
    Expect-Failure { & $updater @common -Action Install -Archive $lockedZip -ExpectedSource $Source -ExpectedSha256 $lockedHash }
} finally { $stateLock.Dispose() }
if ((Get-FileHash -LiteralPath $state).Hash -cne $firstStateHash -or
    -not (Test-Path -LiteralPath (Join-Path $orphan 'NODES.exe') -PathType Leaf)) {
    throw 'Pointer failure did not preserve the prior state and retain the verified orphan slot'
}
$afterLock = & $updater @common -Action Status
if ($afterLock.directory -cne $first.directory) { throw 'Locked pointer changed active slot' }
# Retry the exact archive only after rechecking every file in the orphan slot.
$orphanBuild = Join-Path $orphan 'BUILD-INFO.txt'
$originalBuild = [IO.File]::ReadAllBytes($orphanBuild)
[IO.File]::WriteAllBytes($orphanBuild, [byte[]]@(1,2,3))
Expect-Failure { & $updater @common -Action Install -Archive $lockedZip -ExpectedSource $Source -ExpectedSha256 $lockedHash } 'Payload mismatch:*'
if ((Get-FileHash -LiteralPath $state).Hash -cne $firstStateHash) { throw 'Corrupt orphan changed current pointer' }
[IO.File]::WriteAllBytes($orphanBuild, $originalBuild)
$retried = & $updater @common -Action Install -Archive $lockedZip -ExpectedSource $Source -ExpectedSha256 $lockedHash
if ($retried.directory -cne $orphan) { throw 'Retry did not activate the verified existing slot' }
$restored = & $updater @common -Action Rollback
if ($restored.directory -cne $first.directory) { throw 'Retry rollback did not restore original slot' }
Expect-Failure { & $updater @common -Action Install -Archive $lockedZip -ExpectedSource $Source -ExpectedSha256 $lockedHash } 'Slot already active or previous; no overwrite'
$secondZip = Join-Path $root 'second-encoding.zip'
Repack $secondZip $false $false
$secondHash = (Get-FileHash -LiteralPath $secondZip).Hash
if ($secondHash -eq $initialHash) { throw 'Test needs two distinct archive hashes' }
Expect-Failure { & $updater @common -Action Install -Archive $secondZip -ExpectedSource $Source -ExpectedSha256 $secondHash -SignerThumbprint ('0'*40) }
$second = & $updater @common -Action Install -Archive $secondZip -ExpectedSource $Source -ExpectedSha256 $secondHash
if ($first.directory -eq $second.directory -or -not (Test-Path -LiteralPath $first.gui)) { throw 'Old slot not retained' }
$rolled = & $updater @common -Action Rollback
if ($rolled.directory -cne $first.directory) { throw 'Rollback did not restore first slot' }
$current = & $updater @common -Action Status
if ($current.directory -cne $first.directory) { throw 'Status disagrees with rollback' }
if ((Get-FileHash -LiteralPath $sentinel).Hash -cne $sentinelHash) { throw 'User project changed' }
# Modify the inactive slot and verify rollback fails closed.
Set-Content -LiteralPath (Join-Path $second.directory 'BUILD-INFO.txt') -Value 'modified after installation'
Expect-Failure { & $updater @common -Action Rollback }
$current = & $updater @common -Action Status
if ($current.directory -cne $first.directory) { throw 'Invalid rollback changed current pointer' }
@{passed=$true; source=$Source; first=$initialHash.ToLowerInvariant();
  second=$secondHash.ToLowerInvariant(); real_version_upgrade=$false;
  stable_signature_positive_verified=$false; user_project_preserved=$true;
  rollback=$true; pointer_failure_old_state_preserved=$true; verified_orphan_retry=$true; negative_cases=@('wrong hash','duplicate slot','missing signer','channel mismatch',
  'truncated zip','manifest tamper','path traversal','wrong signer','tampered rollback',
  'exit-zero empty GUI catalog','exit-zero malformed GUI catalog','exit-zero mismatched GUI catalog',
  'missing PE import inventory','locked current pointer after staging','tampered orphan retry','previous slot reinstall')} |
    ConvertTo-Json -Depth 3 | Set-Content -LiteralPath (Join-Path $Evidence 'portable-update.json') -Encoding UTF8
