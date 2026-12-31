# Build, test, and stage a verified Windows x64 regular-profile runtime bundle
# from pre-verified native bindings and pinned browser hashes.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$NativeRepo,
    [Parameter(Mandatory)][string]$BindingsDir,
    [Parameter(Mandatory)][string]$MinHookDir,
    [Parameter(Mandatory)][string]$OutDir
)

$ErrorActionPreference = 'Stop'
$shopRoot = Split-Path -Parent $PSScriptRoot
$nativeRoot = (Resolve-Path -LiteralPath $NativeRepo).Path
$bindingsSource = (Resolve-Path -LiteralPath $BindingsDir).Path
$minhookPath = (Resolve-Path -LiteralPath $MinHookDir).Path

function Get-Sha256([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Assert-Pin([string]$Value, [string]$Label) {
    if ($Value -cnotmatch '^[0-9a-f]{64}\z') {
        throw "Invalid lowercase SHA-256 pin for ${Label}."
    }
}

$pinsPath = Join-Path $bindingsSource 'browser-pins.json'
$headerSource = Join-Path $bindingsSource 'native-bindings.h'
foreach ($required in @($pinsPath, $headerSource)) {
    if (!(Test-Path -LiteralPath $required -PathType Leaf)) {
        throw "Missing required bindings input: $required"
    }
}

$pins = Get-Content -LiteralPath $pinsPath -Raw | ConvertFrom-Json
if ($pins.version -isnot [string] -or $pins.version -cnotmatch '^[0-9]+(\.[0-9]+){3}\z') {
    throw 'Invalid browser version in browser-pins.json.'
}
Assert-Pin $pins.brave_sha256 'brave_sha256'
Assert-Pin $pins.chrome_sha256 'chrome_sha256'

$rustc = (& rustup which rustc).Trim()
if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $rustc -PathType Leaf)) {
    throw 'Could not resolve pinned rustc via rustup.'
}

$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $shopRoot 'target' }

$previousRustflags = [Environment]::GetEnvironmentVariable('RUSTFLAGS', 'Process')
Push-Location -LiteralPath $shopRoot
try {
    # Match build-standalone-preview.ps1 (/MT and +crt-static) so static libs
    # link cleanly without CRT mismatch and controller.exe needs no VC++ redist.
    $crtFlag = '-C target-feature=+crt-static'
    $effectiveFlags = if ($previousRustflags) { "$previousRustflags $crtFlag" } else { $crtFlag }
    [Environment]::SetEnvironmentVariable('RUSTFLAGS', $effectiveFlags, 'Process')

    & cargo build --locked --release -p bms-supervisor --features regular-profile-preview --example runtime_tab_qualification
    if ($LASTEXITCODE -ne 0) { throw 'Failed to build bms-supervisor regular controller.' }

    & cargo build --locked --release -p bms-native-layout --features regular-profile-preview
    if ($LASTEXITCODE -ne 0) { throw 'Failed to build bms-native-layout static library.' }
} finally {
    [Environment]::SetEnvironmentVariable('RUSTFLAGS', $previousRustflags, 'Process')
    Pop-Location
}

$controllerSrc = Join-Path $targetDir 'release\examples\runtime_tab_qualification.exe'
$nativeLibSrc = Join-Path $targetDir 'release\bms_native_layout.lib'
foreach ($built in @($controllerSrc, $nativeLibSrc)) {
    if (!(Test-Path -LiteralPath $built -PathType Leaf)) {
        throw "Expected Rust build output missing: $built"
    }
}
$controllerSha = Get-Sha256 $controllerSrc

$nativeBuild = Join-Path $nativeRoot 'build'
$sdkStage = Join-Path $nativeBuild 'sdk-row-policy'
$bindingsStage = Join-Path $nativeBuild 'bindings-ci'
$adapterOut = Join-Path $nativeBuild 'regular-ci'

foreach ($dir in @($sdkStage, $bindingsStage, $adapterOut)) {
    if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
    $null = New-Item -ItemType Directory -Force -Path $dir
}

Copy-Item -LiteralPath $nativeLibSrc -Destination (Join-Path $sdkStage 'bms_native_layout.lib') -Force
$abiHeaders = @('bms_layout_v1.h', 'bms_row_policy_preview_v1.h', 'bms_runtime_tab_v1.h', 'bms_runtime_tab_v2.h')
foreach ($header in $abiHeaders) {
    Copy-Item -LiteralPath (Join-Path $shopRoot "native\layout-abi\$header") -Destination (Join-Path $sdkStage $header) -Force
}

Copy-Item -LiteralPath $headerSource -Destination (Join-Path $bindingsStage 'native-bindings.h') -Force

& (Join-Path $nativeRoot 'tools\build-standalone-preview.ps1') `
    -OutputDirectory $adapterOut `
    -MinHookDirectory $minhookPath `
    -BindingsDirectory $bindingsStage `
    -Rustc $rustc `
    -SdkRowPolicyDirectory $sdkStage `
    -SdkTabGroups `
    -SdkSupervisedPreview `
    -SdkRuntimeTabPreview `
    -SdkRegularProfilePreview `
    -SupervisorSha256 $controllerSha
if ($LASTEXITCODE -ne 0) { throw 'Failed to build and test native regular-profile adapter.' }

$launcherSrc = Join-Path $adapterOut 'Brave Stack Tabs Preview.exe'
$adapterSrc = Join-Path $adapterOut 'native-module.dll'
$launcherSha = Get-Sha256 $launcherSrc
$adapterSha = Get-Sha256 $adapterSrc

$managerAssets = Join-Path $OutDir 'manager-assets'
$releaseAssets = Join-Path $OutDir 'release-assets'
foreach ($dir in @($managerAssets, $releaseAssets)) {
    if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
    $null = New-Item -ItemType Directory -Force -Path $dir
}

$manifest = [ordered]@{
    version           = $pins.version
    brave_sha256      = $pins.brave_sha256
    chrome_sha256     = $pins.chrome_sha256
    controller_sha256 = $controllerSha
    launcher_sha256   = $launcherSha
    adapter_sha256    = $adapterSha
}
$manifestJson = ($manifest | ConvertTo-Json) + "`n"
$manifestManagerPath = Join-Path $managerAssets 'runtime.json'
[IO.File]::WriteAllText($manifestManagerPath, $manifestJson, [Text.UTF8Encoding]::new($false))
$manifestSha = Get-Sha256 $manifestManagerPath

Copy-Item -LiteralPath $controllerSrc -Destination (Join-Path $managerAssets 'bms-regular-host.exe') -Force
Copy-Item -LiteralPath $launcherSrc -Destination (Join-Path $managerAssets 'Brave Stack Tabs Preview.exe') -Force
Copy-Item -LiteralPath $adapterSrc -Destination (Join-Path $managerAssets 'native-module.dll') -Force

$validateScript = Join-Path $shopRoot 'apps\manager\scripts\package-windows.ps1'
& $validateScript -SdkNativePreview -RuntimeAssets $managerAssets -RuntimeManifestSha256 $manifestSha -OutDir (Join-Path $OutDir 'validate') -ValidateOnly | Out-Host
if ($LASTEXITCODE -ne 0) { throw 'Runtime asset manifest validation failed.' }

Copy-Item -LiteralPath $manifestManagerPath -Destination (Join-Path $releaseAssets 'runtime.json') -Force
Copy-Item -LiteralPath $controllerSrc -Destination (Join-Path $releaseAssets 'runtime-controller.exe') -Force
Copy-Item -LiteralPath $launcherSrc -Destination (Join-Path $releaseAssets 'runtime-launcher.exe') -Force
Copy-Item -LiteralPath $adapterSrc -Destination (Join-Path $releaseAssets 'runtime-adapter.dll') -Force

if ((Get-Sha256 (Join-Path $releaseAssets 'runtime.json')) -ne $manifestSha -or
    (Get-Sha256 (Join-Path $releaseAssets 'runtime-controller.exe')) -ne $controllerSha -or
    (Get-Sha256 (Join-Path $releaseAssets 'runtime-launcher.exe')) -ne $launcherSha -or
    (Get-Sha256 (Join-Path $releaseAssets 'runtime-adapter.dll')) -ne $adapterSha) {
    throw 'Staged release assets failed digest verification.'
}

[IO.File]::WriteAllText((Join-Path $OutDir 'manifest.sha256'), $manifestSha + "`n", [Text.UTF8Encoding]::new($false))
Write-Output "Verified regular-profile runtime for Brave $($pins.version) (manifest $manifestSha)."
