param(
    [switch]$SkipBuild,
    [switch]$ValidateOnly,
    [string]$SigningKey = 'Felrax (Maven release) <somepub@gmail.com>'
)

$ErrorActionPreference = 'Stop'
$workspaceRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
$androidRoot = Join-Path $workspaceRoot 'android'
$manifest = Get-Content -LiteralPath (Join-Path $workspaceRoot 'Cargo.toml') -Raw
$versionMatch = [regex]::Match($manifest, '(?ms)^\[workspace\.package\]\s*.*?^version\s*=\s*"([^"]+)"')
if (-not $versionMatch.Success) { throw 'Could not find the Felrax workspace version.' }
$releaseVersion = $versionMatch.Groups[1].Value
$groupPath = 'io\github\somepub'
$repositoryRoot = Join-Path $androidRoot 'build\repository'
$moduleNames = @(
    'felrax-android-plugin-api',
    'felrax-android-ime',
    'felrax-android-camera',
    'felrax-android-runtime',
    'felrax-android-native',
    'felrax-android-sdk'
)

if (-not $SkipBuild) {
    Push-Location -LiteralPath $androidRoot
    try {
        & .\gradlew.bat publishAndroidFullSdk
        if ($LASTEXITCODE -ne 0) { throw "Android SDK build failed (exit $LASTEXITCODE)." }
    } finally {
        Pop-Location
    }
}

$packageFiles = [System.Collections.Generic.List[object]]::new()
foreach ($moduleName in $moduleNames) {
    $moduleDirectory = Join-Path (Join-Path $repositoryRoot $groupPath) (Join-Path $moduleName $releaseVersion)
    if (-not (Test-Path -LiteralPath $moduleDirectory -PathType Container)) {
        throw "Missing $moduleName $releaseVersion at $moduleDirectory. Build the full SDK first."
    }
    foreach ($suffix in @('.aar', '.pom', '.module', '-sources.jar', '-javadoc.jar')) {
        $artifactName = "$moduleName-$releaseVersion$suffix"
        $artifactPath = Join-Path $moduleDirectory $artifactName
        if (-not (Test-Path -LiteralPath $artifactPath -PathType Leaf)) {
            throw "Missing required Maven Central artifact: $artifactPath"
        }
        $packageFiles.Add([pscustomobject]@{
            Source = $artifactPath
            Relative = Join-Path (Join-Path $groupPath $moduleName) (Join-Path $releaseVersion $artifactName)
        })
    }

    [xml]$pom = Get-Content -LiteralPath (Join-Path $moduleDirectory "$moduleName-$releaseVersion.pom") -Raw
    $ns = [System.Xml.XmlNamespaceManager]::new($pom.NameTable)
    $ns.AddNamespace('m', 'http://maven.apache.org/POM/4.0.0')
    $required = @(
        @('groupId', 'io.github.somepub'),
        @('version', $releaseVersion),
        @('name', $null),
        @('description', $null),
        @('url', $null),
        @('licenses/license/name', 'Felrax Proprietary SDK License'),
        @('licenses/license/url', $null),
        @('developers/developer/name', $null),
        @('scm/url', $null)
    )
    foreach ($field in $required) {
        $node = $pom.SelectSingleNode("/m:project/m:$($field[0].Replace('/', '/m:'))", $ns)
        if ($null -eq $node -or [string]::IsNullOrWhiteSpace($node.InnerText)) {
            throw "$moduleName POM is missing $($field[0])."
        }
        if ($null -ne $field[1] -and $node.InnerText -ne $field[1]) {
            throw "$moduleName POM has unexpected $($field[0]): $($node.InnerText)"
        }
    }
}

Write-Host "Validated $($moduleNames.Count) Maven modules and $($packageFiles.Count) artifacts for $releaseVersion."
if ($ValidateOnly) { return }

$gpgCommand = Get-Command gpg -ErrorAction SilentlyContinue
if ($gpgCommand) {
    $gpgExecutable = $gpgCommand.Source
} else {
    $gpgExecutable = Join-Path $env:ProgramFiles 'GnuPG\bin\gpg.exe'
    if (-not (Test-Path -LiteralPath $gpgExecutable -PathType Leaf)) {
        throw 'GnuPG is required. Install Gpg4win, then confirm that gpg.exe is available.'
    }
}
& $gpgExecutable --list-secret-keys $SigningKey *> $null
if ($LASTEXITCODE -ne 0) {
    throw "No GPG secret key matches '$SigningKey'. Create or import the release signing key first."
}
if (-not (Get-Command Compress-Archive -ErrorAction SilentlyContinue)) {
    throw 'Compress-Archive is required to create the Central Portal bundle.'
}

$bundleId = [guid]::NewGuid().ToString('N')
$stagingRoot = Join-Path $androidRoot "build\central-staging-$releaseVersion-$bundleId"
$bundlePath = Join-Path $androidRoot "build\central-bundle-$releaseVersion-$bundleId.zip"
New-Item -ItemType Directory -Path $stagingRoot | Out-Null

foreach ($artifact in $packageFiles) {
    $destination = Join-Path $stagingRoot $artifact.Relative
    New-Item -ItemType Directory -Path (Split-Path -Parent $destination) -Force | Out-Null
    Copy-Item -LiteralPath $artifact.Source -Destination $destination

    $signature = "$destination.asc"
    & $gpgExecutable --batch --yes --local-user $SigningKey --armor --detach-sign --output $signature $destination
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $signature -PathType Leaf)) {
        throw "GPG signing failed for $destination. Check your signing key and passphrase."
    }
    foreach ($algorithm in @('MD5', 'SHA1', 'SHA256', 'SHA512')) {
        $hash = (Get-FileHash -LiteralPath $destination -Algorithm $algorithm).Hash.ToLowerInvariant()
        [System.IO.File]::WriteAllText("$destination.$($algorithm.ToLowerInvariant())", $hash)
    }
}

Compress-Archive -Path (Join-Path $stagingRoot '*') -DestinationPath $bundlePath -CompressionLevel Optimal
Write-Host "Maven Central bundle ready: $bundlePath"
Write-Host 'Upload this ZIP at https://central.sonatype.com/publishing/deployments and choose manual publishing.'
Write-Host 'After it validates, review the six modules and click Publish in the Portal.'
