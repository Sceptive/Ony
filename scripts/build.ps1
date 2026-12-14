# SPDX-License-Identifier: GPL-2.0-or-later
#
# Builds Ony on Windows from PowerShell or cmd: runs scripts/build.sh, which does the build on
# every system, in Git for Windows' bash (or MSYS2's; scripts\windows-bash.ps1). The options
# are build.sh's, passed on as they are:
#
#   powershell -ExecutionPolicy Bypass -File scripts\build.ps1 [options]
#   .\scripts\build.ps1 --debug --test          (where scripts may run)
#
#   --install-deps   install what is missing first (on Windows: vcpkg's libraries)
#   --debug          debug build (default: release)
#   --test           also the format check, clippy and the tests
#   --clean          remove target\ and dist\ first
#   --package        then the MSI (scripts\package-windows.ps1; release only)
#   -h, --help       build.sh's own help
#
# Result: dist\<target>\, as with build.sh. Settings are read from the environment as
# build.sh and the package script read them (VCPKG_ROOT, ONY_SIGN_CERT_SHA1, ...).

$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)
. "$PSScriptRoot\windows-bash.ps1"

$bash = Find-OnyBash
& $bash scripts/build.sh @args
exit $LASTEXITCODE
