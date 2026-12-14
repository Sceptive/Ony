# SPDX-License-Identifier: GPL-2.0-or-later
#
# Find-OnyBash: the bash that runs Ony's bash scripts (build.sh and the scripts it calls) on
# Windows. Dot-sourced by scripts\build.ps1 and scripts\package-windows.ps1.
#
# It has to be Git for Windows' bash or MSYS2's, which see the Windows PATH (cargo, MSVC)
# and Windows paths. WSL's never: System32\bash.exe and WindowsApps\bash.exe both start
# Linux, where the build would be a Linux build, or nothing at all. In order:
#   ONY_BASH                      a bash.exe given by hand
#   Git for Windows               found through git.exe on PATH, or where it installs
#   bash on PATH                  except WSL's launchers
#   MSYS2                         C:\msys64
# Whichever it is, it must say it is MSYS or MinGW (uname), or it is refused.

function Find-OnyBash {
    $candidates = @()
    if ($env:ONY_BASH) { $candidates += $env:ONY_BASH }
    $git = Get-Command git -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($git) {
        # Git\cmd\git.exe or Git\bin\git.exe -> Git\bin\bash.exe
        $candidates += Join-Path (Split-Path (Split-Path $git.Source)) 'bin\bash.exe'
    }
    foreach ($root in @($env:ProgramFiles, ${env:ProgramFiles(x86)}, "$env:LOCALAPPDATA\Programs")) {
        if ($root) { $candidates += Join-Path $root 'Git\bin\bash.exe' }
    }
    $candidates += Get-Command bash -All -ErrorAction SilentlyContinue |
        Where-Object { $_.Source -notlike "$env:SystemRoot\*" -and $_.Source -notlike '*\WindowsApps\*' } |
        ForEach-Object { $_.Source }
    $candidates += 'C:\msys64\usr\bin\bash.exe'

    foreach ($bash in $candidates | Select-Object -Unique) {
        if (-not (Test-Path -LiteralPath $bash -PathType Leaf)) { continue }
        # MSYS2's usr\bin\bash.exe, started without a login, has no /usr/bin on its PATH
        # (sed, grep): its own folder goes first. Git's bin\bash.exe sets that up itself.
        $dir = Split-Path $bash
        if (-not (Test-Path -LiteralPath (Join-Path $dir 'sed.exe'))) {
            $usrBin = Join-Path (Split-Path $dir) 'usr\bin'
            if (Test-Path -LiteralPath (Join-Path $usrBin 'sed.exe')) { $dir = $usrBin }
        }
        $kind = & $bash -c 'uname -s' 2>$null
        if ($kind -match '^(MSYS|MINGW)') {
            if (($env:Path -split ';') -notcontains $dir) { $env:Path = "$dir;$env:Path" }
            return $bash
        }
        if ($env:ONY_BASH -and $bash -eq $env:ONY_BASH) {
            throw "ONY_BASH ($bash) is not Git for Windows' or MSYS2's bash (uname: $kind)"
        }
    }
    throw 'bash not found: install Git for Windows (or MSYS2), or set ONY_BASH to its bash.exe'
}
