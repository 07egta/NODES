#Requires -Version 5.1
# Explicit, offline, per-user portable update helper. No downloads or autorun.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Install','Rollback','Status')][string]$Action,
    [Parameter(Mandatory)][ValidateSet('stable','development')][string]$Channel,
    [string]$Archive,
    [string]$ExpectedSha256,
    [string]$ExpectedSource,
    [string]$SignerThumbprint,
    [string]$TestRoot
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$Channel = $Channel.ToLowerInvariant()
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) { throw 'Windows only' }
if ($SignerThumbprint -and $SignerThumbprint -notmatch '^[a-fA-F0-9]{40}$') { throw 'Invalid signer thumbprint' }
if ($Channel -eq 'stable' -and -not $SignerThumbprint) { throw 'Stable requires independently trusted signer thumbprint' }
if ($TestRoot) {
    if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_OS -ne 'Windows') { throw 'TestRoot is CI only' }
    $base = [IO.Path]::GetFullPath($TestRoot)
    $tempPrefix = [IO.Path]::GetFullPath($env:RUNNER_TEMP).TrimEnd('\') + '\'
    if (-not $base.StartsWith($tempPrefix, [StringComparison]::OrdinalIgnoreCase)) { throw 'TestRoot outside runner temp' }
} else {
    $base = Join-Path $env:LOCALAPPDATA 'Programs\NODES-Portable'
}
$root = Join-Path $base $Channel
$statePath = Join-Path $root 'current.json'
$maxTotal = 2GB
$maxEntries = 20000

function Assert-NoReparse([string]$Path) {
    $p = [IO.Path]::GetFullPath($Path)
    while ($p) {
        if (Test-Path -LiteralPath $p) {
            $item = Get-Item -LiteralPath $p -Force
            if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Reparse point refused: $p" }
        }
        $p = [IO.Path]::GetDirectoryName($p)
    }
}
function Assert-Relative([string]$Name) {
    if (-not $Name -or $Name.Length -gt 1024) { throw 'Invalid payload path length' }
    foreach ($part in $Name.Split('/')) {
        if (-not $part -or $part -eq '.' -or $part -eq '..' -or
            $part -match '[\\/:*?"<>|$\x00-\x1f]' -or $part -match '[. ]$' -or
            $part.Split('.')[0] -match '^(CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|COM[1-9¹²³]|LPT[1-9¹²³])$') {
            throw "Unsafe payload path: $Name"
        }
    }
}
function Hash-File([string]$Path) {
    return (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
}
function Assert-Signature([string]$Path) {
    $signature = Get-AuthenticodeSignature -LiteralPath $Path
    $status = $signature.Status.ToString()
    if ($status -eq 'NotSigned' -and $Channel -eq 'development' -and -not $SignerThumbprint) {
        Write-Host "Unsigned development binary: $Path"
        return
    }
    if ($status -ne 'Valid' -or -not $signature.SignerCertificate) { throw "Signature rejected ($status): $Path" }
    if ($SignerThumbprint -and $signature.SignerCertificate.Thumbprint -ine $SignerThumbprint) { throw "Wrong signer: $Path" }
    Write-Host "Valid Authenticode: $Path"
}
function Expand-VerifiedZip([string]$Zip, [string]$Stage, [string]$Hash) {
    Assert-NoReparse $Zip
    Add-Type -AssemblyName System.IO.Compression
    # One held read-only handle: hash and extract the same bytes, deny writes/deletion.
    $stream = [IO.File]::Open($Zip, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
    try {
        if ($stream.Length -gt $maxTotal) { throw 'Archive exceeds 2 GiB' }
        if ((Get-FileHash -InputStream $stream -Algorithm SHA256).Hash -ine $Hash) { throw 'Archive checksum mismatch' }
        $stream.Position = 0
        $zipFile = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Read, $true)
        try {
            if ($zipFile.Entries.Count -gt $maxEntries) { throw 'Too many ZIP entries' }
            $names = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
            $prefixes = [System.Collections.Generic.Dictionary[string,string]]::new([StringComparer]::OrdinalIgnoreCase)
            [long]$total = 0
            foreach ($entry in $zipFile.Entries) {
                $name = $entry.FullName
                Assert-Relative $name
                # The producer writes regular files only, never links or directories.
                $kind = ($entry.ExternalAttributes -shr 16) -band 0xf000
                if ($kind -ne 0x8000 -or ($entry.ExternalAttributes -band 0x400)) { throw "Nonregular ZIP entry: $name" }
                if (-not $names.Add($name)) { throw "Duplicate ZIP entry: $name" }
                $prefix = ''
                foreach ($part in $name.Split('/')) {
                    $prefix = if ($prefix) { "$prefix/$part" } else { $part }
                    if ($prefixes.ContainsKey($prefix) -and $prefixes[$prefix] -cne $prefix) { throw "Case collision: $name" }
                    $prefixes[$prefix] = $prefix
                }
                $total += $entry.Length
                if ($entry.Length -gt 256MB -or $total -gt $maxTotal) { throw 'ZIP expansion budget exceeded' }
                $dest = Join-Path $Stage $name.Replace('/','\')
                [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest)) | Out-Null
                $inputStream = $entry.Open()
                try {
                    $outputStream = [IO.File]::Open($dest, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
                    try {
                        $buffer = New-Object byte[] 65536
                        [long]$written = 0
                        while (($n = $inputStream.Read($buffer, 0, $buffer.Length)) -gt 0) {
                            $written += $n
                            if ($written -gt $entry.Length) { throw 'ZIP declared length exceeded' }
                            $outputStream.Write($buffer, 0, $n)
                        }
                        if ($written -ne $entry.Length) { throw 'Truncated ZIP entry' }
                    } finally { $outputStream.Dispose() }
                } finally { $inputStream.Dispose() }
            }
        } finally { $zipFile.Dispose() }
    } finally { $stream.Dispose() }
}
# Validate diagnostics before activation; Status must never be the first reader of a
# required manifest field after the current pointer has already been replaced.
function Assert-PeInventory($Manifest, [string[]]$Expected) {
    $property = @($Manifest.PSObject.Properties | Where-Object { $_.Name -ceq 'pe_imports' })
    if ($property.Count -ne 1 -or $property[0].Value -isnot [pscustomobject]) { throw 'Invalid PE import inventory' }
    $records = @($property[0].Value.PSObject.Properties)
    if ($records.Count -ne $Expected.Count) { throw 'Invalid PE import inventory' }
    foreach ($name in $Expected) {
        $match = @($records | Where-Object { $_.Name -ceq $name })
        if ($match.Count -ne 1 -or $match[0].Value -isnot [pscustomobject]) { throw 'Invalid PE import inventory' }
        $kinds = @($match[0].Value.PSObject.Properties)
        if ($kinds.Count -ne 2) { throw 'Invalid PE import inventory' }
        foreach ($kind in @('direct','delay')) {
            $entry = @($kinds | Where-Object { $_.Name -ceq $kind })
            if ($entry.Count -ne 1 -or $entry[0].Value -isnot [array]) { throw 'Invalid PE import inventory' }
            $dlls = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
            foreach ($dll in $entry[0].Value) {
                if ($dll -isnot [string] -or $dll -cnotmatch '^[a-z0-9_.-]+\.dll$' -or
                    $dll -match '^(?:vcruntime|msvcp|msvcr\d|concrt|vcomp).*\.dll$' -or
                    -not $dlls.Add($dll)) { throw 'Invalid PE import inventory' }
            }
        }
    }
}
function Verify-Slot([string]$Directory, [string]$Source, [string]$ManifestHash) {
    Assert-NoReparse $Directory
    $manifestPath = Join-Path $Directory 'MANIFEST.json'
    Assert-NoReparse $manifestPath
    if ((Get-Item -LiteralPath $manifestPath).Length -gt 8MB) { throw 'Manifest too large' }
    if ($ManifestHash -and (Hash-File $manifestPath) -cne $ManifestHash) { throw 'Manifest checksum mismatch' }
    $m = Get-Content -Raw -LiteralPath $manifestPath -Encoding UTF8 | ConvertFrom-Json
    if ($m.schema -ne 2 -or $m.channel -cne $Channel -or $m.source -cne $Source -or
        $m.source -cnotmatch '^[0-9a-f]{40}$' -or $m.target -cne 'x86_64-pc-windows-msvc' -or
        $m.build_id -cne $Source.Substring(0,12) -or $m.agent_available -isnot [bool] -or
        $m.version -cnotmatch '^[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.+-]+)?$') { throw 'Unexpected package identity' }
    if ($Channel -eq 'stable' -and (-not $m.agent_available -or $m.version -cnotmatch '^[0-9]+\.[0-9]+\.[0-9]+$')) { throw 'Incomplete stable package' }
    $seen = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    [long]$size = 0
    foreach ($record in $m.files) {
        Assert-Relative $record.path
        if ($record.path -ieq 'MANIFEST.json' -or -not $seen.Add($record.path) -or
            $record.sha256 -cnotmatch '^[0-9a-f]{64}$') { throw 'Invalid manifest record' }
        $file = Join-Path $Directory $record.path.Replace('/','\')
        Assert-NoReparse $file
        $item = Get-Item -LiteralPath $file -Force
        if ($item.PSIsContainer -or $item.Length -ne $record.bytes -or $item.Length -gt 256MB -or
            (Hash-File $file) -cne $record.sha256) { throw "Payload mismatch: $file" }
        $size += $item.Length
        if ($size -gt $maxTotal -or $seen.Count -gt $maxEntries) { throw 'Manifest size/count limit' }
    }
    $expected = @('NODES.exe','nodes-cli.exe')
    if ($m.agent_available) { $expected += 'nodes-agent.exe' }
    Assert-PeInventory $m $expected
    if ($seen.Contains('nodes-agent.exe') -ne $m.agent_available) { throw 'Agent inventory mismatch' }
    foreach ($name in $expected) {
        if (-not $seen.Contains($name)) { throw "Missing executable: $name" }
        Assert-Signature (Join-Path $Directory $name)
    }
    # Enumerate without following directory junctions; reject extra files.
    $pending = [System.Collections.Generic.Stack[string]]::new()
    $pending.Push($Directory)
    $count = 0
    while ($pending.Count) {
        foreach ($item in Get-ChildItem -LiteralPath ($pending.Pop()) -Force) {
            if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Unexpected reparse point' }
            if ($item.PSIsContainer) { $pending.Push($item.FullName); continue }
            $relative = $item.FullName.Substring($Directory.Length + 1).Replace('\','/')
            if ($relative -ine 'MANIFEST.json' -and -not $seen.Contains($relative)) { throw "Unexpected payload: $relative" }
            $count++
        }
    }
    if ($count -ne ($seen.Count + 1)) { throw 'Payload file count mismatch' }
    return $m
}
# Compare JSON object keys ordinally, ignoring property order; arrays retain order.
function Test-CatalogValue($Left, $Right, [int]$Depth = 0) {
    if ($Depth -gt 64) { throw 'Catalog nesting exceeds comparison limit' }
    if ($null -eq $Left -or $null -eq $Right) { return ($null -eq $Left -and $null -eq $Right) }
    if ($Left -is [pscustomobject] -or $Right -is [pscustomobject]) {
        if ($Left -isnot [pscustomobject] -or $Right -isnot [pscustomobject]) { return $false }
        $leftProperties = @($Left.PSObject.Properties)
        $rightProperties = @($Right.PSObject.Properties)
        if ($leftProperties.Count -ne $rightProperties.Count) { return $false }
        $rightByName = [System.Collections.Generic.Dictionary[string,object]]::new([StringComparer]::Ordinal)
        foreach ($property in $rightProperties) { $rightByName.Add($property.Name, $property.Value) }
        foreach ($property in $leftProperties) {
            if (-not $rightByName.ContainsKey($property.Name) -or
                -not (Test-CatalogValue $property.Value ($rightByName[$property.Name]) ($Depth + 1))) { return $false }
        }
        return $true
    }
    if ($Left -is [array] -or $Right -is [array]) {
        if ($Left -isnot [array] -or $Right -isnot [array] -or $Left.Length -ne $Right.Length) { return $false }
        for ($i = 0; $i -lt $Left.Length; $i++) {
            if (-not (Test-CatalogValue ($Left[$i]) ($Right[$i]) ($Depth + 1))) { return $false }
        }
        return $true
    }
    return [object]::Equals($Left, $Right)
}
# Runtime update gate mirrors the existing build-time legacy MCP smoke without
# requiring Python, Node.js, networking, or an external AI client.
function Assert-AgentProtocolOutput([string]$Path) {
    try {
        $raw = [IO.File]::ReadAllText($Path, [Text.UTF8Encoding]::new($false, $true))
        $lines = @($raw -split '\r?\n')
        if ($lines.Count -ne 3 -or $lines[2] -cne '' -or
            $lines[0].Length -gt 1MB -or $lines[1].Length -gt 1MB) { throw 'Expected two newline-terminated responses' }
        $replies = @($lines[0] | ConvertFrom-Json -ErrorAction Stop)
        $replies += @($lines[1] | ConvertFrom-Json -ErrorAction Stop)
        if ($replies.Count -ne 2) { throw 'Invalid response count' }
        for ($i = 0; $i -lt 2; $i++) {
            $reply = $replies[$i]
            $id = @('init','list')[$i]
            if ($reply -isnot [pscustomobject] -or $reply.jsonrpc -cne '2.0' -or
                $reply.id -cne $id -or $null -ne $reply.PSObject.Properties['error'] -or
                $reply.result -isnot [pscustomobject]) { throw 'Invalid JSON-RPC response' }
        }
        $init = $replies[0].result
        if ($init.protocolVersion -cne '2025-11-25' -or
            $init.serverInfo -isnot [pscustomobject] -or
            $init.capabilities -isnot [pscustomobject]) { throw 'Invalid initialize response' }
        $tools = $replies[1].result.tools
        if ($tools -isnot [array] -or $tools.Count -eq 0) { throw 'Empty or invalid tools/list' }
        $names = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
        foreach ($tool in $tools) {
            if ($tool -isnot [pscustomobject] -or $tool.name -isnot [string] -or
                [string]::IsNullOrWhiteSpace($tool.name) -or $tool.inputSchema -isnot [pscustomobject] -or
                -not $names.Add($tool.name)) { throw 'Invalid or duplicate tool' }
        }
    } catch { throw "Agent protocol probe rejected: $($_.Exception.Message)" }
}
function Test-Launch([string]$Directory, [bool]$Agent) {
    $scratch = Join-Path $root ('.probe-' + [Guid]::NewGuid().ToString('N'))
    [IO.Directory]::CreateDirectory($scratch) | Out-Null
    try {
        $empty = Join-Path $scratch 'empty.txt'
        [IO.File]::WriteAllBytes($empty, [byte[]]@())
        $cases = @(@{name='NODES.exe'; arg='--node-catalog'; probe='gui'; input=$empty},
                   @{name='nodes-cli.exe'; arg='catalog'; probe='cli'; input=$empty})
        if ($Agent) {
            $protocolInput = Join-Path $scratch 'agent-protocol.jsonl'
            $requests = @(
                '{"jsonrpc":"2.0","id":"init","method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"nodes-portable-update","version":"1"}}}',
                '{"jsonrpc":"2.0","method":"notifications/initialized"}',
                '{"jsonrpc":"2.0","id":"list","method":"tools/list"}'
            )
            [IO.File]::WriteAllText($protocolInput, (($requests -join [char]10) + [char]10), [Text.UTF8Encoding]::new($false))
            $cases += @{name='nodes-agent.exe'; arg='--empty'; probe='eof'; input=$empty}
            $cases += @{name='nodes-agent.exe'; arg='--empty'; probe='protocol'; input=$protocolInput}
        }
        # Like packaged_smoke.py, do not let developer runtimes mask missing
        # dependencies. Restore the caller's PATH even if process creation fails.
        $systemRoot = [IO.Path]::GetFullPath($env:SystemRoot).TrimEnd('\')
        $system32 = Join-Path $systemRoot 'System32'
        if (-not (Test-Path -LiteralPath $system32 -PathType Container)) { throw 'Invalid Windows system directory' }
        $systemPath = "$system32;$systemRoot"
        $guiCatalog = $null
        foreach ($case in $cases) {
            $exe = Join-Path $Directory $case.name
            $stdout = Join-Path $scratch ($case.probe + '.out')
            $stderr = Join-Path $scratch ($case.probe + '.err')
            $callerPath = $env:PATH
            try {
                $env:PATH = $systemPath
                $process = Start-Process -FilePath $exe -ArgumentList $case.arg -WorkingDirectory $scratch -RedirectStandardInput $case.input -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru
            } finally { $env:PATH = $callerPath }
            try {
                if (-not $process.WaitForExit(40000)) { $process.Kill(); $process.WaitForExit(); throw "Startup timeout: $exe" }
                if ($process.ExitCode -ne 0) { throw "Startup failed: $exe (exit $($process.ExitCode)); check runtime dependencies" }
                if ((Get-Item -LiteralPath $stdout).Length -gt 32MB) { throw 'Oversized startup output' }
                if ($case.name -eq 'NODES.exe') {
                    try {
                        $raw = Get-Content -Raw -LiteralPath $stdout -Encoding UTF8
                        if ([string]::IsNullOrWhiteSpace($raw)) { throw 'Empty catalog' }
                        $guiCatalog = ConvertFrom-Json -InputObject $raw -ErrorAction Stop
                        if ($guiCatalog -is [array]) {
                            if ($guiCatalog.Length -eq 0) { throw 'Empty catalog' }
                        } elseif ($guiCatalog -is [pscustomobject]) {
                            if (@($guiCatalog.PSObject.Properties).Count -eq 0) { throw 'Empty catalog' }
                        } else { throw 'Invalid catalog root' }
                    } catch { throw 'Invalid GUI catalog response' }
                } elseif ($case.name -eq 'nodes-cli.exe') {
                    try {
                        $response = Get-Content -Raw -LiteralPath $stdout -Encoding UTF8 | ConvertFrom-Json -ErrorAction Stop
                        if ($response.ok -isnot [bool] -or -not $response.ok -or
                            $response.command -cne 'catalog') { throw 'Invalid CLI envelope' }
                        $cliCatalog = $response.result.catalog
                    } catch { throw 'Invalid CLI catalog response' }
                    if (-not (Test-CatalogValue $guiCatalog $cliCatalog)) { throw 'GUI/CLI catalog mismatch' }
                } elseif ($case.probe -eq 'eof' -and (Get-Item -LiteralPath $stdout).Length -ne 0) {
                    throw 'Agent emitted unexpected stdout at EOF'
                } elseif ($case.probe -eq 'protocol') {
                    Assert-AgentProtocolOutput $stdout
                }
            } finally { $process.Dispose() }
        }
    } finally { Remove-Item -LiteralPath $scratch -Recurse -Force }
}
function Slot-Directory($Entry) {
    if ($Entry.slot -cnotmatch '^[0-9a-f]{12}-[0-9a-f]{16}$' -or
        $Entry.source -cnotmatch '^[0-9a-f]{40}$' -or $Entry.archive_sha256 -cnotmatch '^[0-9a-f]{64}$' -or
        $Entry.manifest_sha256 -cnotmatch '^[0-9a-f]{64}$' -or
        $Entry.slot -cne ($Entry.source.Substring(0,12) + '-' + $Entry.archive_sha256.Substring(0,16))) { throw 'Invalid current state entry' }
    return (Join-Path $root $Entry.slot)
}
function Write-State($Active, $Previous) {
    $new = Join-Path $root ('.state-' + [Guid]::NewGuid().ToString('N'))
    try {
        $json = @{schema=1; channel=$Channel; active=$Active; previous=$Previous} | ConvertTo-Json -Depth 5
        [IO.File]::WriteAllText($new, $json, ([Text.UTF8Encoding]::new($false)))
        Assert-NoReparse $statePath
        if (Test-Path -LiteralPath $statePath) {
            # Keep the old pointer as evidence; no deletion of installed slots.
            $backup = Join-Path $root ('previous-' + [Guid]::NewGuid().ToString('N') + '.json')
            [IO.File]::Replace($new, $statePath, $backup)
        } else { [IO.File]::Move($new, $statePath) }
    } finally { if (Test-Path -LiteralPath $new) { Remove-Item -LiteralPath $new -Force } }
}

Assert-NoReparse $root
if ($Action -eq 'Status' -and -not (Test-Path -LiteralPath $root)) { Write-Output 'Not installed'; return }
[IO.Directory]::CreateDirectory($root) | Out-Null
$lockPath = Join-Path $root 'update.lock'
Assert-NoReparse $lockPath
$lock = [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
try {
    $state = $null
    Assert-NoReparse $statePath
    if (Test-Path -LiteralPath $statePath) {
        if ((Get-Item -LiteralPath $statePath).Length -gt 64KB) { throw 'Oversized current state' }
        $state = Get-Content -Raw -LiteralPath $statePath -Encoding UTF8 | ConvertFrom-Json
        if ($state.schema -ne 1 -or $state.channel -cne $Channel -or -not $state.active) { throw 'Invalid current state' }
        $null = Slot-Directory $state.active
        if ($state.previous) { $null = Slot-Directory $state.previous }
    }
    if ($Action -eq 'Status') {
        if (-not $state) { Write-Output 'Not installed'; return }
        $activePath = Slot-Directory $state.active
        $m = Verify-Slot $activePath $state.active.source $state.active.manifest_sha256
    } elseif ($Action -eq 'Rollback') {
        if (-not $state -or -not $state.previous) { throw 'No previous verified slot' }
        $activePath = Slot-Directory $state.previous
        $m = Verify-Slot $activePath $state.previous.source $state.previous.manifest_sha256
        Test-Launch $activePath $m.agent_available
        Write-State $state.previous $state.active
    } else {
        if (-not $Archive -or $ExpectedSha256 -notmatch '^[0-9a-fA-F]{64}$' -or $ExpectedSource -cnotmatch '^[0-9a-f]{40}$') {
            throw 'Install requires trusted archive SHA-256 and full lowercase source SHA'
        }
        $archiveHash = $ExpectedSha256.ToLowerInvariant()
        $slot = $ExpectedSource.Substring(0,12) + '-' + $archiveHash.Substring(0,16)
        $activePath = Join-Path $root $slot
        # A failed pointer replacement can leave a verified but unreferenced slot.
        # Never replace an active/previous slot; a retry must independently revalidate
        # the trusted archive and the exact existing slot, without overwriting files.
        if ($state -and ($state.active.slot -ceq $slot -or
            ($state.previous -and $state.previous.slot -ceq $slot))) {
            throw 'Slot already active or previous; no overwrite'
        }
        $stage = Join-Path $root ('.stage-' + [Guid]::NewGuid().ToString('N'))
        [IO.Directory]::CreateDirectory($stage) | Out-Null
        try {
            Expand-VerifiedZip ([IO.Path]::GetFullPath($Archive)) $stage $archiveHash
            $m = Verify-Slot $stage $ExpectedSource ''
            Test-Launch $stage $m.agent_available
            $entry = @{slot=$slot; source=$ExpectedSource; archive_sha256=$archiveHash; manifest_sha256=(Hash-File (Join-Path $stage 'MANIFEST.json'))}
            if (-not (Test-Path -LiteralPath $activePath)) {
                [IO.Directory]::Move($stage, $activePath)
            }
            # Verify and launch from the final absolute path before activating it.
            $m = Verify-Slot $activePath $ExpectedSource $entry.manifest_sha256
            Test-Launch $activePath $m.agent_available
            $previous = if ($state) { $state.active } else { $null }
            Write-State $entry $previous
        } finally { if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force } }
    }
    [pscustomobject]@{
        channel = $Channel; version = $m.version; source = $m.source; directory = $activePath
        gui = Join-Path $activePath 'NODES.exe'; cli = Join-Path $activePath 'nodes-cli.exe'
        agent = if ($m.agent_available) { Join-Path $activePath 'nodes-agent.exe' } else { $null }
        pe_imports = $m.pe_imports
        interactive_gui_verified = $false
    }
} finally { $lock.Dispose() }
