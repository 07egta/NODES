# CI-only: exercise two build slots; never run on a normal user PC.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$FirstSetup,
    [Parameter(Mandatory)][string]$SecondSetup,
    [Parameter(Mandatory)][string]$FirstId,
    [Parameter(Mandatory)][string]$SecondId,
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][string]$Evidence
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'This test is only for a disposable Windows CI runner.'
}
if ($Source -cnotmatch '^[0-9a-f]{40}$' -or
    $FirstId -cne ($Source.Substring(0,12) + '-test1') -or
    $SecondId -cne ($Source.Substring(0,12) + '-test2')) {
    throw 'Invalid CI build identities.'
}
$root = Join-Path $env:LOCALAPPDATA 'Programs\NODES'
$first = Join-Path $root $FirstId
$second = Join-Path $root $SecondId
$data = Join-Path $env:LOCALAPPDATA 'NODES'
$prog = 'HKCU:\Software\Classes\07egta.NODES.Morph\shell\open\command'
$openWith = 'HKCU:\Software\Classes\.morph\OpenWithProgids'
$arp = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$shortcutRoot = [Environment]::GetFolderPath('Programs')
$sentinel = Join-Path $data "omega097-$FirstId-settings-sentinel.txt"
$projectSentinel = Join-Path $Evidence 'project-sentinel.morph'

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}
function Invoke-Setup([string]$Exe, [int]$Expected = 0) {
    $process = Start-Process -FilePath $Exe -ArgumentList '/S' -Wait -PassThru
    Assert-True ($process.ExitCode -eq $Expected) "Unexpected installer exit $($process.ExitCode): $Exe"
}
function Verify-Payload([string]$Directory, [string]$Setup) {
    $expectedManifest = Join-Path (Split-Path -Parent $Setup) 'payload\MANIFEST.json'
    $installedManifest = Join-Path $Directory 'MANIFEST.json'
    Assert-True ((Get-FileHash -LiteralPath $expectedManifest).Hash -eq (Get-FileHash -LiteralPath $installedManifest).Hash) 'Installed manifest differs from build staging'
    $manifest = Get-Content -LiteralPath $expectedManifest -Raw -Encoding UTF8 | ConvertFrom-Json
    Assert-True ($manifest.source -ceq $Source) 'Unexpected manifest source'
    foreach ($record in $manifest.files) {
        $path = Join-Path $Directory $record.path
        Assert-True (Test-Path -LiteralPath $path -PathType Leaf) "Missing payload: $path"
        Assert-True ((Get-Item -LiteralPath $path).Length -eq $record.bytes) "Size mismatch: $path"
        Assert-True ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ieq $record.sha256) "Hash mismatch: $path"
    }
}
function Verify-Association([string]$Directory) {
    $actual = (Get-Item -LiteralPath $prog).GetValue('')
    $expected = '"{0}\NODES3D.exe" "%1"' -f $Directory
    Assert-True ($actual -ceq $expected) 'Wrong file association command'
    Assert-True ((Get-Item -LiteralPath $openWith).GetValueNames() -contains '07egta.NODES.Morph') 'Missing OpenWith entry'
}
function Verify-Registration([string]$Directory, [string]$Id) {
    $key = Join-Path $arp "07egta.NODES.$Id"
    $shortcut = Join-Path $shortcutRoot "NODES3D ($Id).lnk"
    Assert-True ((Get-ItemProperty -LiteralPath $key).InstallLocation -ieq $Directory) 'Wrong install location'
    Assert-True (Test-Path -LiteralPath $shortcut -PathType Leaf) 'Missing Start Menu shortcut'
}
function Verify-Removed([string]$Directory, [string]$Id, [string]$Setup) {
    $manifest = Get-Content -LiteralPath (Join-Path (Split-Path -Parent $Setup) 'payload\MANIFEST.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    foreach ($name in @($manifest.files.path) + @('Uninstall.exe', 'MANIFEST.json')) {
        Assert-True (-not (Test-Path -LiteralPath (Join-Path $Directory $name))) "Uninstall left $name"
    }
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $arp "07egta.NODES.$Id"))) 'Uninstall registry remains'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $shortcutRoot "NODES3D ($Id).lnk"))) 'Shortcut remains'
}

foreach ($path in @($first,$second,$sentinel,$projectSentinel,$prog)) {
    Assert-True (-not (Test-Path -LiteralPath $path)) "Refuse to overwrite pre-existing CI state: $path"
}
New-Item -ItemType Directory -Force $data | Out-Null
New-Item -ItemType Directory -Path $Evidence | Out-Null
Set-Content -LiteralPath $sentinel -Value 'settings must survive' -Encoding UTF8
Set-Content -LiteralPath $projectSentinel -Value 'project must survive' -Encoding UTF8
$settingsHash = (Get-FileHash -LiteralPath $sentinel).Hash
$projectHash = (Get-FileHash -LiteralPath $projectSentinel).Hash

Invoke-Setup $FirstSetup
Verify-Payload $first $FirstSetup
Verify-Association $first
Verify-Registration $first $FirstId
& scripts/test-windows-startup.ps1 -Exe (Join-Path $first 'NODES3D.exe') -Evidence (Join-Path $Evidence 'installed-startup') -SkipGui
# Duplicate install must refuse to overwrite the first slot.
Invoke-Setup $FirstSetup 2
Verify-Payload $first $FirstSetup
$firstCli = Join-Path $first 'nodes-cli.exe'
& python scripts/validate_cli_vase.py --cli $firstCli --request (Join-Path $first 'examples/interop/ai-vase.json') --output-dir (Join-Path $Evidence 'first-vase') --source-revision $Source --source-context 'installed test slot 1'
Assert-True ($LASTEXITCODE -eq 0) 'Installed CLI workflow failed'
& python scripts/packaged_smoke.py smoke --manifest (Join-Path $first 'MANIFEST.json') --package $first --report (Join-Path $Evidence 'installed-executables.json')
Assert-True ($LASTEXITCODE -eq 0) 'Installed executable smoke failed'
$actualProject = Join-Path $Evidence 'first-vase\vase-radius-36.morph'
$actualHash = (Get-FileHash -LiteralPath $actualProject).Hash

Invoke-Setup $SecondSetup
Verify-Payload $second $SecondSetup
Verify-Registration $second $SecondId
Verify-Association $second
# The old slot still exists, and the new one can open a project saved by the old one.
Verify-Payload $first $FirstSetup
& (Join-Path $second 'nodes-cli.exe') validate $actualProject
Assert-True ($LASTEXITCODE -eq 0) 'New slot could not validate old saved project'
$stl = Join-Path $Evidence 'updated-export.stl'
& (Join-Path $second 'nodes-cli.exe') export-stl $actualProject $stl
Assert-True ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath $stl)) 'Updated export failed'
Assert-True ((Get-FileHash -LiteralPath $stl).Hash -eq (Get-FileHash -LiteralPath (Join-Path $Evidence 'first-vase\vase-radius-36.stl')).Hash) 'STL differs between identical-source test slots'

# An unrelated user file inside the old install directory is not an owned file.
$unknown = Join-Path $first 'keep-user-file.txt'
Set-Content -LiteralPath $unknown -Value 'keep me' -Encoding UTF8
Invoke-Setup (Join-Path $first 'Uninstall.exe')
Verify-Removed $first $FirstId $FirstSetup
Assert-True (Test-Path -LiteralPath $unknown -PathType Leaf) 'Uninstall deleted user file'
Verify-Association $second
Verify-Payload $second $SecondSetup
Invoke-Setup (Join-Path $second 'Uninstall.exe')
Verify-Removed $second $SecondId $SecondSetup
Assert-True (-not (Test-Path -LiteralPath $prog)) 'Uninstall left association'
Assert-True ((Get-Item -LiteralPath $openWith).GetValueNames() -notcontains '07egta.NODES.Morph') 'Uninstall left OpenWith value'
Assert-True ((Get-FileHash -LiteralPath $sentinel).Hash -eq $settingsHash) 'Settings sentinel changed'
Assert-True ((Get-FileHash -LiteralPath $projectSentinel).Hash -eq $projectHash) 'Project sentinel changed'
Assert-True ((Get-FileHash -LiteralPath $actualProject).Hash -eq $actualHash) 'Saved project changed'
@{
    source = $Source
    passed = $true
    scope = 'Two identical-source test builds; not a real version upgrade'
    gui_verified = $false
    clean_windows_verified = $false
    settings_scope = 'Sentinel bytes preserved; isolated executable reset tests in installed-startup/startup-smoke.json; GUI untested'
} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Evidence 'installer-smoke.json') -Encoding UTF8
