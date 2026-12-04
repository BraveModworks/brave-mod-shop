# Builds the manager and saves it as the Windows setup EXE.
#
# There is no separate installer program: the manager binary shows its own
# setup window when its file name contains "-setup" (see src-tauri/src/installer).
# The setup EXE and the installed manager contain the same bytes.
#
# Run from apps/manager after `npm ci`:
#   powershell -File scripts/package-windows.ps1 [-Config src-tauri/tauri.preview-bundle.json] [-OutDir <folder>]
# Prints the path of the setup EXE.
[CmdletBinding()]
param(
    # Optional Tauri configuration overlay, for example the preview identity.
    [string]$Config,
    # Where to write the setup EXE. Defaults to <target>/x86_64-pc-windows-msvc/release/setup.
    [string]$OutDir,
    # Package an executable an earlier build produced instead of building again.
    [switch]$NoBuild
)
$ErrorActionPreference = 'Stop'
$app = Split-Path -Parent $PSScriptRoot
$triple = 'x86_64-pc-windows-msvc'

function Read-Json([string]$Path) { Get-Content -LiteralPath $Path -Raw | ConvertFrom-Json }
$base = Read-Json (Join-Path $app 'src-tauri/tauri.conf.json')
$overlay = if ($Config) { Read-Json (Resolve-Path -LiteralPath $Config).Path } else { [pscustomobject]@{} }
function Get-Setting([string]$Name) {
    if ($overlay.PSObject.Properties[$Name]) { return $overlay.$Name }
    if ($base.PSObject.Properties[$Name]) { return $base.$Name }
    return $null
}
$product = Get-Setting 'productName'
$version = Get-Setting 'version'
# Tauri names the built binary after mainBinaryName, or else after the Cargo package.
$binary = Get-Setting 'mainBinaryName'
if (!$binary) { $binary = 'bms-manager-app' }
if (!$product -or !$version) { throw 'The Tauri configuration needs productName and version.' }

if (!$NoBuild) {
    $arguments = @('run', 'tauri', '--', 'build', '--ci', '--no-bundle', '--target', $triple)
    if ($Config) { $arguments += @('--config', (Resolve-Path -LiteralPath $Config).Path) }
    $arguments += @('--', '--locked')
    Push-Location $app
    try {
        & npm @arguments
        if ($LASTEXITCODE -ne 0) { throw "Tauri build failed (exit $LASTEXITCODE)." }
    } finally {
        Pop-Location
    }
}

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $app 'src-tauri/target' }
$release = Join-Path $target "$triple/release"
$exe = Join-Path $release "$binary.exe"
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "The built manager is missing: $exe" }
if (!$OutDir) { $OutDir = Join-Path $release 'setup' }
$null = New-Item -ItemType Directory -Force -Path $OutDir
# The "-setup" suffix is what switches the binary into setup mode.
$setup = Join-Path $OutDir "${product}_${version}_x64-setup.exe"
Copy-Item -LiteralPath $exe -Destination $setup -Force
if ((Get-FileHash -LiteralPath $exe).Hash -ne (Get-FileHash -LiteralPath $setup).Hash) {
    throw 'The setup EXE does not match the built manager.'
}
Write-Output (Resolve-Path -LiteralPath $setup).Path
