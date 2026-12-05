# Run a reviewed tab-group acceptance fixture in an offline Windows QA guest.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$FixtureRoot,
    [Parameter(Mandatory)][string]$Package,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-f]{64}$')][string]$PackageSha256,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-f]{64}$')][string]$LauncherSha256,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-f]{64}$')][string]$AdapterSha256,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-f]{64}$')][string]$BraveSha256,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-f]{64}$')][string]$ChromeSha256,
    [Parameter(Mandatory)][ValidatePattern('^\d+(\.\d+){3}$')][string]$BraveBuild,
    [ValidateRange(60, 300)][int]$TimeoutSeconds = 120,
    [string]$RuntimeSupervisor,
    [ValidatePattern('^[0-9a-f]{64}$')][string]$SupervisorSha256
)

$ErrorActionPreference = 'Stop'
$guest = Get-CimInstance Win32_ComputerSystem
if ($guest.Manufacturer -ne 'Microsoft Corporation' -or $guest.Model -ne 'Virtual Machine' -or
    $env:PROCESSOR_ARCHITECTURE -ne 'AMD64' -or ![Environment]::UserInteractive -or
    @(Get-NetAdapter | Where-Object Status -eq 'Up').Count -ne 0) {
    throw 'Use an interactive, offline Windows x64 Hyper-V guest.'
}

function Get-RegularLocalItem([string]$Path) {
    $item = Get-Item -LiteralPath $Path -Force
    if ($item.FullName -notmatch '^[A-Za-z]:\\') { throw 'Expected a local drive.' }
    for ($parent = $item; $parent; $parent = Get-Item -LiteralPath $parentPath -Force) {
        if ($parent.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'The qualification fixture cannot use redirected paths.'
        }
        $parentPath = [IO.Path]::GetDirectoryName($parent.FullName)
        if (!$parentPath) { break }
    }
    return $item
}

function Assert-Fingerprint([string]$Path, [string]$Expected) {
    $file = Get-RegularLocalItem $Path
    if ($file.PSIsContainer -or (Get-FileHash -LiteralPath $file.FullName).Hash -ne $Expected) {
        throw "Unexpected fingerprint for $($file.Name)."
    }
}

$root = (Get-RegularLocalItem $FixtureRoot).FullName
$runtime = ![string]::IsNullOrWhiteSpace($RuntimeSupervisor)
if ($runtime -ne (![string]::IsNullOrWhiteSpace($SupervisorSha256))) {
    throw 'Runtime qualification requires an independently reviewed supervisor and its SHA-256.'
}
if ($runtime) {
    Assert-Fingerprint $RuntimeSupervisor $SupervisorSha256
    $RuntimeSupervisor = (Get-RegularLocalItem $RuntimeSupervisor).FullName
}
$launcher = Join-Path $root 'Brave Stack Tabs Preview.exe'
$adapter = Join-Path $root 'native-module.dll'
$application = Join-Path $root 'application'
$brave = Join-Path $application 'brave.exe'
$testImage = Join-Path $application 'StackTabsBraveTest.exe'
$chrome = Join-Path $application "$BraveBuild\chrome.dll"
Assert-Fingerprint $Package $PackageSha256
Assert-Fingerprint $launcher $LauncherSha256
Assert-Fingerprint $adapter $AdapterSha256
Assert-Fingerprint $brave $BraveSha256
Assert-Fingerprint $chrome $ChromeSha256
if ((Test-Path -LiteralPath $testImage) -or $runtime) { Assert-Fingerprint $testImage $BraveSha256 }
foreach ($page in 'Alpha.html', 'Beta.html', 'Gamma.html') {
    if ((Get-RegularLocalItem (Join-Path $root $page)).PSIsContainer) {
        throw 'Expected the reviewed synthetic pages.'
    }
}

# Round-trip bytes through a single-byte encoding for an ordinal subsequence search.
$binary = [Text.Encoding]::GetEncoding(28591)
$packageBytes = [IO.File]::ReadAllBytes((Get-RegularLocalItem $Package).FullName)
$adapterBytes = [IO.File]::ReadAllBytes($adapter)
if ($packageBytes.Length -lt 9 -or $packageBytes.Length -gt 327740 -or
    [Text.Encoding]::ASCII.GetString($packageBytes, 0, 8) -cne 'BMSDEV01') {
    throw 'Expected a bounded declarative bundle.'
}
$embedded = $binary.GetString($adapterBytes).Contains($binary.GetString($packageBytes))
if ($runtime -and $embedded) {
    throw 'The runtime-selected fixture must not embed the reviewed mod package.'
}
if (!$runtime -and !$embedded) {
    throw 'The legacy fixture must embed the exact declarative bundle.'
}

function Get-FixtureBrowser {
    Get-CimInstance Win32_Process -Filter "Name='StackTabsBraveTest.exe' OR Name='brave.exe'" |
        Where-Object { $_.ExecutablePath -in $brave, $testImage }
}

$profile = Join-Path $root 'brave-stack-tabs-lab'
if ((Test-Path -LiteralPath $profile) -or @(Get-FixtureBrowser).Count) {
    throw 'Use a fresh fixture with no existing profile or browser process.'
}

$null = New-Item -ItemType Directory -Path $profile
[IO.File]::WriteAllBytes((Join-Path $profile '.brave-stack-tabs-lab'), [byte[]]@())
$tracePath = Join-Path $profile 'native-drag-trace.log'
$expected = @(
    'live group, second row and count badge verified'
    'live inactive group collapse verified'
    'live remembered member and second row verified'
    'live peer held during native move callback'
    ,@('live horizontal release animation settled', 'Windows motion preference respected')
    'live same-stack member order verified'
    'live member transfer and source stack dissolution verified'
    'live addition to an existing stack verified'
    'disable restored stock and retained group membership'
)

function Get-OrderedObservations {
    $observed = @()
    if (Test-Path -LiteralPath $tracePath -PathType Leaf) {
        $trace = Get-RegularLocalItem $tracePath
        if ($trace.Length -gt 262144) { throw 'Fixture trace exceeds its size limit.' }
        foreach ($line in (Get-Content -LiteralPath $trace.FullName)) {
            if (!$line.StartsWith('stack-sdk test: ', [StringComparison]::Ordinal)) { continue }
            $observation = $line.Substring('stack-sdk test: '.Length)
            if ($observation -ceq 'native checks timed out') { throw 'Native fixture timed out.' }
            if ($observation -cin @($expected[$observed.Count])) { $observed += $observation }
            if ($observed.Count -eq $expected.Count) { break }
        }
    }
    return $observed
}

if ($runtime) {
    # The supervisor owns and drains the job, attests both peers, transfers
    # the exact package at runtime, and requires authenticated restoration.
    # Never fall back to starting the legacy launcher if this fails.
    $state = Join-Path $root 'runtime-qualification-state'
    if (Test-Path -LiteralPath $state) { throw 'Use fresh supervisor state.' }
    & $RuntimeSupervisor $root $BraveBuild (Get-RegularLocalItem $Package).FullName $PackageSha256 $LauncherSha256 $AdapterSha256 $BraveSha256 $ChromeSha256 $SupervisorSha256 $state | Out-Host
    $controllerExitCode = $LASTEXITCODE
    if ($controllerExitCode -eq -1073741515) {
        throw 'The qualification controller could not load a required DLL (0xC0000135). Check the Microsoft Visual C++ x64 runtime in the offline guest.'
    }
    if ($controllerExitCode -ne 0) {
        throw "Authenticated runtime qualification failed with process exit code $controllerExitCode."
    }
    $matched = @(Get-OrderedObservations)
    if ($matched.Count -ne $expected.Count) { throw 'Runtime fixture did not produce all ordered observations.' }
    if (@(Get-FixtureBrowser).Count) { throw 'Supervisor did not drain its owned fixture.' }
} else {
try {
    $process = Start-Process -FilePath $launcher -WorkingDirectory $root -PassThru
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $matched = @()
    do {
        if ($process.HasExited -and $process.ExitCode -ne 0) { throw 'Fixture launcher failed.' }
        $matched = @(Get-OrderedObservations)
        if ($matched.Count -eq $expected.Count) { break }
        Start-Sleep -Milliseconds 500
    } while ($timer.Elapsed.TotalSeconds -lt $TimeoutSeconds)

    if ($matched.Count -ne $expected.Count) { throw 'Native fixture did not produce the complete ordered observations.' }
    if (!@(Get-FixtureBrowser).Count) { throw 'The fixture browser exited before stock restoration could be confirmed.' }
} finally {
    if ($process -and !$process.HasExited) {
        Stop-Process -InputObject $process -ErrorAction SilentlyContinue
        if (!$process.WaitForExit(5000)) { throw 'Fixture launcher did not exit.' }
    }

    foreach ($browser in (Get-FixtureBrowser)) {
        $running = Get-Process -Id $browser.ProcessId -ErrorAction SilentlyContinue
        if ($running -and $running.Path -in $brave, $testImage) {
            # Closing the browser can also retire its workers before this call.
            Stop-Process -InputObject $running -ErrorAction SilentlyContinue
        }
    }

    $cleanupTimer = [Diagnostics.Stopwatch]::StartNew()
    while (@(Get-FixtureBrowser).Count) {
        if ($cleanupTimer.ElapsedMilliseconds -gt 5000) { throw 'Fixture browser processes did not exit.' }
        Start-Sleep -Milliseconds 100
    }
}
}

[ordered]@{
    kind = 'native-tab-group-smoke'
    osBuild = (Get-CimInstance Win32_OperatingSystem).BuildNumber
    braveBuild = $BraveBuild
    braveSha256 = $BraveSha256.ToLowerInvariant()
    chromeSha256 = $ChromeSha256.ToLowerInvariant()
    adapterSha256 = $AdapterSha256.ToLowerInvariant()
    launcherSha256 = $LauncherSha256.ToLowerInvariant()
    packageSha256 = $PackageSha256.ToLowerInvariant()
    observations = $matched
    runtimeSelected = $runtime
    supervisorSha256 = if ($runtime) { $SupervisorSha256.ToLowerInvariant() } else { $null }
    activationAuthorized = $false
} | ConvertTo-Json -Depth 3
