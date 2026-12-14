# SPDX-License-Identifier: GPL-2.0-or-later
#
# Packages the build in dist\<target>\ as an MSI, on Windows, for that machine's architecture.
# Builds first when dist\ has no release build of the code as it is now (scripts/ensure-build.sh).
# Needs cargo-wix (cargo install cargo-wix) and the WiX Toolset 3 on PATH.
#
#   powershell -File scripts\package-windows.ps1
#
# Settings, from the environment, all optional:
#   ONY_SIGN_CERT_SHA1     thumbprint of an Authenticode certificate in the certificate store;
#                          ony.exe and the MSI are signed with signtool and timestamped
#   ONY_TIMESTAMP_URL      the timestamp server (default http://timestamp.digicert.com)
#   ONY_WINSPARKLE_DLL     path to WinSparkle.dll (0.8 or newer, for EdDSA) to install
#   ONY_APPCAST_URL        the appcast feed URL             } all three, or no update check
#   ONY_SPARKLE_PUBLIC_KEY the EdDSA public key              }
#
# Result: dist\Ony-<version>-windows-<arch>.msi

$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)

$target = (rustc -vV | Select-String '^host: ').ToString().Substring(6).Trim()
$dist = "dist\$target"
# Never a package of older code: scripts/ensure-build.sh builds first unless dist\ holds a
# release build of the source as it is now. It is a bash script, like build.sh, so it runs in
# Git for Windows' bash (or MSYS2's) -- not WSL's, which System32\bash.exe would start.
$bash = $env:ONY_BASH
if (-not $bash) {
    $onPath = Get-Command bash -ErrorAction SilentlyContinue |
        Where-Object { $_.Source -notlike "$env:SystemRoot\*" } | Select-Object -First 1
    if ($onPath) { $bash = $onPath.Source }
}
if (-not $bash) {
    $git = Get-Command git -ErrorAction SilentlyContinue
    if ($git) {
        # Git\cmd\git.exe -> Git\bin\bash.exe
        $candidate = Join-Path (Split-Path (Split-Path $git.Source)) 'bin\bash.exe'
        if (Test-Path $candidate) { $bash = $candidate }
    }
}
if (-not $bash) { throw "bash not found: install Git for Windows, or set ONY_BASH to its bash.exe" }
& $bash scripts/ensure-build.sh
if ($LASTEXITCODE -ne 0) { throw 'scripts/ensure-build.sh failed' }
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$msiVersion = $version.Split('-')[0]     # MSI versions are numbers only
$arch = if ($target -like 'aarch64*') { 'arm64' } else { 'x64' }

function Sign($file) {
    if (-not $env:ONY_SIGN_CERT_SHA1) { return }
    $ts = if ($env:ONY_TIMESTAMP_URL) { $env:ONY_TIMESTAMP_URL } else { 'http://timestamp.digicert.com' }
    signtool sign /sha1 $env:ONY_SIGN_CERT_SHA1 /fd SHA256 /tr $ts /td SHA256 $file
    if ($LASTEXITCODE -ne 0) { throw "signtool failed on $file" }
}

Sign "$dist\ony.exe"

# Version is not among them: cargo wix defines it from --install-version, and candle refuses
# a variable declared twice.
$wixArgs = @()
if ($env:ONY_WINSPARKLE_DLL) {
    if (-not ($env:ONY_APPCAST_URL -and $env:ONY_SPARKLE_PUBLIC_KEY)) {
        throw 'ONY_WINSPARKLE_DLL needs ONY_APPCAST_URL and ONY_SPARKLE_PUBLIC_KEY'
    }
    $updater = Join-Path $env:TEMP "ony-updater-$PID"
    New-Item -ItemType Directory -Force $updater | Out-Null
    Copy-Item $env:ONY_WINSPARKLE_DLL "$updater\WinSparkle.dll"
    "feed=$($env:ONY_APPCAST_URL)`nkey=$($env:ONY_SPARKLE_PUBLIC_KEY)" | Set-Content -Encoding ascii "$updater\update.ini"
    $wixArgs += "-dUpdater=$updater"
} else {
    Write-Host 'No ONY_WINSPARKLE_DLL: the MSI has no update check'
}

$msi = "dist\Ony-$version-windows-$arch.msi"
$compilerArg = @()
if ($wixArgs) { $compilerArg = @('--compiler-arg', ($wixArgs -join ' ')) }
cargo wix -p ony-app --no-build --nocapture --install-version $msiVersion `
    --include packaging\windows\main.wxs --output $msi `
    @compilerArg --target-bin-dir $dist
if ($LASTEXITCODE -ne 0) { throw 'cargo wix failed' }
Sign $msi
Get-Item $msi
