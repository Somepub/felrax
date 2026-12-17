param(
  [Parameter(Mandatory = $true)]
  [string]$InstallerPath,

  [Parameter(Mandatory = $true)]
  [string]$TemplatePath,

  [Parameter(Mandatory = $true)]
  [string]$PackageVersion,

  [Parameter(Mandatory = $true)]
  [string]$PackagePath,

  [Parameter(Mandatory = $true)]
  [string]$InstallerArguments
)

$ErrorActionPreference = 'Stop'

foreach ($path in @($InstallerPath, $TemplatePath)) {
  if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
    throw "Required input file does not exist: $path"
  }
}

if ($PackageVersion -notmatch '^(?<major>\d+)\.(?<minor>\d+)\.(?<build>\d+)\.0$') {
  throw "MSIX version must contain four numeric components and end in .0, got '$PackageVersion'."
}
foreach ($part in @($Matches.major, $Matches.minor, $Matches.build)) {
  if ([int]$part -gt 65535) {
    throw "MSIX version components must not exceed 65535."
  }
}
if ([int]$Matches.major -lt 1) {
  throw 'The first MSIX version component must be at least 1.'
}

$installerPath = [IO.Path]::GetFullPath($InstallerPath)
$templatePath = [IO.Path]::GetFullPath($TemplatePath)
$packagePath = [IO.Path]::GetFullPath($PackagePath)
$packageDirectory = Split-Path -Parent $packagePath
New-Item -ItemType Directory -Force -Path $packageDirectory | Out-Null

[xml]$template = Get-Content -LiteralPath $templatePath -Raw
$installerNode = $template.SelectSingleNode("//*[local-name()='Installer']")
$packageNode = $template.SelectSingleNode("//*[local-name()='PackageInformation']")
$saveLocationNode = $template.SelectSingleNode("//*[local-name()='SaveLocation']")

if ($null -eq $installerNode) {
  throw 'The MSIX conversion template has no Installer element.'
}
if ($null -eq $packageNode) {
  throw 'The MSIX conversion template has no PackageInformation element. Keep the identity values from the Store package.'
}
if ($null -eq $saveLocationNode) {
  $namespace = $template.DocumentElement.NamespaceURI
  $saveLocationNode = $template.CreateElement('SaveLocation', $namespace)
  [void]$template.DocumentElement.AppendChild($saveLocationNode)
}

$installerNode.SetAttribute('Path', $installerPath)
$installerNode.SetAttribute('Arguments', $InstallerArguments)
$packageNode.SetAttribute('Version', $PackageVersion)
$saveLocationNode.SetAttribute('PackagePath', $packagePath)

$workingTemplatePath = Join-Path $packageDirectory 'ConversionTemplate.ci.xml'
$saveLocationNode.SetAttribute('TemplatePath', (Join-Path $packageDirectory 'ConversionTemplate.generated.xml'))
$template.Save($workingTemplatePath)

$tool = Get-Command 'MsixPackagingTool.exe' -ErrorAction SilentlyContinue
if ($null -eq $tool) {
  throw 'MsixPackagingTool.exe was not found. Install the MSIX Packaging Tool and enable its command-line alias on the Windows runner.'
}

Write-Host "Creating $packagePath from $installerPath"
& $tool.Source create-package --template $workingTemplatePath
if ($LASTEXITCODE -ne 0) {
  throw "MSIX Packaging Tool failed with exit code $LASTEXITCODE."
}
if (-not (Test-Path -LiteralPath $packagePath -PathType Leaf)) {
  throw "MSIX Packaging Tool completed without producing $packagePath. Check PackagePath in the template."
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::OpenRead($packagePath)
try {
  $manifestEntry = $archive.GetEntry('AppxManifest.xml')
  if ($null -eq $manifestEntry) {
    throw 'The generated package does not contain AppxManifest.xml.'
  }

  $reader = [IO.StreamReader]::new($manifestEntry.Open())
  try {
    [xml]$manifest = $reader.ReadToEnd()
  }
  finally {
    $reader.Dispose()
  }

  $identity = $manifest.SelectSingleNode("//*[local-name()='Identity']")
  if ($null -eq $identity) {
    throw 'The generated MSIX manifest does not contain an Identity element.'
  }
  if ($identity.GetAttribute('Version') -ne $PackageVersion) {
    throw "The generated MSIX version is '$($identity.GetAttribute('Version'))', expected '$PackageVersion'."
  }
  if ([string]::IsNullOrWhiteSpace($identity.GetAttribute('Name')) -or
      [string]::IsNullOrWhiteSpace($identity.GetAttribute('Publisher'))) {
    throw 'The generated MSIX has an empty Store identity name or publisher.'
  }

  Write-Host "Created MSIX identity '$($identity.GetAttribute('Name'))' version '$PackageVersion'."
}
finally {
  $archive.Dispose()
}
