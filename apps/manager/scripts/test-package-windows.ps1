# Validate packaging contracts using synthetic bytes. Never builds or runs a manager.
$ErrorActionPreference = 'Stop'
$package = Join-Path $PSScriptRoot 'package-windows.ps1'
$app = Split-Path -Parent $PSScriptRoot

function Assert-True([bool]$Condition, [string]$Message) {
    if (!$Condition) { throw $Message }
}

function Assert-Refused([scriptblock]$Run, [string]$Message) {
    $failure = $null
    try { $null = & $Run } catch { $failure = $_ }
    if (!$failure -or $failure.Exception.Message -notlike "*$Message*") {
        throw "Expected packaging refusal: $Message"
    }
}

$standard = & $package -ValidateOnly
$ordinary = & $package -Config (Join-Path $app 'src-tauri/tauri.preview-bundle.json') -ValidateOnly
Assert-True ($standard.Identifier -eq 'community.bravemodworks.manager') 'Standard identifier changed.'
Assert-True ($ordinary.Identifier -eq 'community.bravemodworks.preview') 'Ordinary preview identifier changed.'
Assert-True ($standard.ProductName -eq 'BraveModworks Manager' -and $standard.MainBinaryName -eq 'bms-manager-app') 'Standard installation identity changed.'
Assert-True ($standard.SetupFileName -ceq "BraveModworks Manager_$($standard.Version)_x64-setup.exe") 'Standard setup name changed.'
Assert-True ($ordinary.ProductName -eq 'BraveModworks Developer Preview' -and $ordinary.MainBinaryName -eq 'bms-manager-preview') 'Ordinary installation identity changed.'
Assert-True ('--features' -notin $standard.Arguments -and '--features' -notin $ordinary.Arguments) 'Default feature flags changed.'

$root = Join-Path $env:TEMP ("bms-package-contract-" + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $root
$files = @('runtime.json', 'bms-regular-host.exe', 'Brave Stack Tabs Preview.exe', 'native-module.dll')
try {
    foreach ($name in $files | Select-Object -Skip 1) {
        [IO.File]::WriteAllText((Join-Path $root $name), "synthetic bytes: $name")
    }
    $hash = { param($name) (Get-FileHash -LiteralPath (Join-Path $root $name) -Algorithm SHA256).Hash }
    $manifest = [ordered]@{
        version = '158.1.100.59'
        brave_sha256 = 'a' * 64
        chrome_sha256 = 'b' * 64
        controller_sha256 = & $hash $files[1]
        launcher_sha256 = & $hash $files[2]
        adapter_sha256 = & $hash $files[3]
    }
    $manifestPath = Join-Path $root $files[0]
    $manifest | ConvertTo-Json | Set-Content -LiteralPath $manifestPath -Encoding ASCII
    $pin = & $hash $files[0]
    $native = @{ SdkNativePreview = $true; RuntimeAssets = $root; RuntimeManifestSha256 = $pin; ValidateOnly = $true }
    $validated = & $package @native
    Assert-True ($validated.ProductName -eq 'BraveModworks SDK Native Development Preview') 'Native product name incorrect.'
    Assert-True ($validated.Identifier -eq 'community.bravemodworks.sdk-native-preview') 'Native identifier incorrect.'
    Assert-True ($validated.MainBinaryName -eq 'bms-manager-sdk-native-preview') 'Native binary name incorrect.'
    Assert-True (($validated.Arguments -join ' ') -like '*--features regular-profile-dev -- --locked') 'Native feature missing.'
    Assert-True ($validated.RuntimeManifestSha256 -eq $pin) 'Manifest pin not retained.'

    $beta = @{ Beta = $true; RuntimeAssets = $root; RuntimeManifestSha256 = $pin; ValidateOnly = $true }
    $validatedBeta = & $package @beta
    Assert-True ($validatedBeta.ProductName -eq 'BraveModworks') 'Beta product name incorrect.'
    Assert-True ($validatedBeta.Identifier -eq 'community.bravemodworks.manager') 'Beta identifier incorrect.'
    Assert-True ($validatedBeta.MainBinaryName -eq 'BraveModworks') 'Beta binary name incorrect.'
    Assert-True ($validatedBeta.Version -cmatch '^\d+\.\d+\.\d+-beta\.\d+$') 'Beta version incorrect.'
    # Released managers look for this exact asset name on GitHub.
    Assert-True ($validatedBeta.SetupFileName -ceq 'BraveModworks-setup.exe') 'Beta installer cannot be discovered by the GitHub updater.'
    Assert-True ($validated.SetupFileName -ceq "$($validated.ProductName)_$($validated.Version)_x64-setup.exe") 'SDK preview setup name changed.'
    Assert-True (($validatedBeta.Arguments -join ' ') -like '*--features regular-profile-dev -- --locked') 'Beta feature missing.'
    Assert-Refused { & $package -Beta -ValidateOnly } 'requires reviewed runtime assets'
    Assert-Refused { & $package -SdkNativePreview -Beta -RuntimeAssets $root -RuntimeManifestSha256 $pin -ValidateOnly } 'not both'
    Assert-Refused { & $package -Config (Join-Path $app 'src-tauri/tauri.beta.json') -ValidateOnly } 'explicit -Beta or -Stable opt-in'

    $stable = @{ Stable = $true; RuntimeAssets = $root; RuntimeManifestSha256 = $pin; ValidateOnly = $true }
    $public = & $package @stable
    foreach ($key in 'ProductName', 'Identifier', 'MainBinaryName', 'SetupFileName', 'RuntimeManifestSha256') {
        Assert-True ($public.$key -ceq $validatedBeta.$key) "Stable $key must match the Beta upgrade path."
    }
    $packageVersion = (Get-Content (Join-Path $app 'package.json') -Raw | ConvertFrom-Json).version
    Assert-True ($public.Version -ceq $packageVersion) 'Stable version differs from the UI.'
    Assert-True ($validated.Version.StartsWith("$packageVersion-sdk-preview.")) 'SDK preview version differs from the base.'
    Assert-True ($public.Version -cmatch '^\d+\.\d+\.\d+$') 'Stable version incorrect.'
    Assert-True (($public.Arguments -join ' ') -like '*tauri.stable.json --features regular-profile-dev -- --locked') 'Stable build arguments incorrect.'
    Assert-Refused { & $package -Stable -ValidateOnly } 'requires reviewed runtime assets'
    Assert-Refused { & $package @stable -NoBuild } 'requires its dedicated configuration'
    Assert-Refused { & $package @stable -Beta } 'not both'
    Assert-Refused { & $package @stable -SdkNativePreview } 'not both'
    Assert-Refused { & $package -Config (Join-Path $app 'src-tauri/tauri.stable.json') -ValidateOnly } 'explicit -Beta or -Stable opt-in'

    Assert-Refused { & $package -SdkNativePreview -ValidateOnly } 'requires reviewed runtime assets'
    Assert-Refused { & $package -RuntimeAssets $root -ValidateOnly } 'require explicit'
    Assert-Refused { & $package -Config (Join-Path $app 'src-tauri/tauri.sdk-native-preview.json') -ValidateOnly } 'requires explicit opt-in'
    Assert-Refused { & $package @native -NoBuild } 'requires its dedicated configuration'
    Assert-Refused { & $package @native -Config (Join-Path $app 'src-tauri/tauri.preview-bundle.json') } 'requires its dedicated configuration'
    Assert-Refused { & $package -SdkNativePreview -RuntimeAssets $root -RuntimeManifestSha256 ('0' * 64) -ValidateOnly } 'SHA-256 mismatch'
    foreach ($name in $files | Select-Object -Skip 1) {
        $path = Join-Path $root $name
        $original = [IO.File]::ReadAllBytes($path)
        [IO.File]::WriteAllText($path, 'tampered synthetic bytes')
        Assert-Refused { & $package @native } 'SHA-256 mismatch'
        Remove-Item -LiteralPath $path
        Assert-Refused { & $package @native } 'Cannot find path'
        [IO.File]::WriteAllBytes($path, $original)
    }
    [IO.File]::WriteAllText($manifestPath, ($manifest | ConvertTo-Json), [Text.UTF8Encoding]::new($true))
    $native.RuntimeManifestSha256 = & $hash $files[0]
    Assert-Refused { & $package @native } 'UTF-8 without a BOM'
    $manifest.version = 'invalid'
    $manifest | ConvertTo-Json | Set-Content -LiteralPath $manifestPath -Encoding ASCII
    $native.RuntimeManifestSha256 = & $hash $files[0]
    Assert-Refused { & $package @native } 'Invalid installed browser version pin'
    Write-Output 'Packaging contract tests passed (synthetic assets; no build or execution).'
} finally {
    foreach ($name in $files) {
        $path = Join-Path $root $name
        if (Test-Path -LiteralPath $path -PathType Leaf) { Remove-Item -LiteralPath $path }
    }
    Remove-Item -LiteralPath $root
}
