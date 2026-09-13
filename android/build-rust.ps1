[CmdletBinding()]
param(
    [switch]$Release,
    [ValidateSet("arm64-v8a", "armeabi-v7a", "x86_64")]
    [string[]]$Abi = @("arm64-v8a")
)

$ErrorActionPreference = "Stop"

$androidDir = $PSScriptRoot
$repoRoot = Split-Path -Parent $androidDir
$rustDir = Join-Path $androidDir "rust"
$jniRoot = Join-Path $androidDir "runtime\src\main\jniLibs"
$profile = if ($Release) { "release" } else { "android-dev" }

$targetTriples = @{
    "arm64-v8a"   = "aarch64-linux-android"
    "armeabi-v7a" = "armv7-linux-androideabi"
    "x86_64"      = "x86_64-linux-android"
}

$cargoArgs = @("ndk")
foreach ($currentAbi in $Abi) {
    $cargoArgs += @("-t", $currentAbi)
}
$cargoArgs += @("build", "-p", "felrax-android")
if ($Release) {
    $cargoArgs += "--release"
} else {
    $cargoArgs += @("--profile", "android-dev")
}

Push-Location $rustDir
try {
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) {
        throw "cargo-ndk failed with exit code $LASTEXITCODE"
    }
} finally {
    Pop-Location
}

foreach ($currentAbi in $Abi) {
    $triple = $targetTriples[$currentAbi]
    $source = Join-Path $repoRoot "target\$triple\$profile\libfelrax_android.so"
    $destinationDir = Join-Path $jniRoot $currentAbi
    $destination = Join-Path $destinationDir "libfelrax_android.so"

    if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
        throw "Expected JNI library was not produced: $source"
    }

    New-Item -ItemType Directory -Path $destinationDir -Force | Out-Null
    Get-ChildItem -LiteralPath $destinationDir -Filter "*.so" -File |
        Where-Object { $_.Name -notin @("libfelrax_android.so", "libc++_shared.so") } |
        Remove-Item -Force
    Copy-Item -LiteralPath $source -Destination $destination -Force

    $sizeMiB = [math]::Round((Get-Item -LiteralPath $destination).Length / 1MB, 1)
    Write-Host "Copied $currentAbi/libfelrax_android.so ($sizeMiB MiB, $profile)"
}
