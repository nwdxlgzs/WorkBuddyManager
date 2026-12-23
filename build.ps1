# Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
# SPDX-License-Identifier: AGPL-3.0-only
# See LICENSE for terms and warranty disclaimer.
# Windows x64, PowerShell 5.1 or later. Invoke from any working directory.
$ErrorActionPreference = 'Stop'
$arguments = $args
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
Push-Location -LiteralPath $PSScriptRoot
try {
    $cargo = Get-Command cargo.exe -ErrorAction SilentlyContinue
    if (-not $cargo) {
        $cargo = Get-Command (Join-Path $HOME '.cargo\bin\cargo.exe') -ErrorAction SilentlyContinue
    }
    if (-not $cargo) { throw 'Install Rust 1.90+ (x86_64-pc-windows-msvc) and add Cargo to PATH.' }
    if (-not (Get-Command cl.exe -ErrorAction SilentlyContinue)) {
        $installer = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
        if (Test-Path -LiteralPath $installer) {
            $vs = & $installer -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
            if ($vs) {
                Import-Module (Join-Path $vs 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll')
                # Some DevShell versions round-trip inherited values through the system
                # code page. Preserve non-ASCII project, test and toolchain paths.
                $paths = Get-ChildItem -Path Env:WBM_*, Env:CARGO_*, Env:RUST*, Env:TEMP, Env:TMP, Env:USERPROFILE, Env:HOME -ErrorAction SilentlyContinue
                try {
                    Enter-VsDevShell -VsInstallPath $vs -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64' | Out-Null
                } finally {
                    foreach ($item in $paths) {
                        [Environment]::SetEnvironmentVariable($item.Name, $item.Value, 'Process')
                    }
                }
            }
        }
    }
    if (-not (Get-Command cl.exe -ErrorAction SilentlyContinue)) { throw 'Install Visual Studio C++ Build Tools and Windows SDK.' }

    # Cargo replaces target rustflags when encoded flags are supplied. Keep static CRT.
    $flags = @()
    if ($previousFlags) { $flags += $previousFlags -split [char]31 }
    elseif ($env:RUSTFLAGS) { $flags += $env:RUSTFLAGS.Trim() -split '\s+' }
    $flags += '-C', 'target-feature=+crt-static'
    # rustc uses the last matching prefix. Map narrower directories last.
    $prefixes = [ordered]@{
        home = $HOME
        rust = $env:RUSTUP_HOME
        cargo = $env:CARGO_HOME
        project = $PSScriptRoot
        build = $env:CARGO_TARGET_DIR
    }
    foreach ($entry in $prefixes.GetEnumerator()) {
        if (-not $entry.Value) { continue }
        $path = [IO.Path]::GetFullPath($entry.Value).TrimEnd('\', '/')
        foreach ($prefix in @($path, $path.Replace('\', '/'))) {
            $flags += "--remap-path-prefix=$prefix=/wbm/$($entry.Key)"
        }
    }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    if ($arguments.Count -eq 0) { $arguments = @('build', '--release', '--locked') }
    & $cargo.Source @arguments
    if ($LASTEXITCODE -ne 0) { throw "Cargo exit $LASTEXITCODE" }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    Pop-Location
}
