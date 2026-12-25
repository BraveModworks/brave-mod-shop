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
    # Defaults to <target>/x86_64-pc-windows-msvc/release/setup, with a version folder for Beta and Stable.
    [string]$OutDir,
    # Package an executable an earlier build produced instead of building again.
    [switch]$NoBuild,
    # Explicit, isolated synthetic-profile development package.
    [switch]$SdkNativePreview,
    # Public Beta build of the BraveModworks desktop app.
    [switch]$Beta,
    # Stable GitHub release of the BraveModworks desktop app.
    [switch]$Stable,
    # Trusted build inputs, reviewed independently before packaging.
    [string]$RuntimeAssets,
    [string]$RuntimeManifestSha256,
    # Inspect the selected identity, assets and build arguments without building.
    [switch]$ValidateOnly
)
$ErrorActionPreference = 'Stop'
$app = Split-Path -Parent $PSScriptRoot
$triple = 'x86_64-pc-windows-msvc'

function Read-Json([string]$Path) { Get-Content -LiteralPath $Path -Raw | ConvertFrom-Json }

function Assert-Asset([string]$Path, [string]$Pin, [long]$MaxBytes) {
    if ($Pin -notmatch '^[0-9a-fA-F]{64}$') { throw 'A reviewed SHA-256 pin is required.' }
    $item = Get-Item -LiteralPath $Path -Force
    if ($item -isnot [IO.FileInfo] -or
        ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        $item.Length -le 0 -or $item.Length -gt $MaxBytes) {
        throw "Invalid runtime asset: $Path"
    }
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Pin) {
        throw "Runtime asset SHA-256 mismatch: $Path"
    }
}

function Confirm-RuntimeAssets([string]$Root, [string]$ManifestPin) {
    $directory = Get-Item -LiteralPath $Root -Force
    if ($directory -isnot [IO.DirectoryInfo]) { throw 'Expected a reviewed runtime asset directory.' }
    for ($parent = $directory; $null -ne $parent; $parent = $parent.Parent) {
        if ($parent.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'Runtime asset directories must not be redirected.'
        }
    }
    $manifestPath = Join-Path $directory.FullName 'runtime.json'
    Assert-Asset $manifestPath $ManifestPin 16KB
    $manifestText = [Text.UTF8Encoding]::new($false, $true).GetString([IO.File]::ReadAllBytes($manifestPath))
    if ($manifestText.StartsWith([string][char]0xFEFF, [StringComparison]::Ordinal)) { throw 'runtime.json must use UTF-8 without a BOM.' }
    $manifest = $manifestText | ConvertFrom-Json
    $fields = @('version', 'brave_sha256', 'chrome_sha256', 'controller_sha256', 'launcher_sha256', 'adapter_sha256')
    $actual = @($manifest.PSObject.Properties.Name)
    if ($actual.Count -ne $fields.Count -or @($fields | Where-Object { $_ -cnotin $actual }).Count -ne 0) {
        throw 'Invalid runtime asset manifest fields.'
    }
    if ($manifest.version -isnot [string] -or $manifest.version.Length -gt 32 -or
        $manifest.version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+\z') {
        throw 'Invalid installed browser version pin.'
    }
    foreach ($field in $fields | Where-Object { $_ -ne 'version' }) {
        if ($manifest.$field -isnot [string] -or $manifest.$field -notmatch '^[0-9a-fA-F]{64}$') {
            throw "Invalid runtime SHA-256 pin: $field"
        }
    }
    Assert-Asset (Join-Path $directory.FullName 'bms-regular-host.exe') $manifest.controller_sha256 64MB
    Assert-Asset (Join-Path $directory.FullName 'Brave Stack Tabs Preview.exe') $manifest.launcher_sha256 64MB
    Assert-Asset (Join-Path $directory.FullName 'native-module.dll') $manifest.adapter_sha256 64MB
    return $directory.FullName
}

$nativeConfig = Join-Path $app 'src-tauri/tauri.sdk-native-preview.json'
$betaConfig = Join-Path $app 'src-tauri/tauri.beta.json'
$stableConfig = Join-Path $app 'src-tauri/tauri.stable.json'
if ($Beta -and $Stable) { throw 'Choose either -Beta or -Stable, not both.' }
$manager = [bool]($Beta -or $Stable)
if ($SdkNativePreview -and $manager) { throw 'Choose SDK native preview or the manager, not both.' }
$withRuntime = [bool]($SdkNativePreview -or $manager)
if ($SdkNativePreview) {
    if ($Config -or $NoBuild) { throw 'SDK native preview requires its dedicated configuration and a fresh build.' }
    if (!$RuntimeAssets -or !$RuntimeManifestSha256) { throw 'SDK native preview requires reviewed runtime assets and the manifest SHA-256.' }
    $RuntimeAssets = Confirm-RuntimeAssets $RuntimeAssets $RuntimeManifestSha256
    $Config = $nativeConfig
} elseif ($manager) {
    if ($Config -or $NoBuild) { throw 'Manager packaging requires its dedicated configuration and a fresh build.' }
    if (!$RuntimeAssets -or !$RuntimeManifestSha256) { throw 'Manager packaging requires reviewed runtime assets and the manifest SHA-256.' }
    $RuntimeAssets = Confirm-RuntimeAssets $RuntimeAssets $RuntimeManifestSha256
    $Config = if ($Stable) { $stableConfig } else { $betaConfig }
} elseif ($RuntimeAssets -or $RuntimeManifestSha256) {
    throw 'Runtime assets require explicit SDK native preview, Beta or Stable opt-in.'
}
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

$nativeIdentity = Read-Json $nativeConfig
$betaIdentity = Read-Json $betaConfig
$ordinaryPreview = Read-Json (Join-Path $app 'src-tauri/tauri.preview-bundle.json')
foreach ($key in @('productName', 'identifier', 'mainBinaryName')) {
    $value = Get-Setting $key
    if ($SdkNativePreview) {
        $standard = $base.$key
        if ($key -eq 'mainBinaryName' -and !$standard) { $standard = 'bms-manager-app' }
        if (!$value -or $value -eq $standard -or $value -eq $ordinaryPreview.$key) {
            throw "SDK native preview needs a distinct $key."
        }
    } elseif ($manager) {
        if ($value -cne $betaIdentity.$key) {
            throw "The manager must retain the $key used for Beta upgrades."
        }
    } else {
        if ($value -eq $nativeIdentity.$key) {
            throw 'SDK native preview identity requires explicit opt-in.'
        }
        if ($key -ne 'identifier' -and $value -eq $betaIdentity.$key) {
            throw 'Manager identity requires explicit -Beta or -Stable opt-in.'
        }
    }
}

$arguments = @('run', 'tauri', '--', 'build', '--ci', '--no-bundle', '--target', $triple)
if ($Config) { $arguments += @('--config', (Resolve-Path -LiteralPath $Config).Path) }
if ($withRuntime) { $arguments += @('--features', 'regular-profile-dev') }
$arguments += @('--', '--locked')

# The manager updater requires a fixed GitHub asset name. Keep the version in the
# default output directory so successive builds do not replace older releases.
$setupName = "${product}_${version}_x64-setup.exe"
if ($manager) {
    $number = '(?:0|[1-9][0-9]*)'
    $core = "$number\.$number\.$number"
    if ($Stable -and $version -cnotmatch "^$core\z") {
        throw 'Stable packaging requires a MAJOR.MINOR.PATCH version.'
    }
    if ($Beta -and $version -cnotmatch "^$core-beta\.$number\z") {
        throw 'Beta packaging requires a numbered MAJOR.MINOR.PATCH-beta.N version.'
    }
    $setupName = 'BraveModworks-setup.exe'
}

if ($ValidateOnly) {
    [pscustomobject]@{
        ProductName = $product
        Identifier = Get-Setting 'identifier'
        MainBinaryName = $binary
        Version = $version
        SetupFileName = $setupName
        Arguments = $arguments
        RuntimeManifestSha256 = $RuntimeManifestSha256
    }
    return
}

if (!$NoBuild) {
    $previousAssets = [Environment]::GetEnvironmentVariable('BMS_REGULAR_RUNTIME_ASSETS', 'Process')
    Push-Location $app
    try {
        if ($withRuntime) {
            [Environment]::SetEnvironmentVariable('BMS_REGULAR_RUNTIME_ASSETS', $RuntimeAssets, 'Process')
        }
        & npm @arguments
        if ($LASTEXITCODE -ne 0) { throw "Tauri build failed (exit $LASTEXITCODE)." }
    } finally {
        if ($withRuntime) {
            [Environment]::SetEnvironmentVariable('BMS_REGULAR_RUNTIME_ASSETS', $previousAssets, 'Process')
        }
        Pop-Location
    }
}

if ($withRuntime) {
    # Recheck the reviewed inputs before making the setup available.
    $null = Confirm-RuntimeAssets $RuntimeAssets $RuntimeManifestSha256
}

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $app 'src-tauri/target' }
$release = Join-Path $target "$triple/release"
$exe = Join-Path $release "$binary.exe"
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "The built manager is missing: $exe" }
if ($manager) {
    $size = (Get-Item -LiteralPath $exe).Length
    if ($size -lt 2 -or $size -gt 96MB) {
        throw 'The manager installer must be between 2 bytes and 96 MiB for the GitHub updater.'
    }
}
if (!$OutDir) {
    $OutDir = Join-Path $release 'setup'
    if ($manager) { $OutDir = Join-Path $OutDir $version }
}
$null = New-Item -ItemType Directory -Force -Path $OutDir
# The "-setup" suffix is what switches the binary into setup mode.
$setup = Join-Path $OutDir $setupName
Copy-Item -LiteralPath $exe -Destination $setup -Force
if ((Get-FileHash -LiteralPath $exe).Hash -ne (Get-FileHash -LiteralPath $setup).Hash) {
    throw 'The setup EXE does not match the built manager.'
}
Write-Output (Resolve-Path -LiteralPath $setup).Path
