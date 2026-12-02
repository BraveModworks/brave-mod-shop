param(
    [Parameter(Mandatory)]
    [string]$OutputDirectory
)

$ErrorActionPreference = 'Stop'
# Run only from the workspace root, after locked release builds. Never inspect
# a browser installation, profile, or environment variables other than the CI
# revision/runner context. Emit no local absolute paths in the evidence.
function Get-WorkspaceMetadata([string]$Manifest) {
    $metadataText = cargo metadata --manifest-path $Manifest --format-version 1 --locked
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed for $Manifest" }
    return ($metadataText -join "`n") | ConvertFrom-Json
}

$metadata = Get-WorkspaceMetadata 'Cargo.toml'
$sdkMetadata = Get-WorkspaceMetadata 'sdk/Cargo.toml'
$suffix = if ($IsWindows -or $env:OS -eq 'Windows_NT') { '.exe' } else { '' }

$binaries = @(
    foreach ($workspace in @($metadata, $sdkMetadata)) {
        $releaseDirectory = Join-Path $workspace.target_directory 'release'
        $workspace.packages | Where-Object { $_.id -in $workspace.workspace_members } | ForEach-Object {
            $_.targets | Where-Object { 'bin' -in $_.kind } | ForEach-Object {
                $file = $_.name + $suffix
                [pscustomobject]@{ File = $file; SourcePath = Join-Path $releaseDirectory $file }
            }
        }
    }
)
if ($binaries.Count -eq 0 -or @($binaries.File | Sort-Object -Unique).Count -ne $binaries.Count) {
    throw 'Expected unique workspace binary targets'
}

$revision = git rev-parse HEAD
if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve source revision' }
$toolchain = rustc --version --verbose
if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve toolchain' }
$packages = @($metadata.packages | Sort-Object name, version, source | ForEach-Object {
    [ordered]@{
        name = $_.name
        version = $_.version
        source = $_.source
        license = $_.license
        license_file_declared = [bool]$_.license_file
    }
})
$artifacts = @($binaries | Sort-Object File | ForEach-Object {
    if (-not (Test-Path -LiteralPath $_.SourcePath -PathType Leaf)) {
        throw "Expected development binary is missing: $($_.File)"
    }
    [ordered]@{ file = $_.File; sha256 = (Get-FileHash -LiteralPath $_.SourcePath -Algorithm SHA256).Hash.ToLowerInvariant() }
})
$lockHash = (Get-FileHash -LiteralPath 'Cargo.lock' -Algorithm SHA256).Hash.ToLowerInvariant()
$report = [ordered]@{
    schema_version = 1
    status = 'unsigned-development-only'
    source_revision = $revision
    rustc = ($toolchain -join "`n")
    lockfile_sha256 = $lockHash
    package_inventory = $packages
    artifacts = $artifacts
}

$null = New-Item -ItemType Directory -Path $OutputDirectory -Force
$report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $OutputDirectory 'quality-evidence.json') -Encoding utf8
$binaries | ForEach-Object {
    Copy-Item -LiteralPath $_.SourcePath -Destination (Join-Path $OutputDirectory $_.File)
}
$artifacts | ForEach-Object {
    if ((Get-FileHash -LiteralPath (Join-Path $OutputDirectory $_.file) -Algorithm SHA256).Hash.ToLowerInvariant() -ne $_.sha256) {
        throw "Copied artifact hash mismatch: $($_.file)"
    }
}
$artifacts | ForEach-Object { "$($_.sha256)  $($_.file)" } | Set-Content -LiteralPath (Join-Path $OutputDirectory 'SHA256SUMS') -Encoding ascii
