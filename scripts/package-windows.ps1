# SPDX-License-Identifier: GPL-2.0-or-later
#
# Packages the build in dist\<target>\ as an MSI, on Windows, for that machine's architecture.
# Builds first when dist\ has no release build of the code as it is now (scripts/ensure-build.sh).
# Needs cargo-wix (cargo install cargo-wix) and the WiX Toolset 3 (found through WIX or PATH).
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
# Git for Windows' bash (or MSYS2's), never WSL's (scripts\windows-bash.ps1).
. "$PSScriptRoot\windows-bash.ps1"
$bash = Find-OnyBash
# The WiX installer sets WIX for new sessions only, and puts nothing on PATH: a shell opened
# before it was installed, or any shell at all, may not find candle and light.
if (-not (Get-Command candle -ErrorAction SilentlyContinue)) {
    $wix = $env:WIX
    if (-not $wix) { $wix = [Environment]::GetEnvironmentVariable('WIX', 'Machine') }
    if (-not $wix) { $wix = [Environment]::GetEnvironmentVariable('WIX', 'User') }
    if ($wix -and (Test-Path -LiteralPath (Join-Path $wix 'bin\candle.exe'))) {
        $env:WIX = $wix
        $env:Path = (Join-Path $wix 'bin') + ";$env:Path"
    }
}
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

# Microsoft's C runtime, which ony.exe links and Windows does not have by itself: its two DLLs
# are installed beside ony.exe, from the Visual Studio that has the compiler.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (-not (Test-Path -LiteralPath $vswhere)) { throw 'Visual Studio or its Build Tools were not found' }
$component = if ($arch -eq 'arm64') { 'Microsoft.VisualStudio.Component.VC.Tools.ARM64' } else { 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64' }
$vs = & $vswhere -latest -products '*' -requires $component -property installationPath
$runtime = @(Get-ChildItem "$vs\VC\Redist\MSVC\*\$arch\Microsoft.VC*.CRT\vcruntime140.dll" -ErrorAction SilentlyContinue |
    Where-Object { Test-Path -LiteralPath (Join-Path $_.DirectoryName 'vcruntime140_1.dll') } |
    Sort-Object { [version]$_.VersionInfo.FileVersionRaw } | Select-Object -Last 1)
if (-not $runtime) { throw "the C runtime's DLLs (vcruntime140.dll, vcruntime140_1.dll) were not found in $vs\VC\Redist" }
Write-Host "C runtime $($runtime[0].VersionInfo.FileVersionRaw) from $($runtime[0].DirectoryName)"
$wixArgs += "-dRuntime=$($runtime[0].DirectoryName)"

if ($env:ONY_WINSPARKLE_DLL) {
    if (-not ($env:ONY_APPCAST_URL -and $env:ONY_SPARKLE_PUBLIC_KEY)) {
        throw 'ONY_WINSPARKLE_DLL needs ONY_APPCAST_URL and ONY_SPARKLE_PUBLIC_KEY'
    }
    $updater = Join-Path $env:TEMP "ony-updater-$PID"
    New-Item -ItemType Directory -Force $updater | Out-Null
    Copy-Item $env:ONY_WINSPARKLE_DLL "$updater\WinSparkle.dll"
    # The build is the commit count, as on macOS: it is what the feed's sparkle:version is compared with.
    $build = git rev-list --count HEAD
    if ($LASTEXITCODE -ne 0) { throw 'git rev-list failed: the update check needs the build number' }
    "feed=$($env:ONY_APPCAST_URL)`nkey=$($env:ONY_SPARKLE_PUBLIC_KEY)`nversion=$version`nbuild=$build" | Set-Content -Encoding ascii "$updater\update.ini"
    $wixArgs += "-dUpdater=$updater"
} else {
    Write-Host 'No ONY_WINSPARKLE_DLL: the MSI has no update check'
}

$msi = "dist\Ony-$version-windows-$arch.msi"
# One each: a path may have spaces in it.
$compilerArg = @($wixArgs | ForEach-Object { "--compiler-arg=$_" })
cargo wix -p ony-app --no-build --nocapture --install-version $msiVersion `
    --include packaging\windows\main.wxs --output $msi `
    @compilerArg --target-bin-dir $dist
if ($LASTEXITCODE -ne 0) { throw 'cargo wix failed' }
Sign $msi
Get-Item $msi
