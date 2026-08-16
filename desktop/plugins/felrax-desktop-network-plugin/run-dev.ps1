$ErrorActionPreference = "Stop"

$pluginSource = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Resolve-Path (Join-Path $pluginSource "..\..\..")
$pluginTarget = Join-Path $repoRoot "desktop\_plugins\network"
$buildTarget = Join-Path $repoRoot "target\debug"

Push-Location $repoRoot
try {
    cargo build -p felrax-desktop-sdk
    if ($LASTEXITCODE -ne 0) {
        throw "Desktop SDK build failed with exit code $LASTEXITCODE"
    }

    cargo build -p felrax-desktop-network-plugin
    if ($LASTEXITCODE -ne 0) {
        throw "Plugin build failed with exit code $LASTEXITCODE"
    }

    New-Item -ItemType Directory -Force -Path $pluginTarget | Out-Null
    Copy-Item -Force (Join-Path $pluginSource "meta.json") $pluginTarget
    Copy-Item -Force (Join-Path $buildTarget "felrax-desktop-network-plugin.exe") $pluginTarget
    Copy-Item -Force (Join-Path $buildTarget "felrax_desktop_sdk.dll") $pluginTarget

    cargo run -p felrax-desktop
    if ($LASTEXITCODE -ne 0) {
        throw "Felrax exited with code $LASTEXITCODE"
    }
}
finally {
    Pop-Location
}
