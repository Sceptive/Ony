# SPDX-License-Identifier: GPL-2.0-or-later
# Ony
#
# Makes a Windows release on this computer, for x86_64: ony.exe and the MSI signed with
# Authenticode and timestamped, WinSparkle inside, the MSI signed for WinSparkle, and
# appcast-windows.xml with the new version added. With --publish it then puts the MSI in the
# GitHub release of this repository for the version (the one release-macos.sh made, or a new
# one, tagged on the commit the MSI was built from) and pushes the feed to the feed repository,
# whose GitHub Pages serve it. The Windows counterpart of scripts/release-macos.sh.
#
#   powershell -ExecutionPolicy Bypass -File scripts\release_windows.ps1
#                                   build, package, sign; the feed is left in target\
#   powershell -ExecutionPolicy Bypass -File scripts\release_windows.ps1 --publish
#                                   the same, then upload and push
#
# Without --publish, a missing certificate or WinSparkle key is only a warning: the MSI is then
# unsigned, or has no update check, and is for trying out. --publish needs both.
#
# Needs, once per computer (docs/WINDOWS_RELEASE.md):
#   - what scripts\package-windows.ps1 needs: cargo-wix and the WiX Toolset 3;
#   - a code signing certificate, with its private key, in the certificate store;
#   - WinSparkle's private key in a file outside the repository, whose public half is
#     packaging\windows\winsparkle-public-key;
#   - for --publish, the GitHub CLI (gh), logged in, and SSH access to the feed repository.
#
# Settings, from the environment:
#   ONY_SIGN_CERT_SHA1   thumbprint of the certificate; default the only valid code signing
#                        certificate in the store
#   ONY_TIMESTAMP_URL    the timestamp server (scripts\package-windows.ps1)
#   ONY_WINSPARKLE_KEY   the private key's file; default %USERPROFILE%\.ony\winsparkle.key
#   ONY_RELEASES_REPO    where the release and its MSI go; default Sceptive/Ony (public)
#   ONY_FEED_REPO        where the feed goes; default Sceptive/Ony-releases. Its address is in
#                        every copy shipped (update.ini), so it does not move.

$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)
# .NET's file functions go by the process's folder, not PowerShell's.
$root = (Get-Location).ProviderPath
[Environment]::CurrentDirectory = $root
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

# A new WinSparkle is a deps/ change: the version and the zip's sha256 together.
$winSparkleVersion = '0.9.4'
$winSparkleSha256 = '6037df37fc263bd1650a1c4949681a9d40ffe991d01f35892a406cb5d103c976'

function Stop-Release($message) {
    [Console]::Error.WriteLine("error: $message")
    exit 1
}
function Write-Step($message) { Write-Host "`n==> $message" }

# Runs a program and gives its output; stops the release when it fails.
function Invoke-Checked($what, [scriptblock]$command) {
    $output = & $command
    if ($LASTEXITCODE -ne 0) { Stop-Release "$what failed (exit $LASTEXITCODE)" }
    $output
}

# Whether a program succeeds, without its output. Windows PowerShell makes an error of each
# line a program writes to a redirected stderr, so those must not stop the script here.
function Test-Command([scriptblock]$command) {
    $ErrorActionPreference = 'Continue'
    & $command 2>&1 | Out-Null
    $LASTEXITCODE -eq 0
}

# WinSparkle at the version and checksum above, unpacked into target\winsparkle: WinSparkle.dll
# for x64 and winsparkle-tool.exe. Does nothing when that version is already there.
function Get-WinSparkle {
    $dest = Join-Path $root 'target\winsparkle'
    $have = Join-Path $dest 'VERSION'
    if ((Test-Path -LiteralPath $have) -and (Get-Content -LiteralPath $have) -eq $winSparkleVersion) { return $dest }
    # Unpacked in a folder of its own: it is a download until its checksum has been compared.
    $work = Join-Path $root "target\winsparkle-download.$PID"
    New-Item -ItemType Directory -Force $work | Out-Null
    try {
        $zip = Join-Path $work 'WinSparkle.zip'
        $ProgressPreference = 'SilentlyContinue'
        Invoke-WebRequest -UseBasicParsing -OutFile $zip `
            "https://github.com/vslavik/winsparkle/releases/download/v$winSparkleVersion/WinSparkle-$winSparkleVersion.zip"
        if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $winSparkleSha256) {
            Stop-Release "WinSparkle $winSparkleVersion checksum mismatch"
        }
        Expand-Archive -LiteralPath $zip -DestinationPath "$work\x"
        $files = @(Get-ChildItem -LiteralPath "$work\x" -Recurse -File)
        $dll = @($files | Where-Object { $_.Name -eq 'WinSparkle.dll' -and $_.FullName -match '\\x64\\' })
        $tool = @($files | Where-Object { $_.Name -eq 'winsparkle-tool.exe' })
        if ($dll.Count -ne 1 -or $tool.Count -ne 1) { Stop-Release 'unexpected WinSparkle archive' }
        if (Test-Path -LiteralPath $dest) { Remove-Item -LiteralPath $dest -Recurse -Force }
        New-Item -ItemType Directory $dest | Out-Null
        Copy-Item -LiteralPath $dll[0].FullName, $tool[0].FullName $dest
        Set-Content -Encoding ascii -LiteralPath $have $winSparkleVersion
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
    $dest
}

# Whether `signature` (base64) is the one `publicKey` (base64, Ed25519) checks for `file`. Asked
# of the openssl that comes with Git for Windows. A release signed with another key than the
# one in the copies shipped would never install as an update.
function Test-EdSignature($file, $signature, $publicKey) {
    $dir = Join-Path $root "target\ed-verify.$PID"
    New-Item -ItemType Directory -Force $dir | Out-Null
    try {
        # The key as SubjectPublicKeyInfo: a fixed header for Ed25519, then its 32 bytes.
        [byte[]]$header = 0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00
        [IO.File]::WriteAllBytes("$dir\key.der", [byte[]]($header + [Convert]::FromBase64String($publicKey)))
        [IO.File]::WriteAllBytes("$dir\sig", [Convert]::FromBase64String($signature))
        Test-Command { & $openssl pkeyutl -verify -pubin -keyform DER -inkey "$dir\key.der" -rawin -in $file -sigfile "$dir\sig" }
    } finally {
        Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue
    }
}

$publish = $false
foreach ($arg in $args) {
    if ($arg -in '--publish', '-publish') { $publish = $true } else { Stop-Release "unknown option: $arg" }
}

$repo = if ($env:ONY_RELEASES_REPO) { $env:ONY_RELEASES_REPO } else { 'Sceptive/Ony' }
$feedRepo = if ($env:ONY_FEED_REPO) { $env:ONY_FEED_REPO } else { 'Sceptive/Ony-releases' }
$owner, $name = $feedRepo.Split('/')
# A feed of its own: WinSparkle takes an entry that names no system as one for Windows, and the
# ones for macOS in appcast.xml name none.
$feedFile = 'appcast-windows.xml'
$appcastUrl = "https://$($owner.ToLowerInvariant()).github.io/$name/$feedFile"

foreach ($tool in 'git', 'cargo', 'rustc') {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { Stop-Release "$tool not found" }
}
$target = ((Invoke-Checked 'rustc -vV' { rustc -vV }) -match '^host: ') -replace '^host: ', ''
if ("$target" -ne 'x86_64-pc-windows-msvc') { Stop-Release "this makes x86_64 packages, with Rust for x86_64-pc-windows-msvc; this one is for $target" }
if (Invoke-Checked 'git status' { git status --porcelain }) { Stop-Release 'the working tree has changes: a release is made from a commit' }

Write-Step 'Checking the signing setup'
# A problem that stops a published release, and is a warning for a build to try out.
function Write-Missing($message) {
    if ($publish) { Stop-Release $message }
    Write-Warning $message
}

if (-not (Get-Command cargo-wix -ErrorAction SilentlyContinue)) { Stop-Release 'cargo-wix not found: cargo install cargo-wix' }
$wix = @($env:WIX, [Environment]::GetEnvironmentVariable('WIX', 'Machine'), [Environment]::GetEnvironmentVariable('WIX', 'User')) |
    Where-Object { $_ -and (Test-Path -LiteralPath (Join-Path $_ 'bin\candle.exe')) } | Select-Object -First 1
if (-not $wix -and -not (Get-Command candle -ErrorAction SilentlyContinue)) {
    Stop-Release 'the WiX Toolset 3 was not found: winget install WiXToolset.WiXToolset'
}

$certificate = $null
$stores = 'Cert:\CurrentUser\My', 'Cert:\LocalMachine\My'
if ($env:ONY_SIGN_CERT_SHA1) {
    $thumbprint = $env:ONY_SIGN_CERT_SHA1 -replace '\s', ''
    $certificate = Get-ChildItem $stores | Where-Object { $_.Thumbprint -eq $thumbprint } | Select-Object -First 1
    if (-not $certificate) { Stop-Release "no certificate $thumbprint in the certificate store" }
    if (-not $certificate.HasPrivateKey) { Stop-Release "the certificate $thumbprint has no private key here" }
    if ($certificate.NotAfter -le (Get-Date)) { Stop-Release "the certificate $thumbprint expired on $($certificate.NotAfter)" }
} else {
    $found = @(Get-ChildItem $stores -CodeSigningCert |
        Where-Object { $_.HasPrivateKey -and $_.NotAfter -gt (Get-Date) } | Sort-Object Thumbprint -Unique)
    if ($found.Count -gt 1) {
        $found | ForEach-Object { Write-Host "  $($_.Thumbprint)  $($_.Subject)" }
        Stop-Release 'several code signing certificates: set ONY_SIGN_CERT_SHA1 to the one to use'
    }
    if ($found.Count -eq 1) { $certificate = $found[0] }
    else { Write-Missing 'no code signing certificate in the certificate store: the MSI is not signed' }
}
if ($certificate -and -not (Get-Command signtool -ErrorAction SilentlyContinue)) {
    # The Windows SDK puts nothing on PATH.
    $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\signtool.exe" -ErrorAction SilentlyContinue |
        Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
    if (-not $signtool) { Stop-Release 'signtool not found: install the Windows SDK' }
    $env:Path = "$($signtool.DirectoryName);$env:Path"
}

$keyFile = if ($env:ONY_WINSPARKLE_KEY) { $env:ONY_WINSPARKLE_KEY } else { Join-Path $env:USERPROFILE '.ony\winsparkle.key' }
$publicKeyFile = 'packaging\windows\winsparkle-public-key'
$updates = $false
$publicKey = $null
if (-not (Test-Path -LiteralPath $publicKeyFile)) {
    Write-Missing "$publicKeyFile is missing: make a key (docs/WINDOWS_RELEASE.md) and put its public half there; the MSI has no update check"
} elseif (-not (Test-Path -LiteralPath $keyFile)) {
    Write-Missing "WinSparkle's private key is not at ${keyFile}: the MSI has no update check"
} else {
    $publicKey = (Get-Content -Raw -LiteralPath $publicKeyFile) -replace '\s', ''
    $bytes = try { [Convert]::FromBase64String($publicKey) } catch { @() }
    if ($bytes.Count -ne 32) { Stop-Release "$publicKeyFile does not hold an Ed25519 public key in base64" }
    $updates = $true
}
$winSparkle = $null
$openssl = $null
if ($updates) {
    $winSparkle = Get-WinSparkle
    . "$PSScriptRoot\windows-bash.ps1"
    $gitRoot = Split-Path (Split-Path (Find-OnyBash))
    $openssl = @("$gitRoot\mingw64\bin\openssl.exe", "$gitRoot\ucrt64\bin\openssl.exe", "$gitRoot\usr\bin\openssl.exe") |
        Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if (-not $openssl) { Stop-Release "openssl, which comes with Git for Windows, was not found in $gitRoot" }
}
$signer = if ($certificate) { $certificate.Subject } else { 'none' }
$updater = if ($updates) { "WinSparkle $winSparkleVersion, feed $appcastUrl" } else { 'no update check' }
Write-Host "certificate $signer; $updater"

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches[0].Groups[1].Value
# Windows Installer compares these three numbers only (scripts\package-windows.ps1).
$msiVersion = $version.Split('-')[0]
$build = Invoke-Checked 'git rev-list' { git rev-list --count HEAD }
$commit = Invoke-Checked 'git rev-parse' { git rev-parse HEAD }
$short = Invoke-Checked 'git rev-parse' { git rev-parse --short HEAD }
$tag = "v$version"
$msi = "dist\Ony-$version-windows-x64.msi"
$msiName = Split-Path -Leaf $msi
$msiUrl = "https://github.com/$repo/releases/download/$tag/$msiName"
$work = 'target\ony-releases'
$feed = Join-Path $root "$work\$feedFile"
$addToRelease = $false

if ($publish) {
    # Before the build, which takes a while: what would stop the end.
    Write-Step "Checking where $tag goes"
    if (-not (Get-Command gh -ErrorAction SilentlyContinue)) { Stop-Release 'the GitHub CLI was not found: winget install GitHub.cli, then gh auth login' }
    if ((Invoke-Checked "gh repo view $repo" { gh repo view $repo --json visibility --jq .visibility }) -ne 'PUBLIC') {
        Stop-Release "$repo is not public: its downloads would need a GitHub login, which WinSparkle has not"
    }
    Invoke-Checked 'git fetch' { git fetch --quiet origin }
    if (-not (Invoke-Checked 'git branch' { git branch -r --contains $commit })) { Stop-Release "$commit is not pushed: push it first" }

    # An annotated tag is listed twice; the ^{} line has the commit.
    $tagged = @(Invoke-Checked 'git ls-remote' { git ls-remote --tags origin "refs/tags/$tag" "refs/tags/$tag^{}" }) |
        ForEach-Object { ($_ -split '\s+')[0] } | Select-Object -Last 1
    if (Test-Command { gh release view $tag --repo $repo }) {
        # release-macos.sh was first: the MSI joins its DMG, if both are of the same code.
        if ($tagged -ne $commit) { Stop-Release "$repo already has a release $tag, made from another commit ($tagged): release from that one, or set a new version in Cargo.toml" }
        $assets = @(Invoke-Checked 'gh release view' { gh release view $tag --repo $repo --json assets --jq '.assets[].name' })
        if ($assets -contains $msiName) { Stop-Release "the release $tag in $repo already has $msiName" }
        $addToRelease = $true
    } elseif ($tagged) {
        Stop-Release "the tag $tag is already there: set a new version in Cargo.toml"
    }

    # Over SSH, as this repository is pushed: the gh login may not be the one that can push.
    if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
    Invoke-Checked "cloning $feedRepo" { git clone --quiet --depth 1 "git@github.com:$feedRepo.git" $work }
    if (Test-Path -LiteralPath $feed) {
        # An MSI replaces an installed one only when its three numbers are higher.
        foreach ($m in [regex]::Matches([IO.File]::ReadAllText($feed), '<sparkle:shortVersionString>([0-9.]+)[^<]*</sparkle:shortVersionString>')) {
            if ([version]$m.Groups[1].Value -ge [version]$msiVersion) {
                Stop-Release "the feed already has $($m.Groups[1].Value): Windows Installer would not replace it with $msiVersion. Raise the number in Cargo.toml, not only what follows the dash"
            }
        }
    }
    $how = if ($addToRelease) { 'added to the release that is there' } else { 'a new release' }
    Write-Host "$tag in $repo on $short ($how), feed in $feedRepo"
}

Write-Step 'Packaging and signing'
$settings = @{
    ONY_SIGN_CERT_SHA1     = $(if ($certificate) { $certificate.Thumbprint })
    ONY_WINSPARKLE_DLL     = $(if ($updates) { "$winSparkle\WinSparkle.dll" })
    ONY_APPCAST_URL        = $(if ($updates) { $appcastUrl })
    ONY_SPARKLE_PUBLIC_KEY = $publicKey
}
$before = @{}
foreach ($key in $settings.Keys) {
    $before[$key] = [Environment]::GetEnvironmentVariable($key)
    [Environment]::SetEnvironmentVariable($key, $settings[$key])
}
try {
    # Never an older package left there, if this one is not made.
    if (Test-Path -LiteralPath $msi) { Remove-Item -LiteralPath $msi }
    & "$PSScriptRoot\package-windows.ps1" | Out-Host
} finally {
    foreach ($key in $before.Keys) { [Environment]::SetEnvironmentVariable($key, $before[$key]) }
}
if (-not (Test-Path -LiteralPath $msi)) { Stop-Release "$msi was not made" }
if ($certificate) {
    foreach ($file in "dist\$target\ony.exe", $msi) {
        $signature = Get-AuthenticodeSignature -LiteralPath $file
        if ($signature.Status -ne 'Valid') { Stop-Release "the signature of $file is not valid: $($signature.StatusMessage)" }
        # Without a timestamp the signature ends with the certificate.
        if (-not $signature.TimeStamperCertificate) { Stop-Release "$file is not timestamped" }
    }
}

if ($updates) {
    Write-Step 'Signing the MSI for WinSparkle'
    # Prints: sparkle:edSignature="..." length="..."
    $ed = (Invoke-Checked 'winsparkle-tool' { & "$winSparkle\winsparkle-tool.exe" sign --private-key-file $keyFile $msi }) -join ' '
    if ($ed -notmatch 'sparkle:edSignature="([A-Za-z0-9+/=]+)"') { Stop-Release "winsparkle-tool said: $ed" }
    $edSignature = $Matches[1]
    if (-not (Test-EdSignature $msi $edSignature $publicKey)) {
        Stop-Release "$keyFile is not the private half of ${publicKeyFile}: installed copies would refuse this update"
    }
    $length = (Get-Item -LiteralPath $msi).Length

    Write-Step "Adding $version (build $build) to the feed"
    New-Item -ItemType Directory -Force $work | Out-Null
    function ConvertTo-XmlText($text) { [Security.SecurityElement]::Escape($text) }
    $text = if (Test-Path -LiteralPath $feed) { [IO.File]::ReadAllText($feed).Replace("`r`n", "`n") } else {
        "<?xml version=`"1.0`" encoding=`"utf-8`"?>`n" +
        "<rss version=`"2.0`" xmlns:sparkle=`"http://www.andymatuschak.org/xml-namespaces/sparkle`">`n" +
        "  <channel>`n    <title>Ony for Windows</title>`n    <link>$(ConvertTo-XmlText $appcastUrl)</link>`n  </channel>`n</rss>`n"
    }
    if ($text.Contains("<sparkle:version>$build</sparkle:version>")) { Stop-Release "the feed already lists build $build" }
    $date = [DateTime]::UtcNow.ToString('r', [Globalization.CultureInfo]::InvariantCulture)
    $item = @(
        '    <item>'
        "      <title>Ony $(ConvertTo-XmlText $version)</title>"
        "      <pubDate>$date</pubDate>"
        "      <sparkle:version>$build</sparkle:version>"
        "      <sparkle:shortVersionString>$(ConvertTo-XmlText $version)</sparkle:shortVersionString>"
        '      <sparkle:minimumSystemVersion>10.0</sparkle:minimumSystemVersion>'
        "      <sparkle:fullReleaseNotesLink>$(ConvertTo-XmlText "https://github.com/$repo/releases/tag/$tag")</sparkle:fullReleaseNotesLink>"
        "      <enclosure url=`"$(ConvertTo-XmlText $msiUrl)`" type=`"application/octet-stream`" sparkle:os=`"windows-x64`" sparkle:edSignature=`"$edSignature`" length=`"$length`" />"
        '    </item>'
        ''
    ) -join "`n"
    # Newest first, after the channel's own elements.
    $at = $text.IndexOf('    <item>', [StringComparison]::Ordinal)
    if ($at -lt 0) { $at = $text.IndexOf('  </channel>', [StringComparison]::Ordinal) }
    if ($at -lt 0) { Stop-Release "$feedFile has no channel" }
    $text = $text.Insert($at, $item)
    # Read back before it is written: a feed that does not parse stops every update.
    try { $parsed = [xml]$text } catch { Stop-Release "the feed would not be XML: $_" }
    if (-not $parsed.rss.channel) { Stop-Release 'the feed has no channel' }
    [IO.File]::WriteAllText($feed, $text, (New-Object Text.UTF8Encoding $false))
}

if (-not $publish) {
    Write-Step 'Done, not published'
    Get-Item -LiteralPath $msi | Select-Object Length, FullName | Format-List | Out-Host
    if (-not $certificate) { Write-Host 'Not signed: Windows warns about it, and it is not for others.' }
    if ($updates) { Write-Host "The feed with this version: $work\$feedFile" } else { Write-Host 'No update check, so no feed.' }
    Write-Host 'To publish: powershell -ExecutionPolicy Bypass -File scripts\release_windows.ps1 --publish'
    exit 0
}

Write-Step "Publishing $tag to $repo"
if ($addToRelease) {
    Invoke-Checked 'gh release upload' { gh release upload $tag $msi --repo $repo }
} else {
    # The tag is made by the release, on the commit the MSI was built from.
    Invoke-Checked 'gh release create' {
        gh release create $tag $msi --repo $repo --target $commit --title "Ony $version" `
            --notes "Ony $version for Windows on x86_64 (build $build, $short)."
    }
}
# Only brings the new tag here: the release is out, and its feed must follow whatever happens.
if (-not (Test-Command { git fetch --quiet --tags origin })) { Write-Warning "the tag $tag could not be fetched: git fetch --tags" }
Write-Step "Pushing the feed to $feedRepo"
Invoke-Checked 'git add' { git -C $work add $feedFile }
Invoke-Checked 'git commit' { git -C $work commit -q -m "Ony $version for Windows (build $build)" }
Invoke-Checked 'git push' { git -C $work push -q }
Write-Host "Published: https://github.com/$repo/releases/tag/$tag; feed $appcastUrl"
